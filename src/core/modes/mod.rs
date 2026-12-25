// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Mode enumeration re-exports and O(1) mode dispatcher.

pub mod command;
pub mod config;
pub mod connect;
pub mod default;
pub(crate) mod help;
pub mod image;
pub mod init;
pub mod logs;
pub mod recipe;
pub(crate) mod targets;
pub(crate) mod update_runner;

use std::io::Write;

use crate::core::context::{Context, ModeAction};
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Dispatches execution to the active mode handler in O(1) time based on `context.action()`,
/// writing standard output and diagnostics to `stdout` and `stderr`.
///
/// # Workflow
///
/// 1. Match `context.action()` directly across all eight [`ModeAction`] variants in enum
///    declaration order.
/// 2. Invoke the selected mode's `handle(context, action, stdout, stderr)` entry point
///    (`command::handle`, `config::handle`, `connect::handle`, `default::handle`,
///    `image::handle`, `init::handle`, `logs::handle`, or `recipe::handle`) with its typed
///    sub-action enum.
///
/// # Errors
///
/// Returns [`PodError`] if the selected mode or action handler fails.
pub fn dispatch_mode<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    match context.action() {
        ModeAction::Command(action) => command::handle(context, action, stdout, stderr),
        ModeAction::Config(action) => config::handle(context, action, stdout, stderr),
        ModeAction::Connect(action) => connect::handle(context, action, stdout, stderr),
        ModeAction::Default(action) => default::handle(context, action, stdout, stderr),
        ModeAction::Image(action) => image::handle(context, action, stdout, stderr),
        ModeAction::Init(action) => init::handle(context, action, stdout, stderr),
        ModeAction::Logs(action) => logs::handle(context, action, stdout, stderr),
        ModeAction::Recipe(action) => recipe::handle(context, action, stdout, stderr),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::cli;
    use crate::core::config::Config;
    use crate::core::context::{
        CommandAction, ConfigAction, ConnectAction, Context, DefaultAction, ImageAction,
        InitAction, LogsAction, ModeAction, RecipeAction,
    };
    use crate::error::{ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::system::test_support::write_sample_workspace;
    use super::dispatch_mode;

    #[test]
    fn dispatch_mode_handles_all_modes_and_actions() {
        let (_workspace, config_path) = write_sample_workspace("dispatch_all");
        let config_flag = format!("--config={}", config_path.display());
        let invocations: &[(&[&str], bool)] = &[
            (&["help"], false),
            (&["version"], false),
            (&["create", "recipe"], true),
            (&["down", "recipe"], true),
            (&["reload", "recipe"], true),
            (&["remove", "recipe"], true),
            (&["restart", "recipe"], true),
            (&["start", "recipe"], true),
            (&["stop", "recipe"], true),
            (&["up", "recipe"], true),
            (&["update", "recipe"], true),
            (&["command", "help"], false),
            (&["command", "list", "recipe"], true),
            (&["command", "exec", "recipe", "migrate"], true),
            (&["cmd", "recipe"], true),
            (&["cmd", "recipe", "1"], true),
            (&["config", "help"], false),
            (&["config", "edit"], true),
            (&["config", "inspect"], true),
            (&["config", "show"], true),
            (&["connect", "help"], false),
            (&["connect", "shell", "recipe/db"], true),
            (&["image", "help"], false),
            (&["image", "prune"], true),
            (&["image", "update", "recipe"], true),
            (&["init", "--simulate"], false),
            (&["init", "help"], false),
            (&["logs", "help"], false),
            (&["logs", "follow", "recipe/db"], true),
            (&["logs", "show", "recipe"], true),
            (&["recipe", "help"], false),
            (&["recipe", "edit", "recipe"], true),
            (&["recipe", "inspect", "recipe"], true),
            (&["recipe", "list"], true),
            (&["recipe", "show", "recipe"], true),
        ];

        for &(arguments, with_config) in invocations {
            let mut context = Context::new();
            let mut full_args: Vec<&str> = Vec::with_capacity(arguments.len() + 1);
            if with_config {
                full_args.push(config_flag.as_str());
            }
            full_args.extend_from_slice(arguments);
            cli::parse_args(&mut context, full_args).unwrap();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            context.load_config_if_required_with(&mut stderr).unwrap();
            assert_eq!(
                dispatch_mode(&context, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected dispatch_mode to succeed for {arguments:?}"
            );
        }

        // Route `status` with an unregistered target to verify dispatch without invoking host podman.
        let mut status_context = Context::new();
        cli::parse_args(
            &mut status_context,
            [config_flag.as_str(), "status", "unregistered_status_target"],
        )
        .unwrap();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        status_context
            .load_config_if_required_with(&mut stderr)
            .unwrap();
        let status_error = dispatch_mode(&status_context, &mut stdout, &mut stderr).unwrap_err();
        assert!(matches!(
            status_error,
            PodError::Config(ref error) if error.kind == ConfigErrorKind::RecipeNotFound
        ));
    }

    #[test]
    fn dispatch_mode_routes_all_typed_mode_actions() {
        let (_workspace, config_path) = write_sample_workspace("dispatch_typed");
        let sample_config = Config::load(&config_path).unwrap();
        let valid_actions = [
            ModeAction::Command(CommandAction::Exec),
            ModeAction::Command(CommandAction::Help),
            ModeAction::Command(CommandAction::List),
            ModeAction::Config(ConfigAction::Edit),
            ModeAction::Config(ConfigAction::Help),
            ModeAction::Config(ConfigAction::Inspect),
            ModeAction::Config(ConfigAction::Show),
            ModeAction::Connect(ConnectAction::Help),
            ModeAction::Connect(ConnectAction::Shell),
            ModeAction::Default(DefaultAction::Create),
            ModeAction::Default(DefaultAction::Down),
            ModeAction::Default(DefaultAction::Help),
            ModeAction::Default(DefaultAction::Reload),
            ModeAction::Default(DefaultAction::Remove),
            ModeAction::Default(DefaultAction::Restart),
            ModeAction::Default(DefaultAction::Start),
            ModeAction::Default(DefaultAction::Status),
            ModeAction::Default(DefaultAction::Stop),
            ModeAction::Default(DefaultAction::Up),
            ModeAction::Default(DefaultAction::Update),
            ModeAction::Default(DefaultAction::Version),
            ModeAction::Image(ImageAction::Help),
            ModeAction::Image(ImageAction::Prune),
            ModeAction::Image(ImageAction::Update),
            ModeAction::Init(InitAction::Create),
            ModeAction::Init(InitAction::Help),
            ModeAction::Logs(LogsAction::Follow),
            ModeAction::Logs(LogsAction::Help),
            ModeAction::Logs(LogsAction::Show),
            ModeAction::Recipe(RecipeAction::Edit),
            ModeAction::Recipe(RecipeAction::Help),
            ModeAction::Recipe(RecipeAction::Inspect),
            ModeAction::Recipe(RecipeAction::List),
            ModeAction::Recipe(RecipeAction::Show),
        ];

        for action in valid_actions {
            let mut context = Context::new();
            context.config = sample_config.clone();
            context.action = action;
            if action == ModeAction::Init(InitAction::Create) {
                context.flags.set_simulate(true);
            }
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            if action == ModeAction::Default(DefaultAction::Status) {
                context.parameters = vec![String::from("unregistered_status_target")];
                let error = dispatch_mode(&context, &mut stdout, &mut stderr).unwrap_err();
                assert!(matches!(
                    error,
                    PodError::Config(ref config_error)
                        if config_error.kind == ConfigErrorKind::RecipeNotFound
                ));
                continue;
            }
            context.parameters = if action == ModeAction::Command(CommandAction::Exec) {
                vec![String::from("recipe"), String::from("migrate")]
            } else if action == ModeAction::Connect(ConnectAction::Shell) {
                vec![String::from("recipe/db")]
            } else {
                vec![String::from("recipe")]
            };
            assert_eq!(
                dispatch_mode(&context, &mut stdout, &mut stderr).unwrap(),
                ExecOutcome::Succeeded,
                "expected dispatch_mode to succeed for {action:?}"
            );
        }
    }
}
