// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Connect mode (`pods connect` / `pods con`) action dispatcher.

pub mod shell;

use std::io::Write;

use crate::core::context::{ConnectAction, Context, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `connect` mode execution to the resolved sub-action (`help` or `shell`).
///
/// # Workflow
///
/// 1. Log that `connect` mode is active when debug logging is enabled.
/// 2. Route [`ConnectAction`] in enum declaration order (`Help`, `Shell`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: ConnectAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Connect mode is used.");
    match action {
        ConnectAction::Help => help::handle(Mode::Connect, stdout),
        ConnectAction::Shell => shell::handle(context, stdout, stderr),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{ConnectAction, Context};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_connect_actions() {
        let (_workspace, config_path) = write_sample_workspace("connect_routes");
        let sample_config = Config::load(&config_path).unwrap();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let help_context = Context::new();
        assert_eq!(
            handle(&help_context, ConnectAction::Help, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );

        let mut shell_context = Context::new();
        shell_context.config = sample_config;
        shell_context.parameters = vec![String::from("recipe/db")];
        assert_eq!(
            handle(
                &shell_context,
                ConnectAction::Shell,
                &mut stdout,
                &mut stderr
            )
            .unwrap(),
            ExecOutcome::Succeeded
        );
    }
}
