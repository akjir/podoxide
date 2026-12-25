// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Podman CLI runtime operations for container execution, pod logs, and image pulling.

use std::borrow::Cow;
use std::env;
use std::ffi::OsStr;
use std::io::{self, IsTerminal, Write};

use crate::error::PodError;
use crate::io::exec::command::{self, ExecMode, ExecOptions, ExecOutcome, InterruptPolicy};
use crate::io::exec::spinner::{self, SpinnerOptions};
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::string;
use super::query;

/// Command-line arguments executed inside a container to launch an interactive `bash` or `sh` shell.
pub const SHELL_FALLBACK_COMMAND: [&str; 3] = [
    "sh",
    "-c",
    "if command -v bash >/dev/null 2>&1; then exec bash; fi; exec sh",
];
/// Base argument count (`exec`, `-it`, `-u`, `<user>`, `<container>`) for `podman exec`.
const BASE_CONTAINER_EXEC_ARG_COUNT: usize = 5;
/// Upper bound on the number of arguments passed to `podman pod logs`.
const MAX_POD_LOGS_ARGS: usize = 16;

/// Parameters for executing a command inside a running container via [`exec_container`] (`podman exec`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecContainer<'a, S: AsRef<str>> {
    pub command: &'a [S],
    pub container_name: &'a str,
    pub interactive: bool,
    pub user: Option<&'a str>,
}

/// Parameters for fetching or streaming pod logs via [`logs_pod`] (`podman pod logs`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PodLogs<'a> {
    pub container_name: Option<&'a str>,
    pub follow: bool,
    pub pod_name: &'a str,
    pub since: Option<&'a str>,
    pub tail: Option<&'a str>,
    pub timestamps: bool,
    pub until: Option<&'a str>,
}

/// Outcome of executing `podman pull` for a container image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullOutcome {
    Failed,
    Simulated,
    UpToDate,
    Updated,
}

impl PullOutcome {
    /// Returns the terminal spinner completion suffix for live `podman pull` output.
    #[inline]
    #[must_use]
    pub(crate) const fn spinner_suffix(self) -> &'static str {
        match self {
            Self::Failed => "Failed.",
            Self::Simulated => "Simulated.",
            Self::UpToDate => "Up to date.",
            Self::Updated => "Updated.",
        }
    }
}

/// Result of executing `podman pull`, pairing [`PullOutcome`] with the post-pull local image ID when available.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullResult {
    pub image_id: Option<String>,
    pub outcome: PullOutcome,
}

impl PullResult {
    /// Creates a [`PullResult`] from `outcome` and an optional post-pull local `image_id`.
    #[inline]
    #[must_use]
    pub const fn new(outcome: PullOutcome, image_id: Option<String>) -> Self {
        Self { image_id, outcome }
    }

    /// Creates a [`PullResult`] with `outcome` and no cached local image ID.
    #[inline]
    #[must_use]
    pub const fn from_outcome(outcome: PullOutcome) -> Self {
        Self {
            image_id: None,
            outcome,
        }
    }
}

/// Executes `podman exec [-it|-i] [-u <user>] <container_name> <command...>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `request` contains invalid fields or spawning `podman exec` fails.
pub fn exec_container<S: AsRef<str>, W: Write, E: Write>(
    request: &ExecContainer<'_, S>,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_exec_container(request)?;
    let is_tty = if simulate {
        request.interactive
    } else {
        io::stdin().is_terminal() && io::stdout().is_terminal()
    };
    let arguments = build_container_exec_args(request, is_tty);
    let mode = if request.interactive {
        ExecMode::Interactive
    } else {
        ExecMode::Captured
    };
    super::run_podman_with(
        &arguments,
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Executes `podman pod logs -n [--color] [-f] [--since <since>] [--until <until>] [--tail <tail>] [--timestamps] [-c <container_name>] <pod_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `request` contains invalid fields or spawning `podman pod logs` fails.
pub fn logs_pod<W: Write, E: Write>(
    request: &PodLogs<'_>,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_pod_logs(request)?;
    let use_color = if simulate {
        true
    } else {
        let no_color = env::var_os("NO_COLOR");
        should_use_log_color(false, io::stdout().is_terminal(), no_color.as_deref())
    };
    let arguments = build_pod_logs_args(request, use_color);
    let interrupt_policy = if request.follow {
        InterruptPolicy::QuietOnSigint
    } else {
        InterruptPolicy::WarnOnInterrupt
    };
    super::run_podman_with(
        &arguments,
        &ExecOptions {
            interrupt_policy,
            mode: ExecMode::Interactive,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Executes `podman pull <image_reference>` while displaying progress and returns both [`PullOutcome`] and the post-pull local image ID.
///
/// # Errors
///
/// Returns [`PodError`] if `image_reference` is invalid or spawning `podman pull` fails.
pub fn pull_image_with_id<W: Write, E: Write>(
    image_reference: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PullResult, PodError> {
    let is_tty = !simulate && spinner::is_spinner_tty();
    let mut query_id = query::query_image_id;
    let mut run_spinner = |arguments: &[&str],
                           line_prefix: &str,
                           resolve: &mut dyn FnMut(ExecOutcome) -> &'static str,
                           stdout_writer: &mut W,
                           stderr_writer: &mut E| {
        spinner::exec_spinner_with(
            super::PODMAN_BIN,
            arguments,
            &SpinnerOptions {
                is_tty,
                prefix: line_prefix,
                simulate: false,
            },
            resolve,
            stdout_writer,
            stderr_writer,
        )
    };
    pull_image_with(
        image_reference,
        prefix,
        simulate,
        &mut query_id,
        &mut run_spinner,
        stdout,
        stderr,
    )
}

/// Appends `(flag, value)` to `arguments` when `value` is `Some`.
fn append_flag_pair<'a>(arguments: &mut Vec<&'a str>, flag: &'a str, value: Option<&'a str>) {
    if let Some(raw_value) = value {
        arguments.push(flag);
        arguments.push(raw_value);
    }
}

/// Builds the `podman exec` argument vector from `request` and terminal state `is_tty`.
#[must_use]
fn build_container_exec_args<'a, S: AsRef<str>>(
    request: &'a ExecContainer<'a, S>,
    is_tty: bool,
) -> Vec<&'a str> {
    let capacity = collection::bounded_capacity(
        BASE_CONTAINER_EXEC_ARG_COUNT.saturating_add(request.command.len()),
        MAX_COLLECTION_PREALLOC,
    );
    let mut arguments = Vec::with_capacity(capacity);
    arguments.push("exec");
    if request.interactive {
        if is_tty {
            arguments.push("-it");
        } else {
            arguments.push("-i");
        }
    }
    append_flag_pair(&mut arguments, "-u", request.user);
    arguments.push(request.container_name);
    for token in request.command {
        arguments.push(token.as_ref());
    }
    arguments
}

/// Builds the `podman pod logs` argument vector from `request` and color setting `use_color`.
#[must_use]
fn build_pod_logs_args<'a>(request: &'a PodLogs<'a>, use_color: bool) -> Vec<&'a str> {
    let mut arguments = Vec::with_capacity(MAX_POD_LOGS_ARGS);
    arguments.push("pod");
    arguments.push("logs");
    arguments.push("-n");
    if use_color {
        arguments.push("--color");
    }
    if request.follow {
        arguments.push("-f");
    }
    append_flag_pair(&mut arguments, "--since", request.since);
    append_flag_pair(&mut arguments, "--until", request.until);
    let resolved_tail = request.tail.map(|value| {
        if value.eq_ignore_ascii_case("all") {
            "-1"
        } else {
            value
        }
    });
    append_flag_pair(&mut arguments, "--tail", resolved_tail);
    if request.timestamps {
        arguments.push("--timestamps");
    }
    append_flag_pair(&mut arguments, "-c", request.container_name);
    arguments.push(request.pod_name);
    arguments
}

/// Orchestrates `podman pull` with injectable image-ID lookup and spinner runner for deterministic testing.
fn pull_image_with<W, E, Q, R>(
    image_reference: &str,
    prefix: &str,
    simulate: bool,
    query_id: &mut Q,
    run_spinner: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PullResult, PodError>
where
    W: Write,
    E: Write,
    Q: FnMut(&str) -> Option<String>,
    R: FnMut(
        &[&str],
        &str,
        &mut dyn FnMut(ExecOutcome) -> &'static str,
        &mut W,
        &mut E,
    ) -> Result<(), PodError>,
{
    super::ensure_valid(
        string::is_valid_token(image_reference),
        "invalid image reference",
    )?;
    if simulate {
        command::write_simulated_command(
            super::PODMAN_BIN,
            &["pull", image_reference],
            prefix,
            stdout,
        );
        return Ok(PullResult::from_outcome(PullOutcome::Simulated));
    }
    let pull_prefix = if prefix.is_empty() {
        Cow::Owned(format!("Trying to pull {image_reference}... "))
    } else {
        Cow::Borrowed(prefix)
    };
    let before_id = query_id(image_reference);
    let mut outcome = PullOutcome::Failed;
    let mut pulled_image_id = None;
    let mut resolve = |status: ExecOutcome| {
        let after_id = if status == ExecOutcome::Succeeded {
            query_id(image_reference)
        } else {
            None
        };
        outcome = resolve_pull_outcome(status, before_id.as_deref(), after_id.as_deref());
        pulled_image_id = after_id;
        outcome.spinner_suffix()
    };
    run_spinner(
        &["pull", image_reference],
        &pull_prefix,
        &mut resolve,
        stdout,
        stderr,
    )?;
    Ok(PullResult::new(outcome, pulled_image_id))
}

/// Evaluates [`PullOutcome`] from the process exit status and before/after local image IDs.
#[must_use]
fn resolve_pull_outcome(
    status: ExecOutcome,
    before_id: Option<&str>,
    after_id: Option<&str>,
) -> PullOutcome {
    if status == ExecOutcome::Failed {
        return PullOutcome::Failed;
    }
    match after_id {
        Some(after) if before_id != Some(after) => PullOutcome::Updated,
        _ => PullOutcome::UpToDate,
    }
}

/// Evaluates whether `podman pod logs` should pass `--color`, keeping `--simulate` previews deterministic and treating empty `NO_COLOR` as unset.
#[must_use]
fn should_use_log_color(simulate: bool, is_tty: bool, no_color: Option<&OsStr>) -> bool {
    if simulate {
        return true;
    }
    let color_disabled = no_color.is_some_and(|value| !value.is_empty());
    is_tty && !color_disabled
}

/// Validates all fields of `request` before building `podman exec` arguments.
fn validate_exec_container<S: AsRef<str>>(request: &ExecContainer<'_, S>) -> Result<(), PodError> {
    super::ensure_valid(
        string::is_valid_unmanaged_container_name(request.container_name),
        "invalid container name",
    )?;
    super::ensure_valid(
        request.user.is_none_or(string::is_valid_token),
        "invalid exec user",
    )?;
    let Some(program) = request.command.first().map(AsRef::as_ref) else {
        return super::ensure_valid(false, "missing exec command");
    };
    super::ensure_valid(string::is_valid_token(program), "invalid exec program")?;
    super::ensure_valid(
        request
            .command
            .iter()
            .all(|argument| !string::contains_control_or_bidi(argument.as_ref())),
        "invalid exec argument",
    )
}

/// Validates all fields of `request` before building `podman pod logs` arguments.
fn validate_pod_logs(request: &PodLogs<'_>) -> Result<(), PodError> {
    super::ensure_valid(
        string::is_valid_pod_or_container_name(request.pod_name),
        "invalid pod name",
    )?;
    super::ensure_valid(
        request
            .container_name
            .is_none_or(string::is_valid_pod_or_container_name),
        "invalid container name",
    )?;
    super::ensure_valid(
        request.since.is_none_or(string::is_valid_log_time),
        "invalid since flag",
    )?;
    super::ensure_valid(
        request.until.is_none_or(string::is_valid_log_time),
        "invalid until flag",
    )?;
    super::ensure_valid(
        request.tail.is_none_or(string::is_valid_log_tail),
        "invalid tail flag",
    )
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
