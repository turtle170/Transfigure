//! Transfigure's built-in conversion backends.
//!
//! Each backend family sits behind a Cargo feature so slim builds are possible.

use std::path::Path;

use tfg_core::{Converter, Engine, Format};

#[cfg(feature = "archives")]
pub mod archive;
#[cfg(feature = "data")]
pub mod data;
#[cfg(feature = "external")]
pub mod external;
#[cfg(feature = "images")]
pub mod images;

/// Backend families compiled into this build.
pub fn enabled_backends() -> Vec<&'static str> {
    let mut v = Vec::new();
    if cfg!(feature = "images") {
        v.push("images");
    }
    if cfg!(feature = "data") {
        v.push("data");
    }
    if cfg!(feature = "archives") {
        v.push("archives");
    }
    if cfg!(feature = "external") {
        v.push("external");
    }
    v
}

/// An engine with every compiled-in backend, plus the external tools found on this machine.
pub fn engine() -> Engine {
    #[cfg(feature = "external")]
    {
        engine_for(&external::tools::Available::detect())
    }
    #[cfg(not(feature = "external"))]
    {
        builtin_engine()
    }
}

/// An engine with only the built-in (pure Rust) backends.
pub fn builtin_engine() -> Engine {
    #[cfg(feature = "archives")]
    archive::set_sevenzip(None);
    Engine::new(builtin())
}

/// An engine with the built-in backends plus the given external tools. Also switches
/// on the speed-ups among them (7-Zip for .7z), process-wide.
#[cfg(feature = "external")]
pub fn engine_for(tools: &external::tools::Available) -> Engine {
    #[cfg(feature = "archives")]
    archive::set_sevenzip(tools.get("7zip").map(|f| f.path.clone()));
    engine_with(tools, true)
}

/// `system`: include the tools the OS ships (macOS's sips, avconvert, afconvert).
#[cfg(feature = "external")]
fn engine_with(tools: &external::tools::Available, system: bool) -> Engine {
    use external::*;
    let mut c = builtin();
    if let Some(f) = tools.get("ffmpeg") {
        c.push(Box::new(Ffmpeg(f.clone())));
    }
    if let Some(f) = tools.get("pandoc") {
        c.push(Box::new(Pandoc(f.clone())));
    }
    if let Some(f) = tools.get("libreoffice") {
        c.push(Box::new(LibreOffice(f.clone())));
    }
    if let Some(f) = tools.get("imagemagick") {
        c.push(Box::new(ImageMagick(f.clone())));
    }
    // A Mac converts HEIC, video and audio with its own tools when nothing else can.
    #[cfg(all(target_os = "macos", feature = "images"))]
    if system && macos::available() {
        c.push(Box::new(macos::MacOs));
    }
    #[cfg(not(all(target_os = "macos", feature = "images")))]
    let _ = system;
    Engine::new(c)
}

/// An engine as if every external tool were installed (built once).
#[cfg(feature = "external")]
pub fn full_engine() -> &'static Engine {
    static FULL: std::sync::OnceLock<Engine> = std::sync::OnceLock::new();
    // Only for "what would need a tool" questions: it must not switch speed-ups on.
    // Nor include the OS's own tools: the question is what installing something would add.
    FULL.get_or_init(|| engine_with(&external::tools::Available::all(), false))
}

/// When `engine` can't convert `from` → `to` but would with more tools installed, the
/// tools that are missing (in route order). `None` if no tool would help.
#[cfg(feature = "external")]
pub fn missing_tools(
    engine: &Engine,
    from: &'static Format,
    to: &'static Format,
) -> Option<Vec<&'static external::tools::Tool>> {
    if engine.route(from, to).is_ok() {
        return None;
    }
    let route = full_engine().route(from, to).ok()?;
    let have = engine.backends();
    let mut missing = Vec::new();
    for e in &route.steps {
        if let Some(t) = external::tools::by_id(e.backend)
            && !have.contains(&e.backend)
            && !missing
                .iter()
                .any(|m: &&external::tools::Tool| m.id == t.id)
        {
            missing.push(t);
        }
    }
    (!missing.is_empty()).then_some(missing)
}

#[allow(clippy::vec_init_then_push)]
fn builtin() -> Vec<Box<dyn Converter>> {
    // Pushes are feature-gated, so `vec![]` doesn't fit.
    #[allow(unused_mut)]
    let mut converters: Vec<Box<dyn Converter>> = Vec::new();
    #[cfg(feature = "images")]
    converters.push(Box::new(images::Images));
    #[cfg(feature = "data")]
    converters.push(Box::new(data::Data));
    #[cfg(feature = "archives")]
    converters.push(Box::new(archive::Archives));
    converters
}

/// Format-specific details for `tfg info` (dimensions, entry counts …).
pub fn inspect(format: &Format, path: &Path) -> Vec<(String, String)> {
    let _ = path;
    let found: Option<Vec<(String, String)>> = match format.category {
        #[cfg(feature = "images")]
        tfg_core::Category::Image => images::inspect(path),
        #[cfg(feature = "data")]
        tfg_core::Category::Data => data::inspect(format.id, path),
        #[cfg(feature = "archives")]
        tfg_core::Category::Archive => archive::inspect(format.id, path),
        _ => None,
    };
    found.unwrap_or_default()
}

/// `1536` → `1.5 KiB`.
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_features_enable_all_native_backends() {
        assert_eq!(
            enabled_backends(),
            ["images", "data", "archives", "external"]
        );
    }

    #[test]
    fn missing_tools_names_what_to_install() {
        let e = builtin_engine();
        let f = Format::by_id;
        let need = |a, b| {
            missing_tools(&e, f(a), f(b))
                .map(|v| v.iter().map(|t| t.id).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        assert_eq!(need("mp4", "mp3"), ["ffmpeg"]);
        assert_eq!(need("heic", "jpeg"), ["imagemagick"]);
        assert_eq!(need("docx", "pdf"), ["libreoffice"]);
        assert_eq!(need("md", "html"), ["pandoc"]);
        let md_pdf = need("md", "pdf");
        assert!(md_pdf.contains(&"libreoffice"), "{md_pdf:?}");
        assert!(need("png", "jpeg").is_empty(), "already possible");
        assert!(need("png", "mp3").is_empty(), "no tool helps");
    }

    #[test]
    fn engine_routes_across_backends() {
        let e = engine();
        let r = e
            .route(Format::by_id("tar.gz"), Format::by_id("zip"))
            .unwrap();
        assert_eq!(r.describe(), "tar.gz → directory → zip");
        let r = e
            .route(Format::by_id("tar.gz"), Format::by_id("tar.zst"))
            .unwrap();
        assert_eq!(r.steps.len(), 1, "outer re-compression is direct");
        assert!(
            e.route(Format::by_id("png"), Format::by_id("json"))
                .is_err()
        );
    }

    #[test]
    fn human_bytes_formats() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MiB");
    }
}
