// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Init mode (`pods init`) action dispatcher.

pub mod create;

use std::io::Write;

use crate::core::context::{Context, InitAction, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `init` mode execution to template creation (`create`) or `help`.
///
/// # Workflow
///
/// 1. Log that `init` mode is active when debug logging is enabled.
/// 2. Route [`InitAction`] in enum declaration order (`Create`, `Help`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: InitAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Init mode is used.");
    match action {
        InitAction::Create => {
            create::handle(context, stderr)?;
            Ok(ExecOutcome::Succeeded)
        }
        InitAction::Help => help::handle(Mode::Init, stdout),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::context::{Context, InitAction};
    use crate::io::exec::command::ExecOutcome;
    use super::handle;

    #[test]
    fn handle_routes_init_actions() {
        let mut context = Context::new();
        context.flags.set_simulate(true);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            handle(&context, InitAction::Help, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );
        assert_eq!(
            handle(&context, InitAction::Create, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );
    }
}
