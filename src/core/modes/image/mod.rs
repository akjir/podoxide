// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Image mode (`pods image` / `pods img`) action dispatcher.

mod preview;
pub mod prune;
pub mod update;

use std::io::Write;

use crate::core::context::{Context, ImageAction, Mode};
use crate::core::modes::help;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;

/// Dispatches `image` mode execution to the resolved sub-action (`help`, `prune`, or `update`).
///
/// # Workflow
///
/// 1. Log that `image` mode is active when debug logging is enabled.
/// 2. Route [`ImageAction`] in enum declaration order (`Help`, `Prune`, `Update`)
///    to the corresponding action handler.
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    action: ImageAction,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    log::write_debug(stderr, "Image mode is used.");
    match action {
        ImageAction::Help => help::handle(Mode::Image, stdout),
        ImageAction::Prune => prune::handle(context, stdout, stderr),
        ImageAction::Update => update::handle(context, stdout, stderr),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{Context, ImageAction};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_routes_image_actions() {
        let (_workspace, config_path) = write_sample_workspace("image_routes");
        let sample_config = Config::load(&config_path).unwrap();

        for action in [ImageAction::Help, ImageAction::Prune, ImageAction::Update] {
            let mut context = Context::new();
            context.config = sample_config.clone();
            if action == ImageAction::Update {
                context.parameters = vec![String::from("recipe")];
            }
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            assert_eq!(
                handle(&context, action, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected image::{action} to succeed"
            );
        }
    }
}
