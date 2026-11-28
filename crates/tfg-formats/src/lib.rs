//! Transfigure conversion backends.
//!
//! Each backend family sits behind a Cargo feature so slim builds are possible.
//! The backends themselves arrive in milestone M1.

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

#[cfg(test)]
mod tests {
    #[test]
    fn default_features_enable_all_native_backends() {
        assert_eq!(super::enabled_backends(), ["images", "data", "archives"]);
    }
}
