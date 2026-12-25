// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Config mode (`pods config` / `pods cfg`) action dispatcher.

pub mod edit;
pub mod inspect;
mod render;
pub mod show;

use std::io::Write;

use crate::core::context::{ConfigAction, Context, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `config` mode execution to the resolved sub-action (`edit`, `help`, `inspect`, or `show`).
///
/// # Workflow
///
/// 1. Log that `config` mode is active when debug logging is enabled.
/// 2. Route [`ConfigAction`] in enum declaration order (`Edit`, `Help`, `Inspect`, `Show`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: ConfigAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Config mode is used.");
    match action {
        ConfigAction::Edit => edit::handle(context, stdout, stderr),
        ConfigAction::Help => help::handle(Mode::Config, stdout),
        ConfigAction::Inspect => {
            inspect::handle(context, stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
        ConfigAction::Show => {
            show::handle(context, stdout)?;
            Ok(ExecOutcome::Succeeded)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{ConfigAction, Context};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_config_actions() {
        let (_workspace, config_path) = write_sample_workspace("config_routes");
        let sample_config = Config::load(&config_path).unwrap();

        for action in [
            ConfigAction::Edit,
            ConfigAction::Help,
            ConfigAction::Inspect,
            ConfigAction::Show,
        ] {
            let mut context = Context::new();
            context.config = sample_config.clone();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            assert_eq!(
                handle(&context, action, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected config::{action} to succeed"
            );
        }

        let mut failing_editor = Context::new();
        failing_editor.config = sample_config;
        failing_editor.config.editor = String::from("false");
        failing_editor.config.simulate = false;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            handle(
                &failing_editor,
                ConfigAction::Edit,
                &mut stdout,
                &mut stderr
            )
            .unwrap(),
            ExecOutcome::Failed,
            "config edit must propagate non-zero editor exit as ExecOutcome::Failed"
        );
    }
}
