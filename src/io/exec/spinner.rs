// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Terminal-aware Braille spinner runner with bounded `stderr` capture.

use std::env;
use std::ffi::OsStr;
use std::io::{self, IsTerminal, Write};
use std::process::{Child, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use crate::error::PodError;
use crate::io::log;
use crate::utilities::string;
use super::command::{self, ChildGuard, ExecOutcome, InterruptPolicy};

/// Maximum `stderr` bytes captured from a background spinner command (`16 KiB`).
const MAX_SPINNER_STDERR_BYTES: usize = 16 * 1024;
/// ANSI CSI sequence erasing from cursor to end of line on final TTY output.
const SPINNER_CLEAR_EOL: &str = "\x1b[K";
/// Braille spinner frames displayed while waiting for a background process on an interactive TTY.
const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Polling interval in milliseconds between TTY spinner frame updates.
const SPINNER_INTERVAL_MS: u64 = 80;
/// Maximum byte length of the sanitized spinner prefix so prefix plus summary fits within [`log::MAX_LOG_MESSAGE_BYTES`].
const SPINNER_MAX_PREFIX_BYTES: usize = log::MAX_LOG_MESSAGE_BYTES - SPINNER_MAX_SUMMARY_BYTES;
/// Maximum byte length of the sanitized spinner completion summary suffix.
const SPINNER_MAX_SUMMARY_BYTES: usize = 16;
/// VT100 DECRC sequence restoring the saved post-prefix cursor position on TTY frames.
const SPINNER_RESTORE_CURSOR: &str = "\x1b8";
/// VT100 DECSC sequence saving the post-prefix cursor position on TTY startup.
const SPINNER_SAVE_CURSOR: &str = "\x1b7";

/// Public options configuring spinner execution behavior.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SpinnerOptions<'a> {
    pub(super) is_tty: bool,
    pub(super) prefix: &'a str,
    pub(super) simulate: bool,
}

/// Configuration controlling spinner simulation, terminal animation, prefixing, and polling cadence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SpinnerConfig<'a> {
    is_tty: bool,
    poll_interval: Duration,
    prefix: &'a str,
    simulate: bool,
}

/// Executes `program` with `arguments` while rendering a Braille spinner when `options.is_tty` is `true` (or a clean single line otherwise), resolving the final completion label via `resolve_summary`.
///
/// # Errors
///
/// Returns [`PodError`] if spawning, capturing `stderr`, or waiting on the child process fails.
pub(super) fn exec_spinner_with<S, W, E, F>(
    program: &str,
    arguments: &[S],
    options: &SpinnerOptions<'_>,
    resolve_summary: F,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<(), PodError>
where
    S: AsRef<str>,
    W: Write,
    E: Write,
    F: FnOnce(ExecOutcome) -> &'static str,
{
    let config = SpinnerConfig {
        is_tty: options.is_tty,
        poll_interval: Duration::from_millis(SPINNER_INTERVAL_MS),
        prefix: options.prefix,
        simulate: options.simulate,
    };
    exec_spinner_configured(program, arguments, &config, resolve_summary, stdout, stderr)
}

/// Evaluates whether process standard output is an interactive terminal capable of spinner animation.
#[must_use]
pub(super) fn is_spinner_tty() -> bool {
    let term = env::var_os("TERM");
    should_animate_spinner(io::stdout().is_terminal(), term.as_deref())
}

/// Emits bounded captured child `stderr` lines when the process failed or debug logging is enabled.
fn emit_spinner_stderr<E: Write>(captured_stderr: &[u8], status: ExitStatus, stderr: &mut E) {
    if (status.success() && !log::is_debug_enabled()) || captured_stderr.is_empty() {
        return;
    }
    let stderr_text = String::from_utf8_lossy(captured_stderr);
    for line in stderr_text.lines() {
        log::write_print(stderr, line);
    }
}

/// Executes `program` with explicit `config` controls for deterministic testing.
fn exec_spinner_configured<S, W, E, F>(
    program: &str,
    arguments: &[S],
    config: &SpinnerConfig<'_>,
    resolve_summary: F,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<(), PodError>
where
    S: AsRef<str>,
    W: Write,
    E: Write,
    F: FnOnce(ExecOutcome) -> &'static str,
{
    if config.simulate {
        command::write_simulated_command(program, arguments, config.prefix, stdout);
        return Ok(());
    }
    command::log_debug_command(program, arguments, stderr);
    let mut child = command::build_command(program, arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let sanitized_prefix = string::sanitize_text(config.prefix, SPINNER_MAX_PREFIX_BYTES);
    let (exit_status, captured_stderr) = run_spinner_child(
        &mut child,
        &sanitized_prefix,
        config.is_tty,
        config.poll_interval,
        stdout,
    )?;
    let outcome = ExecOutcome::from_status(exit_status);
    let summary = resolve_summary(outcome);
    write_spinner_result(stdout, &sanitized_prefix, summary, config.is_tty);
    emit_spinner_stderr(&captured_stderr, exit_status, stderr);
    command::warn_on_exit_failure(exit_status, InterruptPolicy::WarnOnInterrupt, stderr);
    Ok(())
}

/// Drains bounded `stderr` in a scoped thread while waiting on `child` (animating spinner frames only when `is_tty` is `true`).
fn run_spinner_child<W: Write>(
    child: &mut Child,
    sanitized_prefix: &str,
    is_tty: bool,
    poll_interval: Duration,
    stdout: &mut W,
) -> Result<(ExitStatus, Vec<u8>), PodError> {
    let stderr_pipe = child.stderr.take();
    thread::scope(|scope| {
        let stderr_handle = match thread::Builder::new().spawn_scoped(scope, move || {
            command::read_optional_pipe(stderr_pipe, MAX_SPINNER_STDERR_BYTES)
        }) {
            Ok(handle) => handle,
            Err(error) => {
                let mut guard = ChildGuard::new(child);
                guard.kill_and_reap();
                return Err(PodError::from(error));
            }
        };
        let mut guard = ChildGuard::new(child);
        let status_result = if is_tty {
            wait_with_spinner(&mut guard, sanitized_prefix, poll_interval, stdout)
        } else {
            guard.wait().map_err(PodError::from)
        };
        if status_result.is_err() {
            guard.kill_and_reap();
        }
        let stderr_result = stderr_handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("stderr reader thread panicked")));
        let status = status_result?;
        let captured_stderr = stderr_result?;
        Ok((status, captured_stderr))
    })
}

/// Evaluates whether spinner animation should be enabled for `is_terminal` and optional `term`.
#[must_use]
fn should_animate_spinner(is_terminal: bool, term: Option<&OsStr>) -> bool {
    is_terminal && term != Some(OsStr::new("dumb"))
}

/// Polls `guard` until completion while rendering Braille spinner frames after `sanitized_prefix` on `stdout`.
fn wait_with_spinner<W: Write>(
    guard: &mut ChildGuard<'_>,
    sanitized_prefix: &str,
    poll_interval: Duration,
    stdout: &mut W,
) -> Result<ExitStatus, PodError> {
    let _ = write!(stdout, "{sanitized_prefix}{SPINNER_SAVE_CURSOR}");
    let _ = stdout.flush();
    let mut frames = SPINNER_FRAMES.iter().copied().cycle();
    loop {
        let frame = frames.next().unwrap_or("⠋");
        write_spinner_frame(stdout, frame);
        match guard.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(poll_interval),
            Err(error) => {
                let _ = writeln!(stdout, "{SPINNER_RESTORE_CURSOR}{SPINNER_CLEAR_EOL}");
                let _ = stdout.flush();
                return Err(PodError::from(error));
            }
        }
    }
}

/// Writes a single restored-cursor spinner frame (`\x1b8<frame>`) to `stdout` and flushes the stream.
fn write_spinner_frame<W: Write>(stdout: &mut W, frame: &str) {
    let _ = write!(stdout, "{SPINNER_RESTORE_CURSOR}{frame}");
    let _ = stdout.flush();
}

/// Writes the final sanitized spinner completion line to `stdout` and flushes the stream.
fn write_spinner_result<W: Write>(
    stdout: &mut W,
    sanitized_prefix: &str,
    summary: &str,
    is_tty: bool,
) {
    let sanitized_summary = string::sanitize_text(summary, SPINNER_MAX_SUMMARY_BYTES);
    if is_tty {
        let _ = writeln!(
            stdout,
            "{SPINNER_RESTORE_CURSOR}{sanitized_summary}{SPINNER_CLEAR_EOL}"
        );
    } else {
        let _ = writeln!(stdout, "{sanitized_prefix}{sanitized_summary}");
    }
    let _ = stdout.flush();
}

#[cfg(test)]
#[path = "spinner_tests.rs"]
mod tests;
