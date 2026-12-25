// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods recipe edit <recipe>`.

use std::io::Write;

use crate::core::context::Context;
use crate::core::modes::targets;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Opens the specified `.pod` recipe file in the external editor configured in `pods.conf` and returns its [`ExecOutcome`].
///
/// # Workflow
///
/// 1. Extract `<recipe>` (`context.parameters[0]`) and verify that `<recipe>` belongs to at
///    least one group in `context.config.recipes.groups`.
/// 2. Verify that `context.config.editor` is non-empty; return an error if no editor is
///    configured.
/// 3. Construct the target path `<recipes.path>/<recipe>.pod` without reading or parsing the
///    `.pod` file contents.
/// 4. Execute `<editor> <full_path>` interactively via `src/io/exec/command.rs` (or print
///    the command without executing it when `context.is_simulated()` is `true`).
///
/// # Errors
///
/// Returns [`PodError`] if `<recipe>` is not registered in `pods.conf`, `general.editor` is
/// empty, or spawning the editor process fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let recipe_name = targets::require_registered_recipe_name(context)?;
    let recipe_path = targets::build_recipe_path(&context.config.recipes.path, recipe_name)?;
    targets::edit_file_with_editor(
        &context.config.editor,
        &recipe_path,
        context.is_simulated(),
        stdout,
        stderr,
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::core::context::Context;
    use crate::error::{CliErrorKind, ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::log::DebugGuard;
    use super::handle;

    fn build_edit_context() -> Context {
        let mut context = Context::new();
        context.config.editor = String::from("vim");
        context.config.recipes.path = PathBuf::from("./recipes");
        context
            .config
            .recipes
            .groups
            .insert(String::from("all"), vec![String::from("example-app")]);
        context.config.simulate = true;
        context.parameters = vec![String::from("example-app")];
        context
    }

    #[test]
    fn edit_with_executes_and_logs_debug_when_not_simulated() {
        let mut context = build_edit_context();
        context.config.editor = String::from("false");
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
            "DEBUG: Execute: false ./recipes/example-app.pod\nWARNING: Command exited with code '1'.\n"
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
    fn edit_with_rejects_missing_target_unregistered_recipe_and_invalid_editor_or_path() {
        let mut context = build_edit_context();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        context.parameters.clear();
        let missing_target = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match missing_target {
            PodError::Cli(cli_error) => assert_eq!(cli_error.kind, CliErrorKind::MissingTarget),
            other => panic!("expected PodError::Cli(MissingTarget), got {other:?}"),
        }

        context.parameters = vec![String::from("unknown")];
        let unknown_recipe = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match unknown_recipe {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::RecipeNotFound);
            }
            other => panic!("expected PodError::Config(RecipeNotFound), got {other:?}"),
        }

        context.parameters = vec![String::from("example-app")];
        context.config.editor = String::new();
        let missing_editor = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match missing_editor {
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
        for invalid_recipes_path in ["", "../recipes", "-recipes"] {
            context.config.recipes.path = PathBuf::from(invalid_recipes_path);
            let error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
            match error {
                PodError::Config(config_error) => {
                    assert_eq!(config_error.kind, ConfigErrorKind::InvalidPath);
                }
                other => panic!(
                    "expected PodError::Config(InvalidPath) for {invalid_recipes_path:?}, got {other:?}"
                ),
            }
        }
    }

    #[test]
    fn edit_with_simulates_editor_command_and_escapes_paths() {
        let mut context = build_edit_context();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        handle(&context, &mut stdout, &mut stderr).unwrap();
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "vim ./recipes/example-app.pod\n"
        );
        assert!(stderr.is_empty());

        context.config.recipes.path = PathBuf::from("./my recipes/O'Hara");
        let mut quoted_stdout = Vec::new();
        handle(&context, &mut quoted_stdout, &mut stderr).unwrap();
        assert_eq!(
            String::from_utf8(quoted_stdout).unwrap(),
            "vim './my recipes/O'\\''Hara/example-app.pod'\n"
        );

        context.config.simulate = false;
        context.flags.set_simulate(true);
        context.config.recipes.path = PathBuf::from("./recipes");
        let mut flag_stdout = Vec::new();
        handle(&context, &mut flag_stdout, &mut stderr).unwrap();
        assert_eq!(
            String::from_utf8(flag_stdout).unwrap(),
            "vim ./recipes/example-app.pod\n"
        );
        assert!(stderr.is_empty());
    }
}
