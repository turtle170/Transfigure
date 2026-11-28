//! Transfigure core: the format registry, conversion graph, engine, jobs and config.

pub mod config;
pub mod convert;
pub mod format;
pub mod graph;
pub mod job;

pub use convert::{BoxError, Converter, EdgeSpec, Engine, Error, Options, Quality};
pub use format::{Category, Format};
pub use graph::{Edge, Route};

/// The Transfigure version, taken from the workspace `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The product name.
pub const NAME: &str = "Transfigure";

/// One-line description shown in `--help`.
pub const TAGLINE: &str = "Anything-to-anything converter, compressor and decompressor";

/// The platform this binary was built for, e.g. `aarch64-macos`.
pub fn target() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

/// The long version string, e.g. `Transfigure 0.1.0 (aarch64-macos)`.
pub fn long_version() -> String {
    format!("{NAME} {VERSION} ({})", target())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_like() {
        assert_eq!(VERSION.split('.').count(), 3, "version was {VERSION}");
    }

    #[test]
    fn long_version_names_product_and_target() {
        let v = long_version();
        assert!(v.starts_with("Transfigure "));
        assert!(v.contains(std::env::consts::OS));
    }
}
