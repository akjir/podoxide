// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Logs mode (`pods logs` / `pods log`) action dispatcher.

mod runner;

use std::io::Write;

use crate::core::context::{Context, LogsAction, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;
use self::runner::LogStreamMode;

/// Dispatches `logs` mode execution to the resolved sub-action (`follow`, `help`, or `show`).
///
/// # Workflow
///
/// 1. Log that `logs` mode is active when debug logging is enabled.
/// 2. Route [`LogsAction`] in enum declaration order (`Follow`, `Help`, `Show`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: LogsAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Logs mode is used.");
    match action {
        LogsAction::Follow => runner::execute_logs(context, LogStreamMode::Follow, stdout, stderr),
        LogsAction::Help => help::handle(Mode::Logs, stdout),
        LogsAction::Show => runner::execute_logs(context, LogStreamMode::Show, stdout, stderr),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{Context, LogsAction};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_logs_actions() {
        let (_workspace, config_path) = write_sample_workspace("logs_routes");
        let sample_config = Config::load(&config_path).unwrap();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let help_context = Context::new();
        assert_eq!(
            handle(&help_context, LogsAction::Help, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );

        for action in [LogsAction::Follow, LogsAction::Show] {
            let mut context = Context::new();
            context.config = sample_config.clone();
            context.parameters = vec![String::from("recipe/db")];
            assert_eq!(
                handle(&context, action, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected logs::{action} to succeed"
            );
        }
    }
}
