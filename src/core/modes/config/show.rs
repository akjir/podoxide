// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods config show`.

use std::io::Write;

use crate::core::config::Config;
use crate::core::context::Context;
use crate::error::PodError;
use crate::io::log;

/// Reads the active `pods.conf` file and outputs its raw contents prefixed with 1-based line
/// numbers to `stdout`.
///
/// # Workflow
///
/// 1. Read the raw contents of `context.config.path` via [`Config::read_file`].
/// 2. Print each line prefixed with its 1-based line number via [`log::write_numbered_lines`].
///
/// # Errors
///
/// Returns [`PodError`] if reading the configuration file from disk fails.
pub fn handle<W: Write>(context: &Context, stdout: &mut W) -> Result<(), PodError> {
    let content = Config::read_file(&context.config.path)?;
    log::write_numbered_lines(stdout, &content);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::Context;
    use crate::error::{ConfigErrorKind, PodError};
    use crate::io::system::fs;
    use crate::io::system::test_support::TestTempDir;
    use super::handle;

    #[test]
    fn show_with_outputs_numbered_lines_and_rejects_missing_file() {
        let temp_dir = TestTempDir::new("config_show");
        let config_path = temp_dir.join("pods.conf");
        fs::write_file(
            &config_path,
            "general {\n    editor vim\n    simulate false\n}\n",
        )
        .unwrap();

        let mut context = Context::new();
        context.config = Config::new();
        context.config.path = config_path;

        let mut stdout = Vec::new();
        handle(&context, &mut stdout).unwrap();
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "  1: general {\n  2:     editor vim\n  3:     simulate false\n  4: }\n"
        );

        let mut missing_context = Context::new();
        missing_context.config.path = temp_dir.join("nonexistent.conf");
        let mut error_out = Vec::new();
        let error = handle(&missing_context, &mut error_out).unwrap_err();
        match error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::NotFound);
            }
            other => panic!("expected PodError::Config(NotFound), got {other:?}"),
        }

        let broken_path = temp_dir.join("broken.conf");
        fs::write_file(&broken_path, "general {{{ broken\nsecond line\n").unwrap();
        let mut broken_context = Context::new();
        broken_context.config.path = broken_path;
        let mut broken_stdout = Vec::new();
        handle(&broken_context, &mut broken_stdout).unwrap();
        assert_eq!(
            String::from_utf8(broken_stdout).unwrap(),
            "  1: general {{{ broken\n  2: second line\n"
        );
    }
}
