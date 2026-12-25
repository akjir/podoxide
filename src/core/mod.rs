// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Core domain models, CLI argument parsing, runtime context, and mode orchestration.

pub mod cli;
pub(crate) mod completion;
pub mod config;
pub mod constants;
pub mod container;
pub mod context;
pub mod modes;
pub mod pod;
pub mod recipe;
pub mod update;
