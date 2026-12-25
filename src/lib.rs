// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Internal library backing the Podoxide CLI tool (`pods`).
//!
//! Podoxide is distributed as the `pods` command-line binary and exposes only [`execute`] as its
//! crate entry point.

#![forbid(unsafe_code)]

mod core;
mod error;
mod io;
mod utilities;

use std::ffi::OsString;
use std::io::{self as std_io, Write};
use std::iter;
use std::path::Path;
use std::process::ExitCode;

use crate::core::cli;
use crate::core::completion;
use crate::core::config::DEFAULT_CONFIG_PATH;
use crate::core::context::Context;
use crate::core::modes;
use crate::error::{PodError, SystemError};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman;
use crate::io::log;
use crate::io::system::env::{self as system_env, ConfirmationInput};

/// Hidden first argument activating the offline read-only shell completion engine.
const COMPLETE_SUBCOMMAND: &str = "__complete";

/// Runs the CLI pipeline for `arguments`, logs any error to standard error, and returns the process exit code.
pub fn execute<I, T>(arguments: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let mut stdout = std_io::stdout().lock();
    let mut stderr = std_io::stderr().lock();
    execute_with(arguments, &mut stdout, &mut stderr)
}

/// Executes the CLI pipeline or offline completion engine against explicit `stdout` and `stderr` streams.
fn execute_with<I, T, W, E>(arguments: I, stdout: &mut W, stderr: &mut E) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
    W: Write,
    E: Write,
{
    let mut iterator = arguments.into_iter().map(Into::into);
    let Some(first) = iterator.next() else {
        return finish_execution(run_with(iter::empty::<OsString>(), stdout, stderr), stderr);
    };
    if first == COMPLETE_SUBCOMMAND {
        let rest: Vec<OsString> = iterator.take(cli::MAX_CLI_ARGS + 3).collect();
        completion::run_complete(&rest, stdout);
        let _ = stdout.flush();
        return ExitCode::SUCCESS;
    }
    finish_execution(
        run_with(iter::once(first).chain(iterator), stdout, stderr),
        stderr,
    )
}

/// Maps a CLI run result to an [`ExitCode`], logging structured errors to `stderr` without duplicating output for [`ExecOutcome::Failed`].
fn finish_execution<E: Write>(result: Result<ExecOutcome, PodError>, stderr: &mut E) -> ExitCode {
    match result {
        Ok(ExecOutcome::Failed) => ExitCode::FAILURE,
        Ok(ExecOutcome::Succeeded) => ExitCode::SUCCESS,
        Err(error) => {
            log::write_pod_error(stderr, &error);
            ExitCode::FAILURE
        }
    }
}

/// Parses CLI arguments, verifies host environment prerequisites for the selected action, loads `pods.conf` when required, and dispatches the selected mode.
fn run_with<I, T, W, E>(
    arguments: I,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
    W: Write,
    E: Write,
{
    let mut context = Context::new();
    cli::parse_args(&mut context, arguments)?;
    log::set_debug_enabled(context.flags.debug());
    log::write_debug(stderr, "Debug mode is enabled.");
    if log::is_debug_enabled()
        && context.uses_config_file()
        && context.config.path != Path::new(DEFAULT_CONFIG_PATH)
    {
        log::write_debug(
            stderr,
            &format!("Config '{}' is used.", context.config.path.display()),
        );
    }

    verify_environment_for(&context, stderr)?;

    // Load pods.conf only when required by the selected mode and action.
    // Bypassed for help actions, version, init, and config show.
    context.load_config_if_required_with(stderr)?;
    modes::dispatch_mode(&context, stdout, stderr)
}

/// Verifies host OS, Podman `5.8.0+`, and elevated execution confirmation lazily in strict precedence order.
fn verify_environment_for<E: Write>(context: &Context, stderr: &mut E) -> Result<(), PodError> {
    verify_environment_with(
        context,
        system_env::check_os,
        podman::check_version,
        system_env::runs_elevated,
        || {
            let mut stdin = std_io::stdin().lock();
            system_env::confirm_elevated_execution(
                &mut stdin,
                stderr,
                ConfirmationInput::from_stdin(),
            )
        },
    )
}

/// Evaluates OS, Podman version, and elevated-execution checks lazily in strict precedence order.
fn verify_environment_with<O, P, U, C>(
    context: &Context,
    check_os: O,
    check_podman: P,
    check_elevated: U,
    confirm_elevated: C,
) -> Result<(), PodError>
where
    O: FnOnce() -> bool,
    P: FnOnce() -> bool,
    U: FnOnce() -> bool,
    C: FnOnce() -> Result<(), PodError>,
{
    if !check_os() {
        return Err(PodError::from(SystemError::UnsupportedOs));
    }
    if context.requires_podman() && !check_podman() {
        return Err(PodError::from(SystemError::UnsupportedPodmanVersion));
    }
    if context.requires_elevation_confirmation() && check_elevated() {
        confirm_elevated()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::process::ExitCode;

    use crate::core::context::{
        CommandAction, ConfigAction, ConnectAction, Context, DefaultAction, ImageAction,
        InitAction, LogsAction, ModeAction, RecipeAction,
    };
    use crate::error::{CliErrorKind, PodError, SystemError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::log::{self, DebugGuard};
    use crate::io::system::env::{self as system_env, ConfirmationInput};
    use super::{execute_with, finish_execution, run_with, verify_environment_with};

    fn assert_env(
        action: ModeAction,
        os_supported: bool,
        podman_supported: bool,
        elevated: bool,
        input: &[u8],
        expected_err: Option<&str>,
    ) {
        let (result, _) = check_env(action, os_supported, podman_supported, elevated, input);
        match expected_err {
            None => assert!(result.is_ok(), "expected Ok for {action:?}"),
            Some(message) => assert_eq!(result.unwrap_err().to_string(), message),
        }
    }

    fn check_env(
        action: ModeAction,
        os_supported: bool,
        podman_supported: bool,
        elevated: bool,
        input: &[u8],
    ) -> (Result<(), PodError>, Vec<u8>) {
        let mut context = Context::new();
        context.action = action;
        let mut reader = Cursor::new(input);
        let mut stderr = Vec::new();
        let result = verify_environment_with(
            &context,
            || os_supported,
            || podman_supported,
            || elevated,
            || {
                system_env::confirm_elevated_execution(
                    &mut reader,
                    &mut stderr,
                    ConfirmationInput::NonTty,
                )
            },
        );
        (result, stderr)
    }

    #[test]
    fn execute_and_run_handle_offline_actions_and_cli_errors() {
        let _guard = DebugGuard::new(false);
        let run_captured = |arguments: &[&str]| -> (ExitCode, String, String) {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = execute_with(arguments.iter().copied(), &mut stdout, &mut stderr);
            (
                code,
                String::from_utf8(stdout).unwrap(),
                String::from_utf8(stderr).unwrap(),
            )
        };

        let (empty_code, empty_out, empty_err) = run_captured(&[]);
        assert_eq!(empty_code, ExitCode::SUCCESS);
        assert!(empty_out.contains("Usage: pods"));
        assert!(empty_err.is_empty());

        let (help_code, help_out, _) = run_captured(&["help"]);
        assert_eq!(help_code, ExitCode::SUCCESS);
        assert!(help_out.contains("Usage: pods"));

        let (version_code, version_out, _) = run_captured(&["version"]);
        assert_eq!(version_code, ExitCode::SUCCESS);
        assert!(version_out.starts_with("Podoxide "));

        let (debug_code, _, debug_err) = run_captured(&["--debug", "version"]);
        assert_eq!(debug_code, ExitCode::SUCCESS);
        assert!(debug_err.contains("DEBUG: Debug mode is enabled.\n"));
        assert!(log::is_debug_enabled());

        let (cmd_help_code, cmd_help_out, _) = run_captured(&["cmd", "help"]);
        assert_eq!(cmd_help_code, ExitCode::SUCCESS);
        assert!(cmd_help_out.contains("Command Mode"));
        assert!(!log::is_debug_enabled());

        let (init_help_code, init_help_out, _) = run_captured(&["init", "help"]);
        assert_eq!(init_help_code, ExitCode::SUCCESS);
        assert!(init_help_out.contains("Init Mode"));

        let (complete_code, complete_out, complete_err) =
            run_captured(&["__complete", "1", "--", "pods", "he"]);
        assert_eq!(complete_code, ExitCode::SUCCESS);
        assert!(complete_out.contains("help\0"));
        assert!(complete_err.is_empty());

        let (unknown_code, _, unknown_err) = run_captured(&["--unknown-flag"]);
        assert_eq!(unknown_code, ExitCode::FAILURE);
        assert!(unknown_err.contains("ERROR: CLI error:"));

        let (typo_code, _, typo_err) = run_captured(&["ini"]);
        assert_eq!(typo_code, ExitCode::FAILURE);
        assert!(typo_err.contains("ERROR: CLI error:"));

        let missing_target = run_with(["up"], &mut Vec::new(), &mut Vec::new()).unwrap_err();
        assert!(matches!(
            missing_target,
            PodError::Cli(ref error) if error.kind == CliErrorKind::MissingTarget
        ));

        let mut version_stdout = Vec::new();
        let mut version_stderr = Vec::new();
        assert_eq!(
            run_with(
                ["--debug", "--config=staging", "version"],
                &mut version_stdout,
                &mut version_stderr
            )
            .unwrap(),
            ExecOutcome::Succeeded
        );
        let version_debug = String::from_utf8(version_stderr).unwrap();
        assert!(version_debug.contains("DEBUG: Debug mode is enabled.\n"));
        assert!(
            !version_debug.contains("DEBUG: Config './staging.conf' is used."),
            "version must not log unused config path: {version_debug:?}"
        );

        let mut show_stdout = Vec::new();
        let mut show_stderr = Vec::new();
        let _ = run_with(
            ["--debug", "--config=staging", "cfg", "show"],
            &mut show_stdout,
            &mut show_stderr,
        );
        let show_debug = String::from_utf8(show_stderr).unwrap();
        assert!(
            show_debug.contains("DEBUG: Config './staging.conf' is used.\n"),
            "config show must log custom config path: {show_debug:?}"
        );
    }

    #[test]
    fn finish_execution_maps_outcomes_and_avoids_duplicate_error_on_failed_outcome() {
        let mut ok_stderr = Vec::new();
        assert_eq!(
            finish_execution(Ok(ExecOutcome::Succeeded), &mut ok_stderr),
            ExitCode::SUCCESS
        );
        assert!(ok_stderr.is_empty());

        let mut failed_stderr = Vec::new();
        assert_eq!(
            finish_execution(Ok(ExecOutcome::Failed), &mut failed_stderr),
            ExitCode::FAILURE
        );
        assert!(
            failed_stderr.is_empty(),
            "expected no duplicate ERROR line on ExecOutcome::Failed, got {failed_stderr:?}"
        );

        let mut err_stderr = Vec::new();
        assert_eq!(
            finish_execution(
                Err(PodError::from(SystemError::UnsupportedOs)),
                &mut err_stderr
            ),
            ExitCode::FAILURE
        );
        assert_eq!(
            String::from_utf8(err_stderr).unwrap(),
            "ERROR: Only Linux is supported.\n"
        );
    }

    #[test]
    fn verify_environment_enforces_os_podman_and_elevation_checks() {
        // Read-only offline actions bypass both Podman version and elevated-execution checks.
        let bypass_actions = [
            ModeAction::Command(CommandAction::Help),
            ModeAction::Command(CommandAction::List),
            ModeAction::Config(ConfigAction::Help),
            ModeAction::Config(ConfigAction::Inspect),
            ModeAction::Config(ConfigAction::Show),
            ModeAction::Connect(ConnectAction::Help),
            ModeAction::Default(DefaultAction::Help),
            ModeAction::Default(DefaultAction::Version),
            ModeAction::Image(ImageAction::Help),
            ModeAction::Init(InitAction::Help),
            ModeAction::Logs(LogsAction::Help),
            ModeAction::Recipe(RecipeAction::Help),
            ModeAction::Recipe(RecipeAction::Inspect),
            ModeAction::Recipe(RecipeAction::List),
            ModeAction::Recipe(RecipeAction::Show),
        ];
        for action in bypass_actions {
            let (ok_res, prompt_err) = check_env(action, true, false, true, b"");
            assert!(ok_res.is_ok(), "expected {action:?} to bypass host checks");
            assert!(prompt_err.is_empty(), "expected no prompt for {action:?}");
            let (os_err, _) = check_env(action, false, false, false, b"");
            assert_eq!(os_err.unwrap_err().to_string(), "Only Linux is supported.");
        }

        // Write/editor offline actions bypass Podman version check while still checking OS and elevation.
        let os_err = Some("Only Linux is supported.");
        let podman_err = Some("Podman 5.8.0 or higher is required.");
        let abort_err = Some("Aborting execution.");

        for offline_write in [
            ModeAction::Config(ConfigAction::Edit),
            ModeAction::Init(InitAction::Create),
            ModeAction::Recipe(RecipeAction::Edit),
        ] {
            assert_env(offline_write, true, false, false, b"", None);
            assert_env(offline_write, false, false, false, b"", os_err);
            assert_env(offline_write, true, false, true, b"yes\n", None);
            assert_env(offline_write, true, false, true, b"no\n", abort_err);
        }

        let up = ModeAction::Default(DefaultAction::Up);

        assert_env(up, false, true, false, b"", os_err);
        assert_env(up, true, false, false, b"", podman_err);
        assert_env(up, true, true, false, b"", None);
        assert_env(up, true, true, true, b"yes\n", None);
        assert_env(up, true, true, true, b"no\n", abort_err);

        // Short-circuit precedence: failed OS check must never evaluate Podman or elevation checks.
        let mut up_context = Context::new();
        up_context.action = up;
        let short_circuit_os = verify_environment_with(
            &up_context,
            || false,
            || panic!("podman check must not run after OS check fails"),
            || panic!("elevation check must not run after OS check fails"),
            || panic!("confirmation must not run after OS check fails"),
        )
        .unwrap_err();
        assert_eq!(short_circuit_os.to_string(), "Only Linux is supported.");

        // Short-circuit precedence: failed Podman check must never evaluate elevation check.
        let short_circuit_podman = verify_environment_with(
            &up_context,
            || true,
            || false,
            || panic!("elevation check must not run after Podman check fails"),
            || panic!("confirmation must not run after Podman check fails"),
        )
        .unwrap_err();
        assert_eq!(
            short_circuit_podman.to_string(),
            "Podman 5.8.0 or higher is required."
        );
    }
}
