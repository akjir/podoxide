// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Positional CLI argument resolver for modes, sub-actions, and target specifications.

use std::str::FromStr;

use crate::core::context::{
    CommandAction, ConfigAction, ConnectAction, DefaultAction, ImageAction, InitAction, LogsAction,
    Mode, ModeAction, RecipeAction,
};
use crate::error::{CliError, CliErrorKind};
use crate::utilities::string;

/// Parses implicit `pods command <recipe> [<command|index>]` arguments into `list` or `exec`.
#[cfg(test)]
pub(super) fn parse_command_implicit(
    positionals: Vec<String>,
) -> Result<(ModeAction, Vec<String>), CliError> {
    parse_command_implicit_at(positionals, 0)
}

/// Resolves the [`ModeAction`] and remaining target parameters from `positionals`.
pub(super) fn parse_mode(positionals: Vec<String>) -> Result<(ModeAction, Vec<String>), CliError> {
    let Some(first) = positionals.first() else {
        return Ok((ModeAction::Default(DefaultAction::Help), Vec::new()));
    };
    if let Ok(mode) = Mode::from_str(first) {
        return parse_mode_action_at(mode, positionals, 1);
    }
    parse_default_positionals(positionals, 0)
}

/// Routes positional arguments to the mode-specific action parser for `mode`.
#[cfg(test)]
pub(super) fn parse_mode_action(
    mode: Mode,
    positionals: Vec<String>,
) -> Result<(ModeAction, Vec<String>), CliError> {
    parse_mode_action_at(mode, positionals, 0)
}

/// Removes the first `consumed` prefix elements from `positionals` in a single drain pass.
fn drop_prefix(mut positionals: Vec<String>, consumed: usize) -> Vec<String> {
    if consumed > 0 {
        positionals.drain(..consumed);
    }
    positionals
}

/// Verifies that `positionals` contains at most `max_count` arguments.
fn ensure_no_extra_arguments(positionals: &[String], max_count: usize) -> Result<(), CliError> {
    if let Some(extra) = positionals.get(max_count) {
        return Err(CliError::with_argument(
            CliErrorKind::TooManyArguments,
            extra,
        ));
    }
    Ok(())
}

/// Parses positional arguments for `pods command exec <recipe> <command|index>` starting at `offset`.
fn parse_command_exec(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    ensure_no_extra_arguments(arguments, 3)?;
    let Some(recipe) = arguments.get(1) else {
        return Err(CliError::new(CliErrorKind::MissingTarget));
    };
    validate_recipe_only_target(recipe)?;
    let Some(command_name) = arguments.get(2) else {
        return Err(CliError::new(CliErrorKind::MissingTarget));
    };
    validate_recipe_only_target(command_name)?;
    Ok((
        ModeAction::Command(CommandAction::Exec),
        drop_prefix(positionals, offset + 1),
    ))
}

/// Parses implicit `pods command <recipe> [<command|index>]` arguments starting at `offset`.
fn parse_command_implicit_at(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(recipe) = arguments.first() else {
        return Err(CliError::new(CliErrorKind::MissingTarget));
    };
    validate_recipe_only_target(recipe)?;
    let Some(command_name) = arguments.get(1) else {
        return Ok((
            ModeAction::Command(CommandAction::List),
            drop_prefix(positionals, offset),
        ));
    };
    ensure_no_extra_arguments(arguments, 2)?;
    validate_recipe_only_target(command_name)?;
    Ok((
        ModeAction::Command(CommandAction::Exec),
        drop_prefix(positionals, offset),
    ))
}

/// Parses positional arguments for `command` (`cmd`) mode starting at `offset`.
fn parse_command_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Command(CommandAction::Help), Vec::new()));
    };
    match first.as_str() {
        "exec" => parse_command_exec(positionals, offset),
        "help" => {
            ensure_no_extra_arguments(arguments, 1)?;
            Ok((ModeAction::Command(CommandAction::Help), Vec::new()))
        }
        "list" => parse_single_target(
            ModeAction::Command(CommandAction::List),
            positionals,
            offset,
            1,
            validate_recipe_only_target,
        ),
        _ => parse_command_implicit_at(positionals, offset),
    }
}

/// Parses positional arguments for `config` (`cfg`) mode starting at `offset`.
fn parse_config_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Config(ConfigAction::Inspect), Vec::new()));
    };
    let action = ConfigAction::from_str(first)?;
    ensure_no_extra_arguments(arguments, 1)?;
    Ok((ModeAction::Config(action), Vec::new()))
}

/// Parses positional arguments for `connect` (`con`) mode starting at `offset`.
fn parse_connect_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Connect(ConnectAction::Help), Vec::new()));
    };
    match first.as_str() {
        "help" => {
            ensure_no_extra_arguments(arguments, 1)?;
            Ok((ModeAction::Connect(ConnectAction::Help), Vec::new()))
        }
        "shell" => parse_single_target(
            ModeAction::Connect(ConnectAction::Shell),
            positionals,
            offset,
            1,
            validate_container_target,
        ),
        _ => parse_single_target(
            ModeAction::Connect(ConnectAction::Shell),
            positionals,
            offset,
            0,
            validate_container_target,
        ),
    }
}

/// Parses positional arguments for `default` mode lifecycle, status, help, and version actions starting at `offset`.
fn parse_default_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Default(DefaultAction::Help), Vec::new()));
    };
    let action = DefaultAction::from_str(first)?;
    let targets = arguments.get(1..).unwrap_or(&[]);

    if matches!(action, DefaultAction::Help | DefaultAction::Version) {
        ensure_no_extra_arguments(targets, 0)?;
    }
    if action.requires_targets() && targets.is_empty() {
        return Err(CliError::new(CliErrorKind::MissingTarget));
    }
    validate_lifecycle_targets(targets)?;
    Ok((
        ModeAction::Default(action),
        drop_prefix(positionals, offset + 1),
    ))
}

/// Parses positional arguments for `image` (`img`) mode starting at `offset`.
fn parse_image_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Image(ImageAction::Help), Vec::new()));
    };
    let action = ImageAction::from_str(first)?;
    let targets = arguments.get(1..).unwrap_or(&[]);

    match action {
        ImageAction::Help | ImageAction::Prune => {
            ensure_no_extra_arguments(targets, 0)?;
            Ok((ModeAction::Image(action), Vec::new()))
        }
        ImageAction::Update => {
            if targets.is_empty() {
                return Err(CliError::new(CliErrorKind::MissingTarget));
            }
            validate_lifecycle_targets(targets)?;
            Ok((
                ModeAction::Image(ImageAction::Update),
                drop_prefix(positionals, offset + 1),
            ))
        }
    }
}

/// Parses positional arguments for `init` mode starting at `offset`.
fn parse_init_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Init(InitAction::Create), Vec::new()));
    };
    let action = InitAction::from_str(first)?;
    ensure_no_extra_arguments(arguments, 1)?;
    Ok((ModeAction::Init(action), Vec::new()))
}

/// Parses positional arguments for `logs` (`log`) mode starting at `offset`.
fn parse_logs_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Logs(LogsAction::Help), Vec::new()));
    };
    match first.as_str() {
        "follow" => parse_single_target(
            ModeAction::Logs(LogsAction::Follow),
            positionals,
            offset,
            1,
            validate_container_target,
        ),
        "help" => {
            ensure_no_extra_arguments(arguments, 1)?;
            Ok((ModeAction::Logs(LogsAction::Help), Vec::new()))
        }
        "show" => parse_single_target(
            ModeAction::Logs(LogsAction::Show),
            positionals,
            offset,
            1,
            validate_container_target,
        ),
        _ => parse_single_target(
            ModeAction::Logs(LogsAction::Show),
            positionals,
            offset,
            0,
            validate_container_target,
        ),
    }
}

/// Routes positional arguments starting at `offset` to the mode-specific action parser for `mode`.
fn parse_mode_action_at(
    mode: Mode,
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    match mode {
        Mode::Command => parse_command_positionals(positionals, offset),
        Mode::Config => parse_config_positionals(positionals, offset),
        Mode::Connect => parse_connect_positionals(positionals, offset),
        Mode::Default => parse_default_positionals(positionals, offset),
        Mode::Image => parse_image_positionals(positionals, offset),
        Mode::Init => parse_init_positionals(positionals, offset),
        Mode::Logs => parse_logs_positionals(positionals, offset),
        Mode::Recipe => parse_recipe_positionals(positionals, offset),
    }
}

/// Parses positional arguments for `recipe` (`rec`) mode starting at `offset`.
fn parse_recipe_positionals(
    positionals: Vec<String>,
    offset: usize,
) -> Result<(ModeAction, Vec<String>), CliError> {
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    let Some(first) = arguments.first() else {
        return Ok((ModeAction::Recipe(RecipeAction::List), Vec::new()));
    };
    let (action, target_index) = match first.as_str() {
        "edit" => (RecipeAction::Edit, 1),
        "help" => {
            ensure_no_extra_arguments(arguments, 1)?;
            return Ok((ModeAction::Recipe(RecipeAction::Help), Vec::new()));
        }
        "inspect" => (RecipeAction::Inspect, 1),
        "list" => {
            ensure_no_extra_arguments(arguments, 1)?;
            return Ok((ModeAction::Recipe(RecipeAction::List), Vec::new()));
        }
        "show" => (RecipeAction::Show, 1),
        _ => (RecipeAction::Show, 0),
    };
    parse_single_target(
        ModeAction::Recipe(action),
        positionals,
        offset,
        target_index,
        validate_recipe_only_target,
    )
}

/// Extracts and validates a single positional target at `offset + target_index` for `action`.
fn parse_single_target<F>(
    action: ModeAction,
    positionals: Vec<String>,
    offset: usize,
    target_index: usize,
    validate: F,
) -> Result<(ModeAction, Vec<String>), CliError>
where
    F: FnOnce(&str) -> Result<(), CliError>,
{
    let arguments = positionals.get(offset..).unwrap_or(&[]);
    ensure_no_extra_arguments(arguments, target_index + 1)?;
    let Some(target) = arguments.get(target_index) else {
        return Err(CliError::new(CliErrorKind::MissingTarget));
    };
    validate(target)?;
    Ok((action, drop_prefix(positionals, offset + target_index)))
}

/// Validates a container target (`<target>` or `<recipe>/<container>`) for `connect` and `logs` modes.
fn validate_container_target(target: &str) -> Result<(), CliError> {
    if let Some((recipe, container)) = target.split_once('/') {
        if !string::is_valid_target_segment(recipe) || !string::is_valid_target_segment(container) {
            return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
        }
        return Ok(());
    }
    if !string::is_valid_target_segment(target) {
        return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
    }
    Ok(())
}

/// Validates a `<recipe>/<container>` target argument requiring an explicit `'/'` separator.
fn validate_explicit_container_target(target: &str) -> Result<(), CliError> {
    let Some((recipe, container)) = target.split_once('/') else {
        return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
    };
    if !string::is_valid_target_segment(recipe) || !string::is_valid_target_segment(container) {
        return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
    }
    Ok(())
}

/// Validates a single `<recipe>` or `@<group>` target argument.
fn validate_group_or_recipe_target(target: &str) -> Result<(), CliError> {
    let segment = target.strip_prefix('@').unwrap_or(target);
    if !string::is_valid_target_segment(segment) {
        return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
    }
    Ok(())
}

/// Validates a single lifecycle target as `<recipe>/<container>` (when containing `'/'`) or `<recipe>`/`@<group>`.
fn validate_lifecycle_target(target: &str) -> Result<(), CliError> {
    if target.contains('/') {
        return validate_explicit_container_target(target);
    }
    validate_group_or_recipe_target(target)
}

/// Validates a slice of lifecycle targets, checking syntax on every target before enforcing uniform `<recipe>`/`@<group>` or `<recipe>/<container>` targeting.
fn validate_lifecycle_targets(parameters: &[String]) -> Result<(), CliError> {
    for parameter in parameters {
        validate_lifecycle_target(parameter)?;
    }
    validate_mixed_targets(parameters)
}

/// Rejects mixing `<recipe>`/`@<group>` targets with `<recipe>/<container>` targets.
fn validate_mixed_targets(parameters: &[String]) -> Result<(), CliError> {
    let Some((first, rest)) = parameters.split_first() else {
        return Ok(());
    };
    let expect_container = first.contains('/');
    for parameter in rest {
        if parameter.contains('/') != expect_container {
            return Err(CliError::with_argument(
                CliErrorKind::MixedTargets,
                parameter,
            ));
        }
    }
    Ok(())
}

/// Validates a single `<recipe>` or `<command|index>` target that does not allow `@group` or `/` syntax.
fn validate_recipe_only_target(target: &str) -> Result<(), CliError> {
    if !string::is_valid_target_segment(target) {
        return Err(CliError::with_argument(CliErrorKind::InvalidTarget, target));
    }
    Ok(())
}
