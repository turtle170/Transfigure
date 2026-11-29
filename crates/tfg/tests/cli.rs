//! End-to-end checks that run the real `tfg` and `transfigure` binaries.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let s = Sandbox {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir(s.path("cfg")).unwrap();
        std::fs::create_dir(s.path("tools")).unwrap();
        s
    }

    /// Put a fake executable in the sandbox's tool folder (the only place tfg looks).
    #[cfg(unix)]
    fn fake_tool(&self, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let p = self.path("tools").join(name);
        std::fs::write(
            &p,
            format!("#!/bin/sh\necho \"{name} $@\" >> \"$TFG_FAKE_LOG\"\n{script}"),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn log(&self) -> String {
        std::fs::read_to_string(self.path("fake.log")).unwrap_or_default()
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn run_bin(&self, bin: &str, args: &[&str]) -> Output {
        Command::new(bin)
            .args(args)
            .current_dir(self.dir.path())
            .env("TFG_CONFIG_DIR", self.path("cfg"))
            .env("TFG_TOOLS_PATH", self.path("tools"))
            .env("TFG_FAKE_LOG", self.path("fake.log"))
            .env("NO_COLOR", "1")
            .output()
            .expect("binary runs")
    }

    fn tfg(&self, args: &[&str]) -> Output {
        self.run_bin(env!("CARGO_BIN_EXE_tfg"), args)
    }

    fn png(&self, name: &str, w: u32, h: u32) {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([
                (x * 3) as u8,
                (y * 3) as u8,
                90,
                if x < w / 2 { 255 } else { 0 },
            ])
        });
        img.save(self.path(name)).unwrap();
    }

    fn write(&self, name: &str, text: &str) {
        let p = self.path(name);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(p, text).unwrap();
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn ok(o: &Output) {
    assert!(o.status.success(), "failed: {}\n{}", out(o), err(o));
}

fn dims(p: &Path) -> (u32, u32) {
    let i = image::open(p).unwrap();
    (i.width(), i.height())
}

#[test]
fn short_version_flag() {
    let s = Sandbox::new();
    let o = s.tfg(&["-V"]);
    ok(&o);
    assert_eq!(out(&o).trim(), format!("tfg {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn long_version_shows_target_and_backends() {
    let s = Sandbox::new();
    let o = s.tfg(&["--version"]);
    ok(&o);
    let text = out(&o);
    assert!(
        text.starts_with(&format!("tfg {} (", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
    assert!(!text.contains("tfg Transfigure"), "name duplicated: {text}");
    assert!(text.contains("backends: images, data, archives"), "{text}");
}

#[test]
fn help_lists_every_command() {
    let s = Sandbox::new();
    let text = out(&s.tfg(&["--help"]));
    for cmd in [
        "compress", "extract", "info", "formats", "route", "config", "doctor",
    ] {
        assert!(text.contains(cmd), "help is missing `{cmd}`:\n{text}");
    }
}

#[test]
fn no_args_without_a_terminal_explains_instead_of_hanging() {
    let s = Sandbox::new();
    let o = s.tfg(&[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("interactive terminal"), "{}", err(&o));
}

#[test]
fn converts_png_to_jpeg_and_names_duplicates() {
    let s = Sandbox::new();
    s.png("a.png", 40, 30);
    let o = s.tfg(&["a.png", "a.jpg"]);
    ok(&o);
    assert!(err(&o).contains("lossy"), "should warn: {}", err(&o));
    assert_eq!(dims(&s.path("a.jpg")), (40, 30));
    ok(&s.tfg(&["a.png", "a.jpg"]));
    assert!(
        s.path("a (1).jpg").is_file(),
        "second run must not overwrite"
    );
    ok(&s.tfg(&["a.png", "a.jpg", "--overwrite"]));
    assert!(!s.path("a (2).jpg").exists());
}

#[test]
fn batch_converts_into_output_dir_and_reports_failures() {
    let s = Sandbox::new();
    s.png("x.png", 8, 8);
    s.png("y.png", 9, 9);
    s.write("broken.png", "not really a png");
    let o = s.tfg(&["x.png", "y.png", "broken.png", "--to", "webp", "-o", "out"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    assert_eq!(dims(&s.path("out/x.webp")), (8, 8));
    assert_eq!(dims(&s.path("out/y.webp")), (9, 9));
    assert!(err(&o).contains("broken.png"));
    let leftovers: Vec<_> = std::fs::read_dir(s.path("out"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("tfg-partial"))
        .collect();
    assert!(leftovers.is_empty(), "partial files left behind");
}

#[test]
fn data_conversions_round_trip() {
    let s = Sandbox::new();
    s.write(
        "d.json",
        r#"{"name":"t","items":[{"id":1,"ok":true},{"id":2,"ok":false}]}"#,
    );
    ok(&s.tfg(&["d.json", "d.yaml"]));
    ok(&s.tfg(&["d.yaml", "d.toml"]));
    ok(&s.tfg(&["d.toml", "back.json"]));
    let back: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.path("back.json")).unwrap()).unwrap();
    assert_eq!(back["items"][1]["id"], 2);
    ok(&s.tfg(&["d.json", "rows.csv"]));
    let csv = std::fs::read_to_string(s.path("rows.csv")).unwrap();
    assert_eq!(csv.lines().next(), Some("id,ok"), "{csv}");
}

#[test]
fn compress_and_extract_round_trip() {
    let s = Sandbox::new();
    s.write("site/index.html", "<h1>hi</h1>");
    s.write("site/css/a.css", "body{}");
    for fmt in ["zip", "tar.zst", "7z", "gz"] {
        let o = s.tfg(&["compress", "site", "--as", fmt, "-o", "arc"]);
        ok(&o);
    }
    // `gz` on a folder becomes tar.gz.
    assert!(s.path("arc/site.tar.gz").is_file());
    for arc in ["site.zip", "site.tar.zst", "site.7z", "site.tar.gz"] {
        let dest = format!("ex-{arc}");
        ok(&s.tfg(&["extract", &format!("arc/{arc}"), "-o", &dest]));
        let html = std::fs::read_to_string(s.path(&format!("{dest}/site/index.html"))).unwrap();
        assert_eq!(html, "<h1>hi</h1>", "{arc}");
        assert!(s.path(&format!("{dest}/site/css/a.css")).is_file(), "{arc}");
    }
}

#[test]
fn single_file_stream_compression() {
    let s = Sandbox::new();
    s.write("notes.txt", &"hello ".repeat(1000));
    ok(&s.tfg(&["compress", "notes.txt", "--as", "zst"]));
    assert!(s.path("notes.txt.zst").is_file());
    ok(&s.tfg(&["extract", "notes.txt.zst", "-o", "back"]));
    assert_eq!(
        std::fs::read_to_string(s.path("back/notes.txt")).unwrap(),
        "hello ".repeat(1000)
    );
    // Re-compress between stream formats through the graph.
    ok(&s.tfg(&["notes.txt.zst", "notes.txt.xz"]));
    assert!(s.path("notes.txt.xz").is_file());
}

#[test]
fn archive_to_archive_goes_via_a_folder() {
    let s = Sandbox::new();
    s.write("p/a.txt", "a");
    ok(&s.tfg(&["compress", "p", "--as", "tar.gz"]));
    let o = s.tfg(&["route", "p.tar.gz", "zip"]);
    ok(&o);
    assert!(out(&o).contains("tar.gz → directory → zip"), "{}", out(&o));
    ok(&s.tfg(&["p.tar.gz", "p.zip"]));
    ok(&s.tfg(&["extract", "p.zip", "-o", "e"]));
    assert_eq!(std::fs::read_to_string(s.path("e/p/a.txt")).unwrap(), "a");
}

#[test]
fn info_reports_mismatched_extension() {
    let s = Sandbox::new();
    s.png("real.png", 5, 7);
    ok(&s.tfg(&["real.png", "fake.jpg"]));
    std::fs::rename(s.path("fake.jpg"), s.path("liar.png")).unwrap();
    let o = s.tfg(&["info", "liar.png"]);
    ok(&o);
    assert!(out(&o).contains("JPEG"), "{}", out(&o));
    assert!(out(&o).contains("5 × 7"), "{}", out(&o));
    assert!(err(&o).contains("extension says png"), "{}", err(&o));
    let j = s.tfg(&["info", "real.png", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    assert_eq!(v["format"], "png");
}

#[test]
fn helpful_errors() {
    let s = Sandbox::new();
    s.png("a.png", 4, 4);
    let cases: &[(&[&str], &str)] = &[
        (&["missing.png", "x.jpg"], "no such file"),
        (&["a.png"], "--to webp"),
        (&["a.png", "a.mp4"], "tfg doctor"),
        (&["a.png", "a.json"], "different kinds"),
        (&["a.png", "b.png"], "already PNG"),
        (&["a.png", "noext"], "--to FORMAT"),
        (&["a.png", "--to", "bogus"], "unknown format"),
    ];
    for (args, want) in cases {
        let o = s.tfg(args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(err(&o).contains(want), "{args:?}: {}", err(&o));
    }
}

#[test]
fn dry_run_writes_nothing() {
    let s = Sandbox::new();
    s.png("a.png", 4, 4);
    let o = s.tfg(&["a.png", "--to", "bmp", "--dry-run"]);
    ok(&o);
    assert!(out(&o).contains("would convert"));
    assert!(!s.path("a.bmp").exists());
}

#[test]
fn json_output_is_machine_readable() {
    let s = Sandbox::new();
    s.png("a.png", 4, 4);
    let o = s.tfg(&["a.png", "a.tiff", "--json"]);
    ok(&o);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v[0]["ok"], true);
    assert_eq!(v[0]["to"], "tiff");
    let f: serde_json::Value =
        serde_json::from_slice(&s.tfg(&["formats", "--json"]).stdout).unwrap();
    assert!(
        f.as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == "png" && x["write"] == true)
    );
}

#[test]
fn config_first_run_get_set() {
    let s = Sandbox::new();
    let o = s.tfg(&["config"]);
    ok(&o);
    assert!(out(&o).contains("quality = balanced"));
    assert!(s.path("cfg/config.toml").is_file());
    ok(&s.tfg(&["config", "set", "output.compress_format", "7z"]));
    assert_eq!(
        out(&s.tfg(&["config", "get", "output.compress_format"])).trim(),
        "7z"
    );
    let bad = s.tfg(&["config", "set", "quality", "ultra"]);
    assert_eq!(bad.status.code(), Some(1));
    // The configured default is used by `compress`.
    s.write("f/a.txt", "a");
    ok(&s.tfg(&["compress", "f"]));
    assert!(s.path("f.7z").is_file());
}

#[test]
fn doctor_lists_tools_and_how_to_get_them() {
    let s = Sandbox::new();
    let o = s.tfg(&["doctor"]);
    ok(&o);
    let text = out(&o);
    for name in ["FFmpeg", "Pandoc", "LibreOffice", "ImageMagick"] {
        assert!(text.contains(name), "{text}");
    }
    assert!(text.contains("not found"));
    assert!(
        text.contains("ffmpeg.org"),
        "no package manager → homepage:\n{text}"
    );
    let v: serde_json::Value =
        serde_json::from_slice(&s.tfg(&["doctor", "--json"]).stdout).unwrap();
    assert_eq!(v["tools"][0]["id"], "ffmpeg");
    assert_eq!(v["tools"][0]["found"], false);
}

// Fake tools: shell scripts, so these run on Unix only.

/// A stand-in ffmpeg: copies the input to the last argument and tags it.
#[cfg(unix)]
const FAKE_FFMPEG: &str = r#"[ "$1" = "-version" ] && { echo "ffmpeg version 7.1-fake"; exit 0; }
prev=""; for a in "$@"; do [ "$prev" = "-i" ] && in="$a"; prev="$a"; last="$a"; done
cat "$in" > "$last" && echo "[ffmpeg]" >> "$last"
"#;

#[cfg(unix)]
#[test]
fn doctor_reports_a_found_tool_with_its_version() {
    let s = Sandbox::new();
    s.fake_tool("ffmpeg", FAKE_FFMPEG);
    let text = out(&s.tfg(&["doctor"]));
    assert!(text.contains("7.1-fake"), "{text}");
}

#[cfg(unix)]
#[test]
fn found_tool_unlocks_routes() {
    let s = Sandbox::new();
    s.fake_tool("ffmpeg", FAKE_FFMPEG);
    s.write("clip.mp4", "VIDEO\n");
    let o = s.tfg(&["clip.mp4", "clip.mp3"]);
    ok(&o);
    assert_eq!(
        std::fs::read_to_string(s.path("clip.mp3")).unwrap(),
        "VIDEO\n[ffmpeg]\n"
    );
    let log = s.log();
    assert!(log.contains("-vn") && log.contains("libmp3lame"), "{log}");
    assert!(
        log.contains("com.apple.quicktime.location.ISO6709="),
        "GPS cleared: {log}"
    );
    assert!(
        err(&o).contains("lossy"),
        "mp3 is flagged lossy: {}",
        err(&o)
    );
}

#[test]
fn missing_tool_without_a_package_manager_points_to_the_website() {
    let s = Sandbox::new();
    s.write("clip.mp4", "VIDEO");
    let o = s.tfg(&["clip.mp4", "clip.mp3"]);
    assert_eq!(o.status.code(), Some(1));
    let e = err(&o);
    assert!(
        e.contains("needs FFmpeg") && e.contains("ffmpeg.org"),
        "{e}"
    );
}

/// A stand-in Homebrew whose `install ffmpeg` drops a fake ffmpeg next to itself.
#[cfg(unix)]
fn fake_brew(s: &Sandbox) {
    s.fake_tool(
        "brew",
        &format!(
            "[ \"$1 $2\" = \"install ffmpeg\" ] || exit 1\ncp \"{}\" \"$(dirname \"$0\")/ffmpeg\"\n",
            s.path("ffmpeg.template").display()
        ),
    );
    use std::os::unix::fs::PermissionsExt;
    let t = s.path("ffmpeg.template");
    std::fs::write(
        &t,
        format!("#!/bin/sh\necho \"ffmpeg $@\" >> \"$TFG_FAKE_LOG\"\n{FAKE_FFMPEG}"),
    )
    .unwrap();
    std::fs::set_permissions(&t, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn no_prints_the_install_command_and_installs_nothing() {
    let s = Sandbox::new();
    fake_brew(&s);
    s.write("clip.mp4", "VIDEO");
    for args in [
        &["clip.mp4", "clip.mp3", "--no"][..],
        &["clip.mp4", "clip.mp3"][..],
    ] {
        // Without --yes and without a terminal, the answer is "no" too.
        let o = s.tfg(args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        let e = err(&o);
        assert!(
            e.contains("brew install ffmpeg") && e.contains("install it yourself"),
            "{e}"
        );
        assert!(
            !s.log().contains("brew install"),
            "brew must not run: {}",
            s.log()
        );
    }
}

#[cfg(unix)]
#[test]
fn yes_installs_the_tool_then_converts() {
    let s = Sandbox::new();
    fake_brew(&s);
    s.write("clip.mp4", "VIDEO");
    let o = s.tfg(&["clip.mp4", "clip.mp3", "--yes"]);
    ok(&o);
    assert!(s.log().contains("brew install ffmpeg"), "{}", s.log());
    assert!(err(&o).contains("FFmpeg installed"), "{}", err(&o));
    assert!(s.path("clip.mp3").is_file());
}

#[cfg(unix)]
#[test]
fn soffice_output_is_picked_up_from_its_outdir() {
    let s = Sandbox::new();
    s.fake_tool(
        "soffice",
        r#"[ "$1" = "--version" ] && { echo "LibreOffice 25.2.0.3 fake"; exit 0; }
prev=""; for a in "$@"; do [ "$prev" = "--outdir" ] && out="$a"; prev="$a"; last="$a"; done
name=$(basename "$last"); stem="${name%.*}"; cp "$last" "$out/$stem.pdf"
"#,
    );
    s.write("report.docx", "PK\x03\x04 not really a docx");
    let o = s.tfg(&["report.docx", "report.pdf"]);
    ok(&o);
    assert!(s.path("report.pdf").is_file());
    assert!(s.log().contains("--convert-to pdf"), "{}", s.log());
}

#[cfg(unix)]
#[test]
fn tool_failure_shows_its_error() {
    let s = Sandbox::new();
    s.fake_tool("pandoc", "echo 'pandoc: Unknown reader: nope' >&2; exit 2");
    s.write("a.md", "# hi");
    let o = s.tfg(&["a.md", "a.html"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("Unknown reader"), "{}", err(&o));
    assert!(!s.path("a.html").exists());
}

#[test]
fn usage_errors_exit_2() {
    let s = Sandbox::new();
    assert_eq!(s.tfg(&["--definitely-not-a-flag"]).status.code(), Some(2));
    assert_eq!(s.tfg(&["--yes", "--no", "doctor"]).status.code(), Some(2));
    assert_eq!(
        s.tfg(&["a.png", "b.jpg", "--quality", "ultra"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn transfigure_alias_matches_tfg() {
    let s = Sandbox::new();
    let a = s.run_bin(env!("CARGO_BIN_EXE_transfigure"), &["--version"]);
    ok(&a);
    assert_eq!(a.stdout, s.tfg(&["--version"]).stdout);
}

/// A fake 7-Zip that records how it was called, then fails, so tfg must fall back.
#[cfg(unix)]
const FAILING_7ZZ: &str =
    "[ \"$1\" = i ] && { echo; echo '7-Zip (z) 99.01 fake'; exit 0; }\nexit 2\n";

#[cfg(unix)]
fn site(s: &Sandbox) {
    s.write("site/index.html", "<h1>hi</h1>");
    s.write("site/css/style.css", "body{}");
    s.write("site/.well-known/x", "dot");
}

#[cfg(unix)]
fn round_trips(s: &Sandbox, archive: &str) {
    let o = s.tfg(&["extract", archive, "-o", "back"]);
    ok(&o);
    let back = s.path("back/site");
    assert_eq!(
        std::fs::read_to_string(back.join("css/style.css")).unwrap(),
        "body{}"
    );
    assert_eq!(
        std::fs::read_to_string(back.join(".well-known/x")).unwrap(),
        "dot"
    );
}

#[cfg(unix)]
#[test]
fn seven_zip_is_used_when_found_and_the_builtin_writer_covers_a_failure() {
    let s = Sandbox::new();
    s.fake_tool("7zz", FAILING_7ZZ);
    site(&s);
    let o = s.tfg(&["compress", "site", "--as", "7z"]);
    ok(&o);
    assert!(s.log().contains("7zz a -t7z -mx5 -mmt=on"), "{}", s.log());
    assert!(
        !err(&o).contains("faster with"),
        "no offer when it's installed"
    );
    round_trips(&s, "site.7z");
}

#[cfg(unix)]
#[test]
fn declining_seven_zip_still_compresses_then_prints_the_install_command() {
    let s = Sandbox::new();
    s.fake_tool("brew", "exit 1\n");
    site(&s);
    // --no, and no terminal at all (as in scripts): both carry on without 7-Zip.
    for (args, archive) in [
        (&["compress", "site", "--as", "7z", "--no"][..], "site.7z"),
        (&["site", "site2.7z"][..], "site2.7z"),
    ] {
        let o = s.tfg(args);
        ok(&o);
        assert!(s.path(archive).is_file());
        let e = err(&o);
        assert!(e.contains("brew install sevenzip"), "{e}");
    }
    assert!(
        !s.log().contains("brew install"),
        "nothing installed: {}",
        s.log()
    );
    round_trips(&s, "site.7z");
}

#[cfg(unix)]
#[test]
fn yes_installs_seven_zip_then_uses_it() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sandbox::new();
    let template = s.path("7zz.template");
    std::fs::write(
        &template,
        format!("#!/bin/sh\necho \"7zz $@\" >> \"$TFG_FAKE_LOG\"\n{FAILING_7ZZ}"),
    )
    .unwrap();
    std::fs::set_permissions(&template, std::fs::Permissions::from_mode(0o755)).unwrap();
    s.fake_tool(
        "brew",
        &format!(
            "[ \"$1 $2\" = \"install sevenzip\" ] || exit 1\ncp \"{}\" \"$(dirname \"$0\")/7zz\"\n",
            template.display()
        ),
    );
    site(&s);
    let o = s.tfg(&["compress", "site", "--as", "7z", "--yes"]);
    ok(&o);
    let log = s.log();
    assert!(log.contains("brew install sevenzip"), "{log}");
    assert!(
        log.contains("7zz a -t7z"),
        "used right after installing: {log}"
    );
    assert!(err(&o).contains("7-Zip installed"), "{}", err(&o));
    round_trips(&s, "site.7z");
}

#[test]
fn install_lists_the_tools() {
    let s = Sandbox::new();
    let o = s.tfg(&["install"]);
    ok(&o);
    let text = out(&o);
    for id in ["ffmpeg", "pandoc", "libreoffice", "imagemagick", "7zip"] {
        assert!(text.contains(id), "{text}");
    }
    assert!(text.contains("tfg install all"), "{text}");
}

#[test]
fn install_rejects_an_unknown_tool() {
    let s = Sandbox::new();
    let o = s.tfg(&["install", "photoshop"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("libreoffice"), "{}", err(&o));
}

#[cfg(unix)]
#[test]
fn install_runs_the_package_manager_for_named_tools_and_all() {
    let s = Sandbox::new();
    fake_brew(&s);
    // A dry run only says what it would do.
    let o = s.tfg(&["install", "all", "--dry-run"]);
    ok(&o);
    assert!(
        out(&o).contains("would run: brew install pandoc"),
        "{}",
        out(&o)
    );
    assert!(!s.log().contains("brew install"), "{}", s.log());
    // Names are forgiving: "FFmpeg" works; no prompt, since asking to install is the answer.
    let o = s.tfg(&["install", "FFmpeg"]);
    ok(&o);
    assert!(s.log().contains("brew install ffmpeg"), "{}", s.log());
    let o = s.tfg(&["install", "ffmpeg"]);
    ok(&o);
    assert!(out(&o).contains("already installed"), "{}", out(&o));
    // The fake brew only knows ffmpeg, so pandoc fails and the exit code says so.
    let o = s.tfg(&["install", "pandoc"]);
    assert!(!o.status.success());
}
