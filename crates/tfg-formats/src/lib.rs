//! Transfigure's built-in conversion backends.
//!
//! Each backend family sits behind a Cargo feature so slim builds are possible.

use std::path::Path;

use tfg_core::{Converter, Engine, Format};

#[cfg(feature = "archives")]
pub mod archive;
#[cfg(feature = "data")]
pub mod data;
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
    v
}

/// An engine with every compiled-in backend registered.
#[allow(clippy::vec_init_then_push)]
pub fn engine() -> Engine {
    // Pushes are feature-gated, so `vec![]` doesn't fit.
    #[allow(unused_mut)]
    let mut converters: Vec<Box<dyn Converter>> = Vec::new();
    #[cfg(feature = "images")]
    converters.push(Box::new(images::Images));
    #[cfg(feature = "data")]
    converters.push(Box::new(data::Data));
    #[cfg(feature = "archives")]
    converters.push(Box::new(archive::Archives));
    Engine::new(converters)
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
        assert_eq!(enabled_backends(), ["images", "data", "archives"]);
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
