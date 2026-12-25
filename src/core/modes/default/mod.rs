// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Default mode (`pods <action> [targets...]`) action dispatcher.

mod lifecycle;
pub mod status;
pub mod update;
pub mod version;

use std::io::Write;

use crate::core::context::{Context, DefaultAction, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches default mode execution to the resolved lifecycle, status, help, or version action.
///
/// # Workflow
///
/// 1. Log that `default` mode is active when debug logging is enabled.
/// 2. Route [`DefaultAction`] in enum declaration order (`Create`, `Down`, `Help`,
///    `Reload`, `Remove`, `Restart`, `Start`, `Status`, `Stop`, `Up`, `Update`, `Version`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: DefaultAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Default mode is used.");
    match action {
        DefaultAction::Create => lifecycle::create(context, stdout, stderr),
        DefaultAction::Down => lifecycle::down(context, stdout, stderr),
        DefaultAction::Help => help::handle(Mode::Default, stdout),
        DefaultAction::Reload => lifecycle::reload(context, stdout, stderr),
        DefaultAction::Remove => lifecycle::remove(context, stdout, stderr),
        DefaultAction::Restart => lifecycle::restart(context, stdout, stderr),
        DefaultAction::Start => lifecycle::start(context, stdout, stderr),
        DefaultAction::Status => {
            status::handle(context, stdout, stderr)?;
            Ok(ExecOutcome::Succeeded)
        }
        DefaultAction::Stop => lifecycle::stop(context, stdout, stderr),
        DefaultAction::Up => lifecycle::up(context, stdout, stderr),
        DefaultAction::Update => update::handle(context, stdout, stderr),
        DefaultAction::Version => {
            version::handle(stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{Context, DefaultAction};
    use crate::error::{ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_default_actions() {
        let (_workspace, config_path) = write_sample_workspace("default_routes");
        let sample_config = Config::load(&config_path).unwrap();
        let actions = [
            DefaultAction::Create,
            DefaultAction::Down,
            DefaultAction::Help,
            DefaultAction::Reload,
            DefaultAction::Remove,
            DefaultAction::Restart,
            DefaultAction::Start,
            DefaultAction::Status,
            DefaultAction::Stop,
            DefaultAction::Up,
            DefaultAction::Update,
            DefaultAction::Version,
        ];

        for action in actions {
            let mut context = Context::new();
            context.config = sample_config.clone();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            if action == DefaultAction::Status {
                // Unregistered target proves routing into status::handle without invoking host podman.
                context.parameters = vec![String::from("unregistered_status_target")];
                let error = handle(&context, action, &mut stdout, &mut stderr).unwrap_err();
                assert!(
                    matches!(
                        error,
                        PodError::Config(ref config_error)
                            if config_error.kind == ConfigErrorKind::RecipeNotFound
                    ),
                    "expected status::handle RecipeNotFound, got {error:?}"
                );
                continue;
            }
            if action.requires_targets() {
                context.parameters = vec![String::from("recipe")];
            }
            assert_eq!(
                handle(&context, action, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected default::{action} to succeed"
            );
        }
    }
}
