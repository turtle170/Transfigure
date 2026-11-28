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
        s
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn run_bin(&self, bin: &str, args: &[&str]) -> Output {
        Command::new(bin)
            .args(args)
            .current_dir(self.dir.path())
            .env("TFG_CONFIG_DIR", self.path("cfg"))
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
        (&["a.png", "a.mp4"], "M3"),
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
fn doctor_is_still_planned() {
    let s = Sandbox::new();
    let o = s.tfg(&["doctor"]);
    assert_eq!(o.status.code(), Some(3));
    assert!(err(&o).contains("TRA-22"));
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
