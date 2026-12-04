// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Internal library backing the Podoxide CLI tool (`pods`).
//!
//! Podoxide is distributed as the `pods` command-line binary and does not provide a stable public
//! Rust library API.

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod core;
#[doc(hidden)]
pub mod error;
#[doc(hidden)]
pub mod io;
#[doc(hidden)]
pub mod utilities;
