// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Command mode (`pods command` / `pods cmd`) action dispatcher.

pub mod exec;
pub mod list;

use std::io::Write;

use crate::core::context::{CommandAction, Context, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `command` mode execution to the resolved sub-action (`exec`, `help`, or `list`).
///
/// # Workflow
///
/// 1. Log that `command` mode is active when debug logging is enabled.
/// 2. Route [`CommandAction`] in enum declaration order (`Exec`, `Help`, `List`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: CommandAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Command mode is used.");
    match action {
        CommandAction::Exec => exec::handle(context, stdout, stderr),
        CommandAction::Help => help::handle(Mode::Command, stdout),
        CommandAction::List => {
            list::handle(context, stdout, stderr)?;
            Ok(ExecOutcome::Succeeded)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{CommandAction, Context};
    use crate::core::modes::targets;
    use crate::error::{ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_command_actions() {
        let (_workspace, config_path) = write_sample_workspace("cmd_routes");
        let sample_config = Config::load(&config_path).unwrap();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let help_context = Context::new();
        assert_eq!(
            handle(&help_context, CommandAction::Help, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );

        let mut list_context = Context::new();
        list_context.config = sample_config.clone();
        list_context.parameters = vec![String::from("recipe")];
        assert_eq!(
            handle(&list_context, CommandAction::List, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );

        let mut exec_context = Context::new();
        exec_context.config = sample_config;
        exec_context.parameters = vec![String::from("recipe"), String::from("migrate")];
        assert_eq!(
            handle(&exec_context, CommandAction::Exec, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );
    }

    #[test]
    fn load_target_recipe_rejects_unregistered_recipe() {
        let (_workspace, config_path) = write_sample_workspace("cmd_unregistered");
        let mut context = Context::new();
        context.config = Config::load(&config_path).unwrap();

        let error = targets::load_registered_recipe(&context, "unknown_recipe").unwrap_err();
        match error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::RecipeNotFound);
            }
            other => panic!("expected PodError::Config(RecipeNotFound), got {other:?}"),
        }
    }
}
