// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods config edit`.

use std::io::Write;

use crate::core::config;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Opens the active `pods.conf` configuration file in the configured external editor and returns its [`ExecOutcome`].
///
/// # Workflow
///
/// 1. Use `context.config` already loaded from `context.config.path`. Never read or parse
///    any `.pod` recipe files.
/// 2. Verify that `context.config.editor` is non-empty and structurally valid; return an error
///    if no editor is configured or the value is invalid.
/// 3. Execute `<editor> <config.path>` interactively via `src/io/exec/command.rs` (or print
///    the command without executing it when `context.is_simulated()` is `true`).
///
/// # Errors
///
/// Returns [`PodError`] if `general.editor` is empty or invalid, `config.path` is invalid, or
/// spawning the editor process fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    config::validate_load_path(&context.config.path)?;
    targets::edit_file_with_editor(
        &context.config.editor,
        &context.config.path,
        context.is_simulated(),
        stdout,
        stderr,
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use crate::core::context::Context;
    use crate::error::{ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::log::DebugGuard;
    use super::handle;

    #[test]
    fn edit_with_executes_and_logs_debug_when_not_simulated() {
        let mut context = Context::new();
        context.config.editor = String::from("false");
        context.config.path = PathBuf::from("./configs/staging.conf");
        context.config.simulate = false;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let failed_outcome = {
            let _debug_guard = DebugGuard::new(true);
            handle(&context, &mut stdout, &mut stderr).unwrap()
        };

        assert_eq!(failed_outcome, ExecOutcome::Failed);
        assert!(stdout.is_empty());
        assert_eq!(
            String::from_utf8(stderr).unwrap(),
            "DEBUG: Execute: false ./configs/staging.conf\nWARNING: Command exited with code '1'.\n"
        );

        context.config.editor = String::from("true");
        let mut ok_stdout = Vec::new();
        let mut ok_stderr = Vec::new();
        assert_eq!(
            handle(&context, &mut ok_stdout, &mut ok_stderr).unwrap(),
            ExecOutcome::Succeeded
        );
        assert!(ok_stdout.is_empty());
        assert!(ok_stderr.is_empty());
    }

    #[test]
    fn edit_with_rejects_missing_or_invalid_editor_and_path() {
        let mut context = Context::new();
        context.config.editor = String::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let missing_error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match missing_error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::MissingEditor);
            }
            other => panic!("expected PodError::Config(MissingEditor), got {other:?}"),
        }

        for invalid_editor in ["-vim", "../vim", "vim -u NONE", "vim\n"] {
            context.config.editor = String::from(invalid_editor);
            let error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
            match error {
                PodError::Config(config_error) => {
                    assert_eq!(config_error.kind, ConfigErrorKind::InvalidPath);
                }
                other => panic!(
                    "expected PodError::Config(InvalidPath) for {invalid_editor:?}, got {other:?}"
                ),
            }
        }

        context.config.editor = String::from("vim");
        for invalid_path in [
            "",
            ".",
            "..",
            "-pods.conf",
            "../pods.conf",
            "./.conf",
            "/etc/passwd",
            "./secret.txt",
            "./.pod",
        ] {
            context.config.path = PathBuf::from(invalid_path);
            let error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
            match error {
                PodError::Config(config_error) => {
                    assert_eq!(config_error.kind, ConfigErrorKind::InvalidPath);
                }
                other => panic!(
                    "expected PodError::Config(InvalidPath) for {invalid_path:?}, got {other:?}"
                ),
            }
        }

        context.config.path = PathBuf::from(OsString::from_vec(vec![b'.', b'/', 0xFF, b'.', b'c']));
        let non_utf8_error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match non_utf8_error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::InvalidPath);
            }
            other => panic!("expected PodError::Config(InvalidPath), got {other:?}"),
        }
    }

    #[test]
    fn edit_with_simulates_editor_command_and_escapes_paths() {
        let mut context = Context::new();
        context.config.editor = String::from("vim");
        context.config.path = PathBuf::from("./pods.conf");
        context.config.simulate = true;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        handle(&context, &mut stdout, &mut stderr).unwrap();
        assert_eq!(String::from_utf8(stdout).unwrap(), "vim ./pods.conf\n");
        assert!(stderr.is_empty());

        context.config.path = PathBuf::from("./my configs/O'Hara.conf");
        let mut quoted_stdout = Vec::new();
        handle(&context, &mut quoted_stdout, &mut stderr).unwrap();
        assert_eq!(
            String::from_utf8(quoted_stdout).unwrap(),
            "vim './my configs/O'\\''Hara.conf'\n"
        );

        context.config.simulate = false;
        context.flags.set_simulate(true);
        context.config.path = PathBuf::from("./pods.conf");
        let mut flag_stdout = Vec::new();
        handle(&context, &mut flag_stdout, &mut stderr).unwrap();
        assert_eq!(String::from_utf8(flag_stdout).unwrap(), "vim ./pods.conf\n");
        assert!(stderr.is_empty());
    }
}
