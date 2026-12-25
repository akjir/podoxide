// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Single-pass CLI flag scanner and action-aware flag validator.

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::core::config;
use crate::core::context::{
    DefaultAction, Flags, ImageAction, LogsAction, Mode, ModeAction, RecipeAction,
};
use crate::error::{CliError, CliErrorKind};
use crate::utilities::string;
use super::MAX_CLI_ARGS;

/// Initial capacity pre-allocated for positional CLI arguments.
const INITIAL_POSITIONALS_CAPACITY: usize = 8;

/// Supported standalone boolean CLI flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BoolFlag {
    All,
    Debug,
    Force,
    Full,
    Preview,
    Simulate,
    Timestamps,
}

/// Typed CLI flag classification resolved from a `--<name>` token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CliFlag {
    Bool(BoolFlag),
    Value(ValueFlag),
}

impl CliFlag {
    /// Parses a known `--<name>` CLI flag into its typed [`CliFlag`] variant.
    #[must_use]
    fn parse(flag_name: &str) -> Option<Self> {
        match flag_name {
            "--all" => Some(Self::Bool(BoolFlag::All)),
            "--config" => Some(Self::Value(ValueFlag::Config)),
            "--debug" => Some(Self::Bool(BoolFlag::Debug)),
            "--force" => Some(Self::Bool(BoolFlag::Force)),
            "--full" => Some(Self::Bool(BoolFlag::Full)),
            "--preview" => Some(Self::Bool(BoolFlag::Preview)),
            "--simulate" => Some(Self::Bool(BoolFlag::Simulate)),
            "--since" => Some(Self::Value(ValueFlag::Since)),
            "--tail" => Some(Self::Value(ValueFlag::Tail)),
            "--timestamps" => Some(Self::Bool(BoolFlag::Timestamps)),
            "--until" => Some(Self::Value(ValueFlag::Until)),
            _ => None,
        }
    }
}

/// Supported value-taking CLI flags (`--flag=VALUE` or `--flag VALUE`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ValueFlag {
    Config,
    Since,
    Tail,
    Until,
}

impl ValueFlag {
    /// Returns the canonical `--<name>` flag string.
    #[inline]
    #[must_use]
    const fn as_str(self) -> &'static str {
        match self {
            Self::Config => "--config",
            Self::Since => "--since",
            Self::Tail => "--tail",
            Self::Until => "--until",
        }
    }
}

/// Scans all raw CLI arguments in a single pass, populating `flags` and returning positional arguments.
pub(super) fn scan_raw_arguments<I, T>(
    flags: &mut Flags,
    arguments: I,
) -> Result<Vec<String>, CliError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let mut iterator = arguments.into_iter();
    let mut positionals = Vec::with_capacity(INITIAL_POSITIONALS_CAPACITY.min(MAX_CLI_ARGS));
    let mut argument_count = 0;

    while let Some(raw_argument) = iterator.next() {
        argument_count += 1;
        if argument_count > MAX_CLI_ARGS {
            return Err(CliError::new(CliErrorKind::LimitExceeded));
        }
        process_single_argument(
            raw_argument.into(),
            &mut iterator,
            &mut argument_count,
            flags,
            &mut positionals,
        )?;
    }

    Ok(positionals)
}

/// Verifies that all parsed mode-specific and action-specific flags are permitted for `action` and `parameters`.
pub(super) fn validate_mode_flags(
    flags: &Flags,
    action: ModeAction,
    parameters: &[String],
) -> Result<(), CliError> {
    if flags.all() && !allows_all_flag(action, parameters) {
        return unexpected_flag("--all");
    }
    if flags.config.is_some() && action.mode() == Mode::Init {
        return unexpected_flag("--config");
    }
    if flags.full() && action != ModeAction::Default(DefaultAction::Status) {
        return unexpected_flag("--full");
    }
    if flags.force() && (action != ModeAction::Image(ImageAction::Prune) || flags.preview()) {
        return unexpected_flag("--force");
    }
    if flags.preview() && action != ModeAction::Image(ImageAction::Prune) {
        return unexpected_flag("--preview");
    }
    validate_logs_mode_flags(flags, action)
}

/// Evaluates whether `--all` is permitted for the resolved `action` and `parameters`.
#[must_use]
const fn allows_all_flag(action: ModeAction, parameters: &[String]) -> bool {
    match action {
        ModeAction::Default(DefaultAction::Status) => parameters.is_empty(),
        ModeAction::Image(ImageAction::Prune) | ModeAction::Recipe(RecipeAction::List) => true,
        _ => false,
    }
}

/// Enables the resolved [`BoolFlag`] on `flags`.
fn apply_bool_flag(flags: &mut Flags, flag: BoolFlag) {
    match flag {
        BoolFlag::All => flags.set_all(true),
        BoolFlag::Debug => flags.set_debug(true),
        BoolFlag::Force => flags.set_force(true),
        BoolFlag::Full => flags.set_full(true),
        BoolFlag::Preview => flags.set_preview(true),
        BoolFlag::Simulate => flags.set_simulate(true),
        BoolFlag::Timestamps => flags.set_timestamps(true),
    }
}

/// Validates and stores `raw_value` for `flag` into `flags`.
fn apply_value_flag(
    flags: &mut Flags,
    flag: ValueFlag,
    raw_value: Cow<'_, str>,
) -> Result<(), CliError> {
    let flag_name = flag.as_str();
    if string::is_empty_value_literal(&raw_value) {
        return Err(CliError::with_argument(
            CliErrorKind::EmptyFlagValue,
            flag_name,
        ));
    }
    match flag {
        ValueFlag::Config => flags.config = Some(parse_config_path(raw_value)?),
        ValueFlag::Since => flags.since = Some(parse_log_time_value(flag_name, raw_value)?),
        ValueFlag::Tail => flags.tail = Some(parse_log_tail_value(raw_value)?),
        ValueFlag::Until => flags.until = Some(parse_log_time_value(flag_name, raw_value)?),
    }
    Ok(())
}

/// Consumes and validates the next CLI argument as the value for a space-separated value flag.
fn consume_next_value<I, T>(
    iterator: &mut I,
    argument_count: &mut usize,
    flag_name: &str,
) -> Result<String, CliError>
where
    I: Iterator<Item = T>,
    T: Into<OsString>,
{
    let Some(next_raw) = iterator.next() else {
        return Err(CliError::with_argument(
            CliErrorKind::MissingFlagValue,
            flag_name,
        ));
    };
    *argument_count += 1;
    if *argument_count > MAX_CLI_ARGS {
        return Err(CliError::new(CliErrorKind::LimitExceeded));
    }
    let value = os_string_to_string(next_raw.into())?;
    if value.starts_with('-') {
        return Err(CliError::with_argument(
            CliErrorKind::MissingFlagValue,
            flag_name,
        ));
    }
    Ok(value)
}

/// Converts an owned `OsString` command-line argument to an owned UTF-8 `String` without reallocating.
fn os_string_to_string(argument: OsString) -> Result<String, CliError> {
    argument
        .into_string()
        .map_err(|_| CliError::new(CliErrorKind::InvalidUtf8))
}

/// Validates a `--config` file path argument and converts it to a [`PathBuf`].
fn parse_config_path(raw_value: Cow<'_, str>) -> Result<PathBuf, CliError> {
    if config::extract_config_stem(raw_value.as_ref()).is_none() {
        return Err(CliError::with_argument(
            CliErrorKind::InvalidFlagValue,
            "--config",
        ));
    }
    Ok(PathBuf::from(raw_value.into_owned()))
}

/// Parses a `--flag=value` argument token, rejecting `=value` on boolean flags with consistent flag subjects.
fn parse_equals_flag(flags: &mut Flags, flag_name: &str, raw_value: &str) -> Result<(), CliError> {
    match CliFlag::parse(flag_name) {
        Some(CliFlag::Value(flag)) => apply_value_flag(flags, flag, Cow::Borrowed(raw_value)),
        Some(CliFlag::Bool(_)) => Err(CliError::with_argument(
            CliErrorKind::InvalidFlagValue,
            flag_name,
        )),
        None => Err(CliError::with_argument(
            CliErrorKind::UnknownFlag,
            flag_name,
        )),
    }
}

/// Dispatches a leading-dash flag token to either `--flag=value` or standalone flag parsing.
fn parse_flag_token<I, T>(
    token: &str,
    iterator: &mut I,
    argument_count: &mut usize,
    flags: &mut Flags,
) -> Result<(), CliError>
where
    I: Iterator<Item = T>,
    T: Into<OsString>,
{
    if let Some((flag_name, raw_value)) = token.split_once('=') {
        return parse_equals_flag(flags, flag_name, raw_value);
    }
    parse_global_flag(token, iterator, argument_count, flags)
}

/// Parses a standalone boolean flag or space-separated value flag into `flags`.
fn parse_global_flag<I, T>(
    flag_name: &str,
    iterator: &mut I,
    argument_count: &mut usize,
    flags: &mut Flags,
) -> Result<(), CliError>
where
    I: Iterator<Item = T>,
    T: Into<OsString>,
{
    match CliFlag::parse(flag_name) {
        Some(CliFlag::Bool(flag)) => {
            apply_bool_flag(flags, flag);
            Ok(())
        }
        Some(CliFlag::Value(flag)) => {
            let value = consume_next_value(iterator, argument_count, flag.as_str())?;
            apply_value_flag(flags, flag, Cow::Owned(value))
        }
        None => Err(CliError::with_argument(
            CliErrorKind::UnknownFlag,
            flag_name,
        )),
    }
}

/// Validates a `--tail` flag value, permitting non-negative ASCII integers or `"all"` (case-insensitive).
fn parse_log_tail_value(raw_value: Cow<'_, str>) -> Result<String, CliError> {
    if !string::is_valid_log_tail(raw_value.as_ref()) {
        return Err(CliError::with_argument(
            CliErrorKind::InvalidFlagValue,
            "--tail",
        ));
    }
    Ok(raw_value.into_owned())
}

/// Validates a `--since` or `--until` duration/timestamp value, permitting spaces while rejecting control characters and leading dashes.
fn parse_log_time_value(flag_name: &str, raw_value: Cow<'_, str>) -> Result<String, CliError> {
    if !string::is_valid_log_time(raw_value.as_ref()) {
        return Err(CliError::with_argument(
            CliErrorKind::InvalidFlagValue,
            flag_name,
        ));
    }
    Ok(raw_value.into_owned())
}

/// Decodes a single raw `OsString` argument and routes it as either a flag or a positional argument.
fn process_single_argument<I, T>(
    raw_argument: OsString,
    iterator: &mut I,
    argument_count: &mut usize,
    flags: &mut Flags,
    positionals: &mut Vec<String>,
) -> Result<(), CliError>
where
    I: Iterator<Item = T>,
    T: Into<OsString>,
{
    let token = os_string_to_string(raw_argument)?;
    if token.starts_with('-') {
        return parse_flag_token(&token, iterator, argument_count, flags);
    }
    positionals.push(token);
    Ok(())
}

/// Constructs a [`CliErrorKind::UnexpectedFlag`] error for `flag_name`.
fn unexpected_flag(flag_name: &str) -> Result<(), CliError> {
    Err(CliError::with_argument(
        CliErrorKind::UnexpectedFlag,
        flag_name,
    ))
}

/// Verifies that log-specific flags (`--since`, `--tail`, `--timestamps`, `--until`) are used only with `logs show` or `logs follow`.
fn validate_logs_mode_flags(flags: &Flags, action: ModeAction) -> Result<(), CliError> {
    let allows_logs = matches!(
        action,
        ModeAction::Logs(LogsAction::Follow | LogsAction::Show)
    );
    if flags.since.is_some() && !allows_logs {
        return unexpected_flag("--since");
    }
    if flags.tail.is_some() && !allows_logs {
        return unexpected_flag("--tail");
    }
    if flags.timestamps() && !allows_logs {
        return unexpected_flag("--timestamps");
    }
    if flags.until.is_some() && !allows_logs {
        return unexpected_flag("--until");
    }
    Ok(())
}
