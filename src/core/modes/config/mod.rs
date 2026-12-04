// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Config mode (`pods config` / `pods cfg`) action dispatcher.

pub mod edit;
pub mod help;
pub mod inspect;
mod render;
pub mod show;

use crate::core::context::{ConfigAction, Context};
use crate::core::log;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Dispatches `config` mode execution to the resolved sub-action (`edit`, `help`, `inspect`, or `show`).
///
/// # Workflow
///
/// 1. Log that `config` mode is active when debug logging is enabled.
/// 2. Route [`ConfigAction`] in enum declaration order (`Edit`, `Help`, `Inspect`, `Show`)
///    to the corresponding action module ([`edit::handle`], [`help::handle`], [`inspect::handle`], [`show::handle`]).
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle(context: &Context, action: ConfigAction) -> Result<ExecOutcome, PodError> {
    log::debug("Config mode is used.");
    match action {
        ConfigAction::Edit => edit::handle(context),
        ConfigAction::Help => {
            help::handle(context)?;
            Ok(ExecOutcome::Succeeded)
        }
        ConfigAction::Inspect => {
            inspect::handle(context)?;
            Ok(ExecOutcome::Succeeded)
        }
        ConfigAction::Show => {
            show::handle(context)?;
            Ok(ExecOutcome::Succeeded)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::core::config::{Config, DEFAULT_CONFIG_PATH};
    use crate::core::context::{ConfigAction, Context};
    use crate::io::exec::command::ExecOutcome;
    use super::handle;

    #[test]
    fn handle_routes_config_actions() {
        let root_config = Config::load(Path::new(DEFAULT_CONFIG_PATH)).unwrap();

        for action in [
            ConfigAction::Edit,
            ConfigAction::Help,
            ConfigAction::Inspect,
            ConfigAction::Show,
        ] {
            let mut context = Context::new();
            context.config = root_config.clone();
            assert_eq!(
                handle(&context, action).unwrap(),
                ExecOutcome::Succeeded,
                "expected config::{action} to succeed"
            );
        }

        let mut failing_editor = Context::new();
        failing_editor.config = root_config;
        failing_editor.config.editor = String::from("false");
        failing_editor.config.simulate = false;
        assert_eq!(
            handle(&failing_editor, ConfigAction::Edit).unwrap(),
            ExecOutcome::Failed,
            "config edit must propagate non-zero editor exit as ExecOutcome::Failed"
        );
    }
}
