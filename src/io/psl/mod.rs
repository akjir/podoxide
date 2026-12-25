// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unified PodScript Language (PSL) scanner, parser, and intermediate AST.

pub mod ast;
pub mod parser;
mod scanner;

#[cfg(test)]
mod error_tests;
#[cfg(test)]
mod tests;

pub use self::ast::{PslBlock, PslDirective, PslDocument, PslStatement};
pub use self::parser::parse_psl;

/// Maximum arguments allowed on a single block header or directive.
pub const MAX_ARGS_PER_STMT: usize = 64;
/// Maximum total blocks allowed per PSL document.
pub const MAX_BLOCKS_PER_DOC: usize = 256;
/// Maximum input size in bytes (1 MiB) before rejecting input.
pub const MAX_FILE_BYTES: usize = 1_048_576;
/// Maximum `{ ... }` block nesting depth.
pub const MAX_NESTING_DEPTH: usize = 8;
/// Maximum directives and sub-blocks allowed inside a single block.
pub const MAX_STMTS_PER_BLOCK: usize = 512;
