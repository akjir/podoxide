// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Global application metadata and compile-time version constants for Podoxide.

/// Application display name.
pub const APP_NAME: &str = "Podoxide";

/// Application version with SemVer 2.0.0 build metadata dynamically generated at compile time.
pub const APP_VERSION: &str = env!("PODOXIDE_FULL_VERSION");

#[cfg(test)]
mod tests {
    use super::{APP_NAME, APP_VERSION};

    #[test]
    fn global_application_constants_match_expected_format() {
        assert_eq!(APP_NAME, "Podoxide");
        let base_version = env!("CARGO_PKG_VERSION");
        assert!(
            !APP_VERSION.starts_with('v'),
            "version must not include a leading 'v' prefix: {APP_VERSION:?}"
        );
        if let Some(metadata) = APP_VERSION.strip_prefix(&format!("{base_version}+")) {
            let clean_metadata = metadata.strip_suffix(".dev").unwrap_or(metadata);
            let (count, hash) = clean_metadata
                .split_once('.')
                .expect("expected '<count>.<hash>' build metadata");
            assert!(
                !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit()),
                "expected numeric commit count in {APP_VERSION:?}"
            );
            assert!(
                !hash.is_empty() && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "expected hexadecimal commit hash in {APP_VERSION:?}"
            );
        } else {
            assert_eq!(
                APP_VERSION, base_version,
                "expected clean base version outside Git checkout, got {APP_VERSION:?}"
            );
        }
    }
}
