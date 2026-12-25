// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Entry point for the Podoxide CLI tool (`pods`).

#![forbid(unsafe_code)]

use std::env;
use std::process::ExitCode;

/// Entry point of the `pods` binary that forwards process command-line arguments to [`podoxide::execute`].
fn main() -> ExitCode {
    podoxide::execute(env::args_os().skip(1))
}
