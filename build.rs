// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Cargo build script generating compile-time version and Git build metadata.

#![forbid(unsafe_code)]

#[path = "build_metadata.rs"]
mod build_metadata;

use std::env;
use std::io;
use std::path::Path;

/// Fallback package version used when `CARGO_PKG_VERSION` is unset.
const DEFAULT_PACKAGE_VERSION: &str = "0.0.0";

/// Runs the Cargo build script to embed Git version metadata at compile time.
fn main() -> io::Result<()> {
    let package_version =
        env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| DEFAULT_PACKAGE_VERSION.to_owned());
    let mut stdout = io::stdout().lock();
    build_metadata::write_version_metadata(Path::new("."), &package_version, &mut stdout)
}
