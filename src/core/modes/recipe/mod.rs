// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Recipe mode (`pods recipe` / `pods rec`) action dispatcher.

pub mod edit;
pub mod inspect;
pub mod list;
pub mod show;

use std::io::Write;

use crate::core::context::{Context, Mode, RecipeAction};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `recipe` mode execution to the resolved sub-action (`edit`, `help`, `inspect`,
/// `list`, or `show`).
///
/// # Workflow
///
/// 1. Log that `recipe` mode is active when debug logging is enabled.
/// 2. Route [`RecipeAction`] in enum declaration order (`Edit`, `Help`, `Inspect`, `List`,
///    `Show`) to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: RecipeAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Recipe mode is used.");
    match action {
        RecipeAction::Edit => edit::handle(context, stdout, stderr),
        RecipeAction::Help => help::handle(Mode::Recipe, stdout),
        RecipeAction::Inspect => {
            inspect::handle(context, stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
        RecipeAction::List => {
            list::handle(context, stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
        RecipeAction::Show => {
            show::handle(context, stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{Context, RecipeAction};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_recipe_actions() {
        let (_workspace, config_path) = write_sample_workspace("recipe_routes");
        let sample_config = Config::load(&config_path).unwrap();

        for action in [
            RecipeAction::Edit,
            RecipeAction::Help,
            RecipeAction::Inspect,
            RecipeAction::List,
            RecipeAction::Show,
        ] {
            let mut context = Context::new();
            context.config = sample_config.clone();
            if matches!(
                action,
                RecipeAction::Edit | RecipeAction::Inspect | RecipeAction::Show
            ) {
                context.parameters = vec![String::from("recipe")];
            }
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            assert_eq!(
                handle(&context, action, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected recipe::{action} to succeed"
            );
        }

        let mut failing_editor = Context::new();
        failing_editor.config = sample_config;
        failing_editor.config.editor = String::from("false");
        failing_editor.config.simulate = false;
        failing_editor.parameters = vec![String::from("recipe")];
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            handle(
                &failing_editor,
                RecipeAction::Edit,
                &mut stdout,
                &mut stderr
            )
            .unwrap(),
            ExecOutcome::Failed,
            "recipe edit must propagate non-zero editor exit as ExecOutcome::Failed"
        );
    }
}
