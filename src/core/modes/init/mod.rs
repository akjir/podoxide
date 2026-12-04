// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Init mode (`pods init`) action dispatcher.

pub mod create;
pub mod help;

use crate::core::context::{Context, InitAction};
use crate::core::log;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Dispatches `init` mode execution to template creation (`create`) or `help`.
///
/// # Workflow
///
/// 1. Log that `init` mode is active when debug logging is enabled.
/// 2. Route [`InitAction`] in enum declaration order (`Create`, `Help`)
///    to the corresponding action module ([`create::handle`], [`help::handle`]).
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle(context: &Context, action: InitAction) -> Result<ExecOutcome, PodError> {
    log::debug("Init mode is used.");
    match action {
        InitAction::Create => create::handle(context)?,
        InitAction::Help => help::handle(context)?,
    }
    Ok(ExecOutcome::Succeeded)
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
        assert_eq!(
            handle(&context, InitAction::Help).unwrap(),
            ExecOutcome::Succeeded
        );
        assert_eq!(
            handle(&context, InitAction::Create).unwrap(),
            ExecOutcome::Succeeded
        );
    }
}
