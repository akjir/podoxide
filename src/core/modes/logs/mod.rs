// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Logs mode (`pods logs` / `pods log`) action dispatcher.

pub mod follow;
pub mod help;
mod runner;
pub mod show;

use crate::core::context::{Context, LogsAction};
use crate::core::log;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Dispatches `logs` mode execution to the resolved sub-action (`follow`, `help`, or `show`).
///
/// # Workflow
///
/// 1. Log that `logs` mode is active when debug logging is enabled.
/// 2. Route [`LogsAction`] in enum declaration order (`Follow`, `Help`, `Show`)
///    to the corresponding action module ([`follow::handle`], [`help::handle`], [`show::handle`]).
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle(context: &Context, action: LogsAction) -> Result<ExecOutcome, PodError> {
    log::debug("Logs mode is used.");
    match action {
        LogsAction::Follow => follow::handle(context),
        LogsAction::Help => {
            help::handle(context)?;
            Ok(ExecOutcome::Succeeded)
        }
        LogsAction::Show => show::handle(context),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::core::config::{Config, DEFAULT_CONFIG_PATH};
    use crate::core::context::{Context, LogsAction};
    use crate::io::exec::command::ExecOutcome;
    use super::handle;

    #[test]
    fn handle_routes_logs_actions() {
        let root_config = Config::load(Path::new(DEFAULT_CONFIG_PATH)).unwrap();

        let help_context = Context::new();
        assert_eq!(
            handle(&help_context, LogsAction::Help).unwrap(),
            ExecOutcome::Succeeded
        );

        for action in [LogsAction::Follow, LogsAction::Show] {
            let mut context = Context::new();
            context.config = root_config.clone();
            context.parameters = vec![String::from("recipe/db")];
            assert_eq!(
                handle(&context, action).unwrap(),
                ExecOutcome::Succeeded,
                "expected logs::{action} to succeed"
            );
        }
    }
}
