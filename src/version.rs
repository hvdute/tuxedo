//! Build version embedded by `build.rs`.
//!
//! Local builds append `-dev-<short-commit>` to the package version. Release
//! builds set `TUXEDO_RELEASE=1` and use the plain package version instead.

/// Version from `Cargo.toml`, without build metadata.
pub const BASE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Exact build version, including the development commit suffix when present.
pub const VERSION: &str = env!("TUXEDO_VERSION");

/// Build channel selected by `build.rs`.
pub const CHANNEL: &str = env!("TUXEDO_BUILD_CHANNEL");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_its_build_channel() {
        assert!(VERSION.starts_with(BASE_VERSION));
        if CHANNEL == "release" {
            assert_eq!(VERSION, BASE_VERSION);
            return;
        }

        assert_eq!(CHANNEL, "dev");
        let prefix = format!("{BASE_VERSION}-dev-");
        let commit = VERSION
            .strip_prefix(&prefix)
            .expect("development version has a -dev- suffix");
        assert!(
            commit == "unknown"
                || (commit.len() == 7 && commit.bytes().all(|b| b.is_ascii_hexdigit())),
            "development commit must be a 7-character hash or unknown: {commit}"
        );
    }
}
