// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Image mode (`pods image` / `pods img`) action dispatcher.

pub mod help;
mod preview;
pub mod prune;
pub mod update;

use crate::core::context::{Context, ImageAction};
use crate::core::log;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Dispatches `image` mode execution to the resolved sub-action (`help`, `prune`, or `update`).
///
/// # Workflow
///
/// 1. Log that `image` mode is active when debug logging is enabled.
/// 2. Route [`ImageAction`] in enum declaration order (`Help`, `Prune`, `Update`)
///    to the corresponding action module ([`help::handle`], [`prune::handle`], [`update::handle`]).
///
/// # Errors
///
/// Returns [`PodError`] if the selected action handler fails.
pub fn handle(context: &Context, action: ImageAction) -> Result<ExecOutcome, PodError> {
    log::debug("Image mode is used.");
    match action {
        ImageAction::Help => {
            help::handle(context)?;
            Ok(ExecOutcome::Succeeded)
        }
        ImageAction::Prune => prune::handle(context),
        ImageAction::Update => update::handle(context),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::core::config::{Config, DEFAULT_CONFIG_PATH};
    use crate::core::context::{Context, ImageAction};
    use crate::io::exec::command::ExecOutcome;
    use super::handle;

    #[test]
    fn handle_routes_image_actions() {
        let root_config = Config::load(Path::new(DEFAULT_CONFIG_PATH)).unwrap();

        for action in [ImageAction::Help, ImageAction::Prune, ImageAction::Update] {
            let mut context = Context::new();
            context.config = root_config.clone();
            if action == ImageAction::Update {
                context.parameters = vec![String::from("recipe")];
            }
            assert_eq!(
                handle(&context, action).unwrap(),
                ExecOutcome::Succeeded,
                "expected image::{action} to succeed"
            );
        }
    }
}
