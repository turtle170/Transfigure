//! What a file can become, and running the chosen job.

use std::path::{Path, PathBuf};

use tfg_core::format::{self, Category, Format};
use tfg_core::{Engine, Options, Route, job};
use tfg_formats::archive;
use tfg_formats::external::tools::Tool;

/// How a target is produced.
#[derive(Debug, Clone)]
pub enum Kind {
    /// Through the conversion graph.
    Convert(Route),
    /// Packed or compressed with `tfg compress` semantics (works on any file).
    Compress,
    /// Decompressing a single-file stream (`notes.txt.gz` → `notes.txt`).
    Extract,
    /// Possible once these external tools are installed.
    Needs(Vec<&'static Tool>),
}

/// One thing the selected input can turn into.
#[derive(Debug, Clone)]
pub struct Target {
    pub format: &'static Format,
    pub kind: Kind,
}

impl Target {
    pub fn is_lossy(&self) -> bool {
        matches!(&self.kind, Kind::Convert(r) if r.is_lossy())
    }

    /// Section the target is listed under.
    pub fn group(&self) -> &'static str {
        match (&self.kind, self.format.category) {
            (Kind::Needs(_), _) => "Needs a tool",
            (Kind::Extract, _) | (_, Category::Directory) => "Extract",
            (Kind::Compress, _) | (_, Category::Archive | Category::Compressed) => "Compress",
            _ => "Convert",
        }
    }

    /// Short label, e.g. `WebP` or `Folder`.
    pub fn label(&self) -> String {
        match (&self.kind, self.format.category) {
            (Kind::Extract, _) => "Original file".into(),
            (_, Category::Directory) => "Folder".into(),
            _ => self.format.name.into(),
        }
    }

    /// `png → webp`, `directory → zip` …
    pub fn route_text(&self, from: &Format) -> String {
        match &self.kind {
            Kind::Convert(r) => r.describe(),
            Kind::Compress => format!("{} → {}", from.id, self.format.id),
            Kind::Extract => format!("{} → file", from.id),
            Kind::Needs(_) => format!("{} → {}", from.id, self.format.id),
        }
    }

    /// The missing tools, for `Needs` targets.
    pub fn needs(&self) -> &[&'static Tool] {
        match &self.kind {
            Kind::Needs(t) => t,
            _ => &[],
        }
    }

    /// `needs FFmpeg`, `needs Pandoc + LibreOffice`.
    pub fn needs_text(&self) -> Option<String> {
        let n = self.needs();
        (!n.is_empty()).then(|| {
            format!(
                "needs {}",
                n.iter().map(|t| t.name).collect::<Vec<_>>().join(" + ")
            )
        })
    }

    /// Caveats to show before running.
    pub fn notes(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Kind::Convert(r) = &self.kind {
            for e in &r.steps {
                if e.lossy {
                    v.push(format!("{} is lossy", Format::by_id(e.to).name));
                }
                if let Some(n) = e.note {
                    v.push(n.to_string());
                }
            }
        }
        v.dedup();
        v
    }
}

/// The selected input and everything it can become.
#[derive(Debug, Clone)]
pub struct Plan {
    pub input: PathBuf,
    /// `None` when the format couldn't be recognised (it can still be compressed).
    pub from: Option<&'static Format>,
    pub targets: Vec<Target>,
}

const COMPRESS_FILE: &[&str] = &["zip", "7z", "gz", "zst", "xz", "bz2", "lz4", "br"];
/// Display order for archive and compression targets: the common ones first.
const PACK_ORDER: &[&str] = &[
    "zip", "7z", "tar.zst", "tar.gz", "tar.xz", "tar.bz2", "tar.lz4", "tar.br", "tar", "gz", "zst",
    "xz", "bz2", "lz4", "br",
];

fn pack_rank(id: &str) -> usize {
    PACK_ORDER
        .iter()
        .position(|p| *p == id)
        .unwrap_or(PACK_ORDER.len())
}

/// Work out what `input` can become.
pub fn plan(engine: &Engine, input: &Path) -> std::io::Result<Plan> {
    let meta = std::fs::metadata(input)?;
    let from: Option<&'static Format> = if meta.is_dir() {
        Some(Format::by_id("directory"))
    } else {
        format::detect(input)?.map(|d| d.format)
    };
    let mut targets = Vec::new();
    if let Some(f) = from {
        for to in format::FORMATS.iter().filter(|t| t.id != f.id) {
            // Folders are reachable from archives only; that's "extract".
            if to.is_directory() && !matches!(f.category, Category::Archive) {
                continue;
            }
            if let Ok(route) = engine.route(f, to) {
                targets.push(Target {
                    format: to,
                    kind: Kind::Convert(route),
                });
            } else if worth_offering(f, to)
                && let Some(tools) = tfg_formats::missing_tools(engine, f, to)
            {
                targets.push(Target {
                    format: to,
                    kind: Kind::Needs(tools),
                });
            }
        }
        if f.category == Category::Compressed {
            targets.push(Target {
                format: f,
                kind: Kind::Extract,
            });
        }
    }
    // Plain files can always be compressed, whatever they are.
    let packable = from.is_none_or(|f| {
        !matches!(
            f.category,
            Category::Archive | Category::Compressed | Category::Directory
        )
    });
    if packable {
        for id in COMPRESS_FILE {
            let to = Format::by_id(id);
            if !targets.iter().any(|t| t.format.id == to.id) {
                targets.push(Target {
                    format: to,
                    kind: Kind::Compress,
                });
            }
        }
    }
    let order = |t: &Target| match t.group() {
        "Convert" => 0,
        "Extract" => 1,
        "Compress" => 2,
        _ => 3,
    };
    targets.sort_by_key(|t| {
        let pack = if order(t) == 2 {
            pack_rank(t.format.id)
        } else {
            0
        };
        (order(t), pack, t.is_lossy(), steps(t), t.format.name)
    });
    Ok(Plan {
        input: input.to_path_buf(),
        from,
        targets,
    })
}

/// Only list "needs a tool" targets that are a direct job for that tool (or PDF), so an
/// MP4 offers MP3 and GIF but not every image format reachable through the GIF.
fn worth_offering(from: &'static Format, to: &'static Format) -> bool {
    to.id == "pdf"
        || tfg_formats::full_engine()
            .route(from, to)
            .is_ok_and(|r| r.steps.len() == 1)
}

fn steps(t: &Target) -> usize {
    match &t.kind {
        Kind::Convert(r) => r.steps.len(),
        _ => 1,
    }
}

/// Where running `target` on `plan.input` writes (before ` (1)` de-duplication).
pub fn output_for(plan: &Plan, target: &Target, out_dir: Option<&Path>) -> PathBuf {
    match &target.kind {
        Kind::Convert(_) => job::default_output(
            &plan.input,
            plan.from.expect("convert targets have a source format"),
            target.format,
            out_dir,
        ),
        Kind::Compress => archive::compress_output(&plan.input, target.format, out_dir),
        Kind::Extract => archive::extract_output(&plan.input, target.format, out_dir),
        Kind::Needs(_) => job::default_output(
            &plan.input,
            plan.from.expect("needs targets have a source format"),
            target.format,
            out_dir,
        ),
    }
}

/// Everything needed to run one job on a worker thread.
#[derive(Debug, Clone)]
pub struct Spec {
    pub input: PathBuf,
    pub from: Option<&'static Format>,
    pub target: Target,
    pub output: PathBuf,
    pub opts: Options,
    pub overwrite: bool,
}

/// Run a job, reporting each step. Returns the final output path.
pub fn run(
    engine: &Engine,
    spec: &Spec,
    on_step: &dyn Fn(usize, usize),
) -> Result<PathBuf, tfg_core::Error> {
    match &spec.target.kind {
        Kind::Convert(route) => {
            let j = job::Job {
                input: spec.input.clone(),
                output: spec.output.clone(),
                from: spec.from.expect("convert has a source"),
                to: spec.target.format,
                route: route.clone(),
            };
            job::run_job(engine, &j, &spec.opts, spec.overwrite, &|i, n, _, _| {
                on_step(i, n)
            })
        }
        Kind::Compress => {
            on_step(0, 1);
            job::write_atomically(&spec.output, spec.overwrite, |staged| {
                archive::compress_into(&spec.input, spec.target.format, staged, spec.opts.quality)
            })
        }
        Kind::Extract => {
            on_step(0, 1);
            job::write_atomically(&spec.output, spec.overwrite, |staged| {
                archive::extract_into(&spec.input, spec.target.format, staged)
            })
        }
        Kind::Needs(_) => Err(tfg_core::Error::NoRoute {
            from: spec.from.map(|f| f.id).unwrap_or("?"),
            to: spec.target.format.id,
            hint: format!(" ({})", spec.target.needs_text().unwrap_or_default()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Built-in backends only, so results don't depend on what's installed here.
    fn engine() -> Engine {
        tfg_formats::builtin_engine()
    }

    #[test]
    fn png_offers_images_then_compression() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        image_fixture(&p);
        let plan = plan(&engine(), &p).unwrap();
        assert_eq!(plan.from.unwrap().id, "png");
        let ids: Vec<&str> = plan.targets.iter().map(|t| t.format.id).collect();
        assert!(ids.contains(&"webp") && ids.contains(&"jpeg") && ids.contains(&"zip"));
        assert!(!ids.contains(&"png"), "never offers its own format");
        assert!(!ids.contains(&"json"), "no cross-kind targets");
        assert_eq!(plan.targets[0].group(), "Convert");
        let groups: Vec<&str> = plan.targets.iter().map(|t| t.group()).collect();
        let first_pack = groups.iter().position(|g| *g == "Compress").unwrap();
        assert!(
            groups[first_pack..]
                .iter()
                .all(|g| matches!(*g, "Compress" | "Needs a tool"))
        );
        // png → heic is offered, flagged as needing ImageMagick, after everything else.
        let heic = plan.targets.iter().find(|t| t.format.id == "heic").unwrap();
        assert_eq!(heic.needs_text().as_deref(), Some("needs ImageMagick"));
        assert_eq!(groups.last(), Some(&"Needs a tool"));
        // Lossless targets are listed before lossy ones.
        let first_lossy = plan.targets.iter().position(|t| t.is_lossy()).unwrap();
        assert!(plan.targets[..first_lossy].iter().all(|t| !t.is_lossy()));
    }

    #[test]
    fn folder_offers_archives_only() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("x.txt"), "hi").unwrap();
        let plan = plan(&engine(), d.path()).unwrap();
        assert!(
            plan.targets
                .iter()
                .all(|t| t.format.category == Category::Archive)
        );
        assert!(plan.targets.iter().any(|t| t.format.id == "tar.zst"));
    }

    #[test]
    fn unknown_file_can_still_be_compressed_and_run() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("notes.txt");
        std::fs::write(&p, "hello hello hello").unwrap();
        let plan = plan(&engine(), &p).unwrap();
        assert!(plan.from.is_none());
        let gz = plan.targets.iter().find(|t| t.format.id == "gz").unwrap();
        let out = output_for(&plan, gz, None);
        assert_eq!(out, d.path().join("notes.txt.gz"));
        let spec = Spec {
            input: p.clone(),
            from: None,
            target: gz.clone(),
            output: out,
            opts: Options::default(),
            overwrite: false,
        };
        let written = run(&engine(), &spec, &|_, _| {}).unwrap();
        assert!(written.exists());

        // …and the .gz offers extraction back to the original.
        let plan = super::plan(&engine(), &written).unwrap();
        let back = plan
            .targets
            .iter()
            .find(|t| matches!(t.kind, Kind::Extract))
            .unwrap();
        assert_eq!(output_for(&plan, back, None), p);
    }

    #[test]
    fn archive_offers_folder_extract() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("site");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("index.html"), "<p>").unwrap();
        let plan = plan(&engine(), &src).unwrap();
        let zip = plan.targets.iter().find(|t| t.format.id == "zip").unwrap();
        let spec = Spec {
            input: src.clone(),
            from: plan.from,
            target: zip.clone(),
            output: output_for(&plan, zip, None),
            opts: Options::default(),
            overwrite: false,
        };
        let z = run(&engine(), &spec, &|_, _| {}).unwrap();
        let plan = super::plan(&engine(), &z).unwrap();
        let folder = plan
            .targets
            .iter()
            .find(|t| t.format.is_directory())
            .unwrap();
        assert_eq!(folder.group(), "Extract");
        assert_eq!(folder.label(), "Folder");
    }

    fn image_fixture(p: &Path) {
        // A 2×2 PNG, written by hand so the test needs no image crate.
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00,
            0x00, 0xFD, 0xD4, 0x9A, 0x73, 0x00, 0x00, 0x00, 0x12, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x44, 0x0C, 0x50, 0x0C, 0x00, 0x24, 0xF0, 0x03,
            0xFD, 0x2B, 0x10, 0x9A, 0xE4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
            0x42, 0x60, 0x82,
        ];
        std::fs::write(p, PNG).unwrap();
    }
}
