// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Host environment and filesystem I/O modules.

pub mod env;
pub mod fs;
mod path_resolve;
#[cfg(test)]
pub(crate) mod test_support;
