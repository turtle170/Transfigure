//! Backends that drive external programs: FFmpeg, Pandoc, LibreOffice and ImageMagick.
//!
//! Each converter is registered only when its tool is found (see [`tools::Available`]),
//! so routes never depend on something that isn't installed. To explain *why* a route is
//! missing, [`crate::engine_for`] with [`tools::Available::all`] builds an engine as if every
//! tool were installed.

#[cfg(all(target_os = "macos", feature = "images"))]
pub mod macos;
pub mod tools;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tfg_core::{BoxError, Converter, EdgeSpec, Format, Options, Quality};

use tools::Found;

/// Run a tool, turning a failure into an error that carries the end of its stderr.
pub(crate) fn run(program: &Path, args: &[std::ffi::OsString]) -> Result<(), BoxError> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", program.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = tail[tail.len().saturating_sub(3)..].join(" / ");
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    Err(if tail.is_empty() {
        format!("{name} exited with {}", out.status).into()
    } else {
        format!("{name}: {tail}").into()
    })
}

fn os<S: AsRef<std::ffi::OsStr>>(s: S) -> std::ffi::OsString {
    s.as_ref().to_os_string()
}

fn pairs(
    from: &[&'static str],
    to: &[&'static str],
    mut spec: impl FnMut(&'static str, &'static str) -> EdgeSpec,
) -> Vec<EdgeSpec> {
    let mut v = Vec::new();
    for &f in from {
        for &t in to {
            if f != t {
                v.push(spec(f, t));
            }
        }
    }
    v
}

// ---- FFmpeg -----------------------------------------------------------------------------

pub const AUDIO: &[&str] = &["mp3", "wav", "flac", "ogg", "opus", "aac"];
pub const VIDEO: &[&str] = &["mp4", "mkv", "webm", "mov", "avi"];

pub struct Ffmpeg(pub Found);

/// Metadata keys that hold a GPS position, cleared on every FFmpeg conversion.
const LOCATION_TAGS: &[&str] = &[
    "location",
    "location-eng",
    "com.apple.quicktime.location.ISO6709",
    "com.android.capture.location",
];

impl Ffmpeg {
    /// Codec arguments for writing `to`.
    pub fn args_for(from: &Format, to: &Format, q: Quality) -> Vec<String> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let abr = q.pick("96k", "192k", "256k", "320k");
        let audio = |id: &str| -> Vec<String> {
            match id {
                "mp3" => s(&["-c:a", "libmp3lame", "-b:a", abr]),
                "wav" => s(&["-c:a", "pcm_s16le"]),
                "flac" => s(&["-c:a", "flac"]),
                "ogg" => s(&["-c:a", "libvorbis", "-q:a", q.pick("3", "5", "7", "10")]),
                "opus" => s(&[
                    "-c:a",
                    "libopus",
                    "-b:a",
                    q.pick("64k", "128k", "192k", "256k"),
                ]),
                _ => s(&["-c:a", "aac", "-b:a", abr]),
            }
        };
        if AUDIO.contains(&to.id) {
            let mut a = Vec::new();
            if VIDEO.contains(&from.id) {
                a.push("-vn".to_string());
            }
            a.extend(audio(to.id));
            return a;
        }
        if to.id == "gif" {
            let fps = q.pick("8", "12", "15", "20");
            let width = q.pick("480", "640", "800", "1280");
            return s(&[
                "-an",
                "-vf",
                &format!(
                    "fps={fps},scale='min({width},iw)':-2:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse"
                ),
                "-loop",
                "0",
            ]);
        }
        let lossless = q == Quality::Lossless;
        let mut a = match to.id {
            "webm" => {
                let mut v = s(&["-c:v", "libvpx-vp9", "-b:v", "0", "-row-mt", "1"]);
                if lossless {
                    v.extend(s(&["-lossless", "1"]));
                } else {
                    v.extend(s(&["-crf", q.pick("40", "33", "26", "0")]));
                }
                v.extend(s(&[
                    "-c:a",
                    "libopus",
                    "-b:a",
                    q.pick("64k", "128k", "160k", "256k"),
                ]));
                v
            }
            "avi" => s(&[
                "-c:v",
                "mpeg4",
                "-q:v",
                q.pick("8", "4", "2", "1"),
                "-c:a",
                "libmp3lame",
                "-b:a",
                abr,
            ]),
            _ => {
                let mut v = s(&[
                    "-c:v",
                    "libx264",
                    "-preset",
                    q.pick("veryfast", "medium", "slow", "medium"),
                ]);
                if lossless {
                    v.extend(s(&["-qp", "0"]));
                } else {
                    v.extend(s(&[
                        "-crf",
                        q.pick("30", "23", "18", "0"),
                        "-pix_fmt",
                        "yuv420p",
                    ]));
                }
                v.extend(s(&["-c:a", "aac", "-b:a", abr]));
                if matches!(to.id, "mp4" | "mov") {
                    v.extend(s(&["-movflags", "+faststart"]));
                }
                v
            }
        };
        // Even dimensions are required by yuv420p.
        if a.iter().any(|x| x == "yuv420p") {
            a.extend(s(&["-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2"]));
        }
        a
    }
}

/// The encoders an ffmpeg build has, asked once per executable.
fn encoders(ffmpeg: &Path) -> std::collections::HashSet<String> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<std::path::PathBuf, std::collections::HashSet<String>>>> =
        Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .get_or_insert_with(HashMap::new)
        .entry(ffmpeg.to_path_buf())
        .or_insert_with(|| {
            let out = std::process::Command::new(ffmpeg)
                .args(["-hide_banner", "-encoders"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
            text.unwrap_or_default()
                .lines()
                // " A....D libvorbis   …": flags, then the encoder name.
                .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
                .collect()
        })
        .clone()
}

/// Some ffmpeg builds (recent Homebrew ones, for example) leave out libvorbis or libopus.
/// ffmpeg's own encoders can stand in; they're marked experimental and want stereo.
fn native_fallbacks(ffmpeg: &Path, mut args: Vec<String>) -> Vec<String> {
    let has = encoders(ffmpeg);
    if has.is_empty() {
        return args;
    }
    for (lib, native) in [("libvorbis", "vorbis"), ("libopus", "opus")] {
        if let Some(i) = args.iter().position(|a| a == lib)
            && !has.contains(lib)
            && has.contains(native)
        {
            args[i] = native.to_string();
            args.extend(["-strict", "-2", "-ac", "2"].map(String::from));
        }
    }
    args
}

impl Converter for Ffmpeg {
    fn name(&self) -> &'static str {
        "ffmpeg"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let spec = |f: &'static str, t: &'static str| {
            let lossy = Format::by_id(t).lossy;
            let e = EdgeSpec::new(f, t, if lossy { 40 } else { 20 });
            if lossy { e.lossy() } else { e }
        };
        let mut v = pairs(AUDIO, AUDIO, spec);
        v.extend(pairs(VIDEO, VIDEO, |f, t| {
            spec(f, t).note("video is re-encoded")
        }));
        v.extend(pairs(VIDEO, AUDIO, |f, t| {
            spec(f, t).note("keeps only the audio track")
        }));
        v.extend(VIDEO.iter().map(|&f| {
            EdgeSpec::new(f, "gif", 45)
                .lossy()
                .note("animated GIF: no sound, 256 colours, scaled down")
        }));
        v
    }

    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        opts: &Options,
    ) -> Result<(), BoxError> {
        let mut args: Vec<std::ffi::OsString> =
            ["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"]
                .iter()
                .map(os)
                .collect();
        args.push(os(input));
        let codec_args = native_fallbacks(&self.0.path, Self::args_for(from, to, opts.quality));
        args.extend(codec_args.into_iter().map(os));
        // Phones record where a video was shot; never carry that into the output. Other
        // tags (title, artist, album …) are kept.
        for key in LOCATION_TAGS {
            args.extend([os("-metadata"), os(format!("{key}="))]);
        }
        args.push(os(output));
        run(&self.0.path, &args)
    }
}

// ---- Pandoc -----------------------------------------------------------------------------

pub const PANDOC_READ: &[&str] = &["md", "html", "docx", "odt", "epub", "rtf"];
pub const PANDOC_WRITE: &[&str] = &["md", "html", "docx", "odt", "epub", "rtf"];

pub struct Pandoc(pub Found);

pub fn pandoc_name(id: &str) -> &'static str {
    match id {
        "md" => "gfm",
        "html" => "html",
        "docx" => "docx",
        "odt" => "odt",
        "epub" => "epub",
        "rtf" => "rtf",
        other => panic!("pandoc has no format for {other}"),
    }
}

impl Converter for Pandoc {
    fn name(&self) -> &'static str {
        "pandoc"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        pairs(PANDOC_READ, PANDOC_WRITE, |f, t| {
            if t == "md" && f != "html" {
                EdgeSpec::new(f, t, 25)
                    .lossy()
                    .note("page layout and styling are simplified")
            } else {
                EdgeSpec::new(f, t, 15).note("layout may change; content is kept")
            }
        })
    }

    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        _opts: &Options,
    ) -> Result<(), BoxError> {
        let title = input
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let args = vec![
            os("-f"),
            os(pandoc_name(from.id)),
            os("-t"),
            os(pandoc_name(to.id)),
            os("--standalone"),
            os(format!("--metadata=pagetitle:{title}")),
            os(input),
            os("-o"),
            os(output),
        ];
        run(&self.0.path, &args)
    }
}

// ---- LibreOffice ------------------------------------------------------------------------

pub struct LibreOffice(pub Found);

/// (from, to) pairs LibreOffice handles, by document family.
pub const OFFICE_TEXT: &[&str] = &["docx", "odt", "rtf"];
pub const OFFICE_SHEET: &[&str] = &["xlsx", "ods"];
pub const OFFICE_SLIDES: &[&str] = &["pptx", "odp"];

impl LibreOffice {
    fn filter(to: &str) -> &'static str {
        match to {
            "pdf" => "pdf",
            "docx" => "docx:MS Word 2007 XML",
            "odt" => "odt",
            "rtf" => "rtf",
            "xlsx" => "xlsx:Calc MS Excel 2007 XML",
            "ods" => "ods",
            "csv" => "csv:Text - txt - csv (StarCalc):44,34,76,1",
            "pptx" => "pptx:Impress MS PowerPoint 2007 XML",
            "odp" => "odp",
            "html" => "html",
            _ => "pdf",
        }
    }
}

impl Converter for LibreOffice {
    fn name(&self) -> &'static str {
        "libreoffice"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let slow = |f, t| {
            EdgeSpec::new(f, t, 30).note("rendered by LibreOffice; complex layouts may shift")
        };
        let mut v = Vec::new();
        for family in [OFFICE_TEXT, OFFICE_SHEET, OFFICE_SLIDES] {
            v.extend(pairs(family, family, slow));
            v.extend(family.iter().map(|&f| slow(f, "pdf")));
        }
        v.push(slow("html", "pdf"));
        for &f in OFFICE_SHEET {
            v.push(
                EdgeSpec::new(f, "csv", 30)
                    .lossy()
                    .note("only the first sheet; formulas become values"),
            );
            v.push(slow("csv", f));
        }
        v
    }

    fn convert(
        &self,
        _from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        _opts: &Options,
    ) -> Result<(), BoxError> {
        let work = tempfile::Builder::new().prefix("tfg-office-").tempdir()?;
        let profile = work.path().join("profile");
        let outdir = work.path().join("out");
        std::fs::create_dir_all(&outdir)?;
        // A private profile lets this run while the user has LibreOffice open.
        let profile_url = file_url(&profile);
        let args = vec![
            os("--headless"),
            os("--norestore"),
            os("--nolockcheck"),
            os(format!("-env:UserInstallation={profile_url}")),
            os("--convert-to"),
            os(Self::filter(to.id)),
            os("--outdir"),
            os(&outdir),
            os(input),
        ];
        run(&self.0.path, &args)?;
        let produced = std::fs::read_dir(&outdir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.is_file())
            .ok_or("LibreOffice finished but wrote no file (is the input damaged?)")?;
        move_file(&produced, output)?;
        Ok(())
    }
}

fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.replace(' ', "%20");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Different filesystems (temp dir vs. output folder).
        Err(_) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
    }
}

// ---- ImageMagick ------------------------------------------------------------------------

pub struct ImageMagick(pub Found);

pub const MAGICK_READ: &[&str] = &["heic", "svg", "avif"];

impl Converter for ImageMagick {
    fn name(&self) -> &'static str {
        "imagemagick"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        // Decode to PNG; the built-in image backend takes it from there.
        let mut v: Vec<EdgeSpec> = MAGICK_READ
            .iter()
            .map(|&f| EdgeSpec::new(f, "png", 20))
            .collect();
        v.push(
            EdgeSpec::new("png", "heic", 40)
                .lossy()
                .note("HEIC is lossy"),
        );
        v
    }

    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        opts: &Options,
    ) -> Result<(), BoxError> {
        let mut args = Vec::new();
        // `magick` is IM7; IM6 is `convert` with the same argument order.
        if from.id == "svg" {
            args.extend([os("-background"), os("none"), os("-density"), os("192")]);
        }
        // Only the first frame/page of multi-image inputs.
        args.push(os(format!("{}[0]", input.display())));
        // Drop EXIF (including GPS) and other profiles, like the built-in image converters.
        args.push(os("-strip"));
        if to.lossy {
            args.extend([os("-quality"), os(opts.quality.percent().to_string())]);
        }
        let out = PathBuf::from(format!("{}:{}", magick_coder(to.id), output.display()));
        args.push(out.into_os_string());
        run(&self.0.path, &args)
    }
}

fn magick_coder(id: &str) -> &'static str {
    match id {
        "png" => "PNG",
        "jpeg" => "JPEG",
        "tiff" => "TIFF",
        "webp" => "WEBP",
        "heic" => "HEIC",
        _ => "PNG",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: &str) -> &'static Format {
        Format::by_id(id)
    }

    #[test]
    fn ffmpeg_args_by_target() {
        let a = Ffmpeg::args_for(f("mp4"), f("mp3"), Quality::Balanced);
        assert_eq!(a, ["-vn", "-c:a", "libmp3lame", "-b:a", "192k"]);
        let a = Ffmpeg::args_for(f("mov"), f("mp4"), Quality::High).join(" ");
        assert!(
            a.contains("libx264") && a.contains("-crf 18") && a.contains("+faststart"),
            "{a}"
        );
        let a = Ffmpeg::args_for(f("mp4"), f("webm"), Quality::Lossless).join(" ");
        assert!(a.contains("-lossless 1") && !a.contains("-crf"), "{a}");
        let a = Ffmpeg::args_for(f("mp4"), f("gif"), Quality::Low).join(" ");
        assert!(a.contains("palettegen") && a.contains("fps=8"), "{a}");
        let a = Ffmpeg::args_for(f("wav"), f("flac"), Quality::Low);
        assert_eq!(a, ["-c:a", "flac"]);
    }

    #[test]
    fn edges_reference_real_formats() {
        let found = Found { path: "x".into() };
        let all: Vec<Box<dyn Converter>> = vec![
            Box::new(Ffmpeg(found.clone())),
            Box::new(Pandoc(found.clone())),
            Box::new(LibreOffice(found.clone())),
            Box::new(ImageMagick(found)),
        ];
        // Engine::new panics on unknown format ids.
        let e = tfg_core::Engine::new(all);
        let r = e.route(f("md"), f("pdf")).unwrap();
        assert_eq!(r.steps.len(), 2, "{}", r.describe());
        let r = e.route(f("mkv"), f("mp3")).unwrap();
        assert_eq!(r.steps.len(), 1);
    }

    #[test]
    fn file_urls() {
        assert_eq!(file_url(Path::new("/tmp/a b")), "file:///tmp/a%20b");
        assert_eq!(file_url(Path::new("C:\\x\\y")), "file:///C:/x/y");
    }

    #[cfg(unix)]
    #[test]
    fn failing_tool_reports_its_stderr() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad");
        std::fs::write(
            &bad,
            "#!/bin/sh\necho 'line one' >&2\necho 'Invalid data found' >&2\nexit 1\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = run(&bad, &[]).unwrap_err().to_string();
        assert!(e.contains("Invalid data found"), "{e}");
    }
}
