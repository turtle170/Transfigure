//! macOS's own media tools, so a Mac converts iPhone photos, video and audio with nothing
//! extra installed: `sips` (HEIC), `avconvert` (video) and `afconvert` (audio). FFmpeg and
//! ImageMagick still win when they're installed: these edges cost a little more.
//!
//! Privacy: `sips` copies a photo's GPS position into whatever it writes, so every image
//! goes through tfg's own decoder and encoder on the way in or out, which keep only the
//! (upright) pixels. `avconvert` drops location metadata by default.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tfg_core::convert::{BoxError, Converter, EdgeSpec, Options};
use tfg_core::format::Format;

use super::run;
use crate::images;

pub struct MacOs;

const SIPS: &str = "/usr/bin/sips";
const AVCONVERT: &str = "/usr/bin/avconvert";
const AFCONVERT: &str = "/usr/bin/afconvert";

/// Audio formats afconvert reads (and the video containers it can take the audio from).
const AUDIO_IN: &[&str] = &["mp3", "wav", "flac", "aac", "mov", "mp4"];
/// What afconvert writes.
const AUDIO_OUT: &[&str] = &["wav", "flac", "aac"];

/// Whether this Mac has the tools (it always should; this keeps odd setups honest).
pub fn available() -> bool {
    [SIPS, AVCONVERT, AFCONVERT]
        .iter()
        .all(|p| Path::new(p).exists())
}

fn os<S: Into<OsString>>(s: S) -> OsString {
    s.into()
}

/// A scratch file next to `near`, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(near: &Path, ext: &str) -> Self {
        let dir = near.parent().unwrap_or(Path::new("."));
        let n: u64 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Scratch(dir.join(format!(".tfg-macos-{}-{n}.{ext}", std::process::id())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Converter for MacOs {
    fn name(&self) -> &'static str {
        "macos"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let mut v = vec![
            // ImageMagick's HEIC edges cost about the same; these lose ties to it.
            EdgeSpec::new("heic", "png", 12),
            EdgeSpec::new("png", "heic", 32).lossy(),
            EdgeSpec::new("mov", "mp4", 45)
                .lossy()
                .note("video is re-encoded"),
            EdgeSpec::new("mp4", "mov", 45)
                .lossy()
                .note("video is re-encoded"),
        ];
        for &f in AUDIO_IN {
            for &t in AUDIO_OUT {
                if f == t {
                    continue;
                }
                let lossy = Format::by_id(t).lossy;
                let mut e = EdgeSpec::new(f, t, if lossy { 45 } else { 25 });
                if lossy {
                    e = e.lossy();
                }
                if matches!(f, "mov" | "mp4") {
                    e = e.note("keeps only the audio track");
                }
                v.push(e);
            }
        }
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
        let q = opts.quality;
        match (from.id, to.id) {
            ("heic", "png") => {
                // sips writes a PNG with the photo's metadata; re-encode it without.
                let tmp = Scratch::new(output, "png");
                run(
                    Path::new(SIPS),
                    &[
                        os("-s"),
                        os("format"),
                        os("png"),
                        os(input),
                        os("--out"),
                        os(&tmp.0),
                    ],
                )?;
                let img = images::load(&tmp.0)?;
                images::encode(&img, "png", output, q)
            }
            ("png", "heic") => {
                // Clean pixels in, so nothing from the source's metadata comes along.
                let img = images::load(input)?;
                let tmp = Scratch::new(output, "png");
                images::encode(&img, "png", &tmp.0, q)?;
                let quality = q.pick("50", "80", "92", "100");
                run(
                    Path::new(SIPS),
                    &[
                        os("-s"),
                        os("format"),
                        os("heic"),
                        os("-s"),
                        os("formatOptions"),
                        os(quality),
                        os(&tmp.0),
                        os("--out"),
                        os(output),
                    ],
                )
            }
            ("mov" | "mp4", "mp4" | "mov") => {
                let preset = q.pick(
                    "Preset1280x720",
                    "PresetHighestQuality",
                    "PresetHighestQuality",
                    "PresetHighestQuality",
                );
                run(
                    Path::new(AVCONVERT),
                    &[
                        os("--source"),
                        os(input),
                        os("--output"),
                        os(output),
                        os("--preset"),
                        os(preset),
                    ],
                )
            }
            (_, "wav" | "flac" | "aac") => {
                let mut args = vec![os("-f")];
                match to.id {
                    "wav" => args.extend([os("WAVE"), os("-d"), os("LEI16")]),
                    "flac" => args.extend([os("flac"), os("-d"), os("flac")]),
                    _ => {
                        // .m4a is an MPEG-4 container; .aac is a bare ADTS stream.
                        let m4a = output
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("m4a"));
                        let rate = q.pick("96000", "192000", "256000", "320000");
                        args.extend([
                            os(if m4a { "m4af" } else { "adts" }),
                            os("-d"),
                            os("aac"),
                            os("-b"),
                            os(rate),
                        ]);
                    }
                }
                args.extend([os(input), os(output)]);
                run(Path::new(AFCONVERT), &args)
            }
            _ => Err(format!("macOS tools can't convert {} → {}", from.id, to.id).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tfg_core::Quality;

    fn opts() -> Options {
        Options {
            quality: Quality::Balanced,
        }
    }

    #[test]
    fn heic_round_trips_through_png() {
        if !available() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let png = d.path().join("a.png");
        image::RgbaImage::from_fn(40, 20, |x, _| image::Rgba([x as u8 * 6, 90, 30, 255]))
            .save(&png)
            .unwrap();
        let heic = d.path().join("a.heic");
        MacOs
            .convert(
                Format::by_id("png"),
                Format::by_id("heic"),
                &png,
                &heic,
                &opts(),
            )
            .unwrap();
        let back = d.path().join("b.png");
        MacOs
            .convert(
                Format::by_id("heic"),
                Format::by_id("png"),
                &heic,
                &back,
                &opts(),
            )
            .unwrap();
        let img = image::open(&back).unwrap();
        assert_eq!((img.width(), img.height()), (40, 20));
        // Only tfg's scratch files would be left behind; there must be none.
        let left: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tfg-macos"))
            .collect();
        assert!(left.is_empty());
    }
}
