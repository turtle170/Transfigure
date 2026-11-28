//! Transfigure core: the format registry, conversion graph and job runner.
//!
//! Milestone M0 only provides build metadata; the registry and graph arrive in M1.

/// The Transfigure version, taken from the workspace `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The product name.
pub const NAME: &str = "Transfigure";

/// One-line description shown in `--help`.
pub const TAGLINE: &str = "Anything-to-anything converter, compressor and decompressor";

/// The target triple this binary was built for, e.g. `aarch64-apple-darwin`.
pub fn target() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

/// The long version string printed by `tfg --version`.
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
