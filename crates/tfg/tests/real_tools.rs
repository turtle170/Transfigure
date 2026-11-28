//! Conversions through the real external tools (ffmpeg, pandoc, LibreOffice, ImageMagick, 7-Zip).
//!
//! These are `#[ignore]`d so a normal `cargo test` never depends on what's installed. CI
//! installs the tools on Linux and runs them with `cargo test --test real_tools -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir(tempfile::TempDir);

impl Dir {
    fn new() -> Self {
        let d = Dir(tempfile::tempdir().unwrap());
        std::fs::create_dir(d.path("cfg")).unwrap();
        d
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn tfg(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tfg"))
            .args(args)
            .current_dir(self.0.path())
            .env("TFG_CONFIG_DIR", self.path("cfg"))
            .env("NO_COLOR", "1")
            .output()
            .unwrap()
    }

    /// Run tfg and check the output exists, is non-empty and is detected as `format`.
    fn convert(&self, input: &str, output: &str, format: &str) {
        let o = self.tfg(&[input, output, "--no"]);
        assert!(
            o.status.success(),
            "tfg {input} {output}:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let out = self.path(output);
        let len = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        assert!(len > 0, "{output} is empty");
        let info = self.tfg(&["info", output, "--json"]);
        let v: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
        assert_eq!(v["format"], format, "{output} detected as {}", v["format"]);
    }

    fn sh(&self, program: &str, args: &[&str]) {
        let o = Command::new(program)
            .args(args)
            .current_dir(self.0.path())
            .output()
            .unwrap_or_else(|e| panic!("{program}: {e}"));
        assert!(
            o.status.success(),
            "{program}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

fn starts_with(p: &Path, magic: &[u8]) -> bool {
    std::fs::read(p).is_ok_and(|b| b.starts_with(magic))
}

#[test]
#[ignore = "needs ffmpeg"]
fn ffmpeg_audio_and_video() {
    let d = Dir::new();
    d.sh(
        "ffmpeg",
        &[
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "tone.wav",
        ],
    );
    d.convert("tone.wav", "tone.mp3", "mp3");
    d.convert("tone.wav", "tone.flac", "flac");
    d.convert("tone.mp3", "tone.ogg", "ogg");
    d.sh(
        "ffmpeg",
        &[
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=161x121:rate=10",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=1",
            "-shortest",
            "-c:v",
            "ffv1",
            "clip.mkv",
        ],
    );
    // Odd frame size on purpose: the yuv420p scale filter must make it even.
    d.convert("clip.mkv", "clip.mp4", "mp4");
    d.convert("clip.mp4", "clip.webm", "webm");
    d.convert("clip.mp4", "sound.mp3", "mp3");
    d.convert("clip.mp4", "clip.gif", "gif");
    assert!(starts_with(&d.path("clip.gif"), b"GIF89a"));
    // A location tag (as phones write) must not survive; the title must.
    d.sh(
        "ffmpeg",
        &[
            "-loglevel",
            "error",
            "-i",
            "clip.mp4",
            "-c",
            "copy",
            "-metadata",
            "location=+40.7128-074.0060/",
            "-metadata",
            "title=Holiday",
            "tagged.mov",
        ],
    );
    d.convert("tagged.mov", "clean.mp4", "mp4");
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format_tags",
            "-of",
            "default",
        ])
        .arg(d.path("clean.mp4"))
        .output()
        .unwrap();
    let tags = String::from_utf8_lossy(&probe.stdout).to_lowercase();
    assert!(
        !tags.contains("location") && !tags.contains("40.7128"),
        "{tags}"
    );
    assert!(tags.contains("holiday"), "{tags}");
}

#[test]
#[ignore = "needs pandoc"]
fn pandoc_documents() {
    let d = Dir::new();
    std::fs::write(
        d.path("notes.md"),
        "# Notes\n\nSome *text* and a [link](https://example.com).\n",
    )
    .unwrap();
    d.convert("notes.md", "notes.html", "html");
    let html = std::fs::read_to_string(d.path("notes.html")).unwrap();
    assert!(html.contains("<em>text</em>"), "{html}");
    d.convert("notes.md", "notes.docx", "docx");
    d.convert("notes.docx", "back.md", "md");
    assert!(
        std::fs::read_to_string(d.path("back.md"))
            .unwrap()
            .contains("Notes")
    );
    d.convert("notes.md", "notes.epub", "epub");
}

#[test]
#[ignore = "needs pandoc and LibreOffice"]
fn libreoffice_office_and_pdf() {
    let d = Dir::new();
    std::fs::write(d.path("memo.md"), "# Memo\n\nHello from tfg.\n").unwrap();
    // md → docx (pandoc) → pdf (LibreOffice): a two-tool route.
    d.convert("memo.md", "memo.pdf", "pdf");
    assert!(starts_with(&d.path("memo.pdf"), b"%PDF"));
    std::fs::write(d.path("sheet.csv"), "name,qty\napple,3\npear,5\n").unwrap();
    d.convert("sheet.csv", "sheet.xlsx", "xlsx");
    d.convert("sheet.xlsx", "sheet.pdf", "pdf");
    d.convert("sheet.xlsx", "round.csv", "csv");
    let csv = std::fs::read_to_string(d.path("round.csv")).unwrap();
    assert!(csv.contains("apple") && csv.contains('5'), "{csv}");
}

#[test]
#[ignore = "needs ImageMagick"]
fn imagemagick_svg() {
    let d = Dir::new();
    std::fs::write(
        d.path("logo.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#8B7CFF"/></svg>"##,
    )
    .unwrap();
    d.convert("logo.svg", "logo.png", "png");
    // svg → png (ImageMagick) → webp (built in).
    d.convert("logo.svg", "logo.webp", "webp");
}

#[test]
#[ignore = "needs the tools"]
fn doctor_finds_installed_tools() {
    let d = Dir::new();
    let o = d.tfg(&["doctor", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    for t in v["tools"].as_array().unwrap() {
        assert_eq!(t["found"], true, "{t}");
        assert!(t["version"].is_string(), "{t}");
    }
}

#[test]
#[ignore = "needs 7-Zip"]
fn seven_zip_writes_7z_and_the_files_come_back_identical() {
    let d = Dir::new();
    let src = d.path("site");
    std::fs::create_dir_all(src.join("css")).unwrap();
    std::fs::create_dir_all(src.join("empty")).unwrap();
    std::fs::write(src.join("index.html"), "<h1>hi</h1>".repeat(500)).unwrap();
    std::fs::write(src.join("css/style.css"), "body{}").unwrap();
    std::fs::write(src.join(".hidden"), "dot").unwrap();
    let o = d.tfg(&["compress", "site", "--as", "7z", "--no"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(!e.contains("faster with"), "7-Zip should be in use: {e}");
    let o = d.tfg(&["extract", "site.7z", "-o", "back"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let back = d.path("back/site");
    assert_eq!(
        std::fs::read(back.join("index.html")).unwrap(),
        std::fs::read(src.join("index.html")).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(back.join(".hidden")).unwrap(),
        "dot"
    );
    assert!(back.join("empty").is_dir());
}
