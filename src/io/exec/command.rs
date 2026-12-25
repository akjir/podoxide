// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Direct operating system process execution helpers.

use std::borrow::Cow;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;

use crate::error::PodError;
use crate::io::log;
use crate::utilities::{format, path, string};

/// POSIX exit code emitted by processes that handle `SIGINT` and exit via `128 + SIGINT`.
const EXIT_CODE_SIGINT: i32 = 128 + SIGINT;
/// Initial allocation size for bounded process stream capture buffers.
const INITIAL_CAPTURE_CAPACITY: usize = 4096;
/// Maximum bytes captured from a single child process stream (`4 MiB`).
const MAX_CAPTURED_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// POSIX signal number for interactive terminal interrupt (`SIGINT`).
const SIGINT: i32 = 2;

/// Exit outcome of an external process execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecOutcome {
    Failed,
    Succeeded,
}

impl ExecOutcome {
    /// Combines two execution outcomes, returning [`ExecOutcome::Failed`] if either failed.
    #[inline]
    #[must_use]
    pub const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Succeeded, Self::Succeeded) => Self::Succeeded,
            _ => Self::Failed,
        }
    }

    /// Converts a process [`ExitStatus`] into [`ExecOutcome::Succeeded`] or [`ExecOutcome::Failed`].
    #[inline]
    #[must_use]
    pub(super) fn from_status(status: ExitStatus) -> Self {
        Self::from_status_with_policy(status, InterruptPolicy::WarnOnInterrupt)
    }

    /// Converts a process [`ExitStatus`] into [`ExecOutcome`], treating `SIGINT` (signal `2` or exit code `130`) as [`ExecOutcome::Succeeded`] under [`InterruptPolicy::QuietOnSigint`].
    #[inline]
    #[must_use]
    pub(super) fn from_status_with_policy(
        status: ExitStatus,
        interrupt_policy: InterruptPolicy,
    ) -> Self {
        if status.success() || is_quiet_sigint(status, interrupt_policy) {
            Self::Succeeded
        } else {
            Self::Failed
        }
    }
}

/// RAII guard that kills and reaps a spawned child process unless explicitly disarmed after `wait()`.
pub(super) struct ChildGuard<'a> {
    armed: bool,
    child: &'a mut Child,
}

impl<'a> ChildGuard<'a> {
    /// Creates an armed guard for `child`.
    #[must_use]
    pub(super) fn new(child: &'a mut Child) -> Self {
        Self { armed: true, child }
    }

    /// Disarms the guard after `child` has been reaped cleanly.
    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }

    /// Immediately kills and reaps the guarded child and disarms further drop cleanup.
    pub(super) fn kill_and_reap(&mut self) {
        if self.armed {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.armed = false;
        }
    }

    /// Polls `try_wait()` on the guarded child, disarming when an exit status is returned.
    pub(super) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.armed = false;
                Ok(Some(status))
            }
            Ok(None) => Ok(None),
            Err(error) => {
                self.kill_and_reap();
                Err(error)
            }
        }
    }

    /// Waits for the guarded child to exit, disarming on success or killing and reaping on wait error.
    pub(super) fn wait(&mut self) -> io::Result<ExitStatus> {
        match self.child.wait() {
            Ok(status) => {
                self.armed = false;
                Ok(status)
            }
            Err(error) => {
                self.kill_and_reap();
                Err(error)
            }
        }
    }
}

impl Drop for ChildGuard<'_> {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}

/// Output and standard-stream handling mode for external process execution.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ExecMode {
    #[default]
    Captured,
    Interactive,
}

/// Execution options controlling output mode, interrupt warning policy, prefixing, and simulation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct ExecOptions<'a> {
    pub(super) interrupt_policy: InterruptPolicy,
    pub(super) mode: ExecMode,
    pub(super) prefix: &'a str,
    pub(super) simulate: bool,
}

/// Controls whether a `SIGINT` signal termination emits a warning on `stderr`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum InterruptPolicy {
    QuietOnSigint,
    #[default]
    WarnOnInterrupt,
}

/// Bounded `stdout`, `stderr`, and exit status collected from a child process.
struct CapturedOutput {
    status: ExitStatus,
    stderr: Vec<u8>,
    stdout: Vec<u8>,
}

/// Executes `editor` with `file_path` interactively (or prints the command when `simulate` is `true`) and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `editor` or `file_path` is invalid or if spawning the editor process fails.
pub fn exec_editor_with<W, E>(
    editor: &str,
    file_path: &Path,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
{
    if !path::is_valid_editor_value(editor) {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid editor executable",
        )));
    }
    let Some(raw_path) = file_path
        .to_str()
        .filter(|_| path::is_valid_target_path(file_path))
    else {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid editor target path",
        )));
    };
    let safe_path = normalize_editor_target(raw_path);
    exec_with(
        editor,
        &[safe_path.as_ref()],
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode: ExecMode::Interactive,
            prefix: "",
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Constructs a [`Command`] for `program` populated with `arguments`.
#[must_use]
pub(super) fn build_command<S: AsRef<str>>(program: &str, arguments: &[S]) -> Command {
    let mut command = Command::new(program);
    for argument in arguments {
        command.arg(argument.as_ref());
    }
    command
}

/// Executes `program` with `arguments` directly and returns bounded UTF-8 `stdout` when exit status is `0`.
#[must_use]
pub(super) fn exec_capture(program: &str, arguments: &[&str]) -> Option<String> {
    exec_capture_bounded(program, arguments, MAX_CAPTURED_OUTPUT_BYTES)
}

/// Executes `program` with `arguments` and returns bounded UTF-8 `stdout` when exit status is `0` and output fits within `max_bytes`.
#[must_use]
pub(super) fn exec_capture_bounded(
    program: &str,
    arguments: &[&str],
    max_bytes: usize,
) -> Option<String> {
    let mut child = build_command(program, arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut guard = ChildGuard::new(&mut child);
    let stdout_pipe = guard.child.stdout.take()?;
    let (stdout_bytes, truncated) = read_bounded_bytes(stdout_pipe, max_bytes).ok()?;
    let status = guard.wait().ok()?;
    if !status.success() || truncated {
        return None;
    }
    String::from_utf8(stdout_bytes).ok()
}

/// Executes `program` with `arguments` using `options`, routing formatted output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if spawning or waiting on the process fails.
pub(super) fn exec_with<S, W, E>(
    program: &str,
    arguments: &[S],
    options: &ExecOptions<'_>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    S: AsRef<str>,
    W: Write,
    E: Write,
{
    if options.simulate {
        write_simulated_command(program, arguments, options.prefix, stdout);
        return Ok(ExecOutcome::Succeeded);
    }
    log_debug_command(program, arguments, stderr);
    match options.mode {
        ExecMode::Captured => run_captured(
            program,
            arguments,
            options.prefix,
            MAX_CAPTURED_OUTPUT_BYTES,
            options.interrupt_policy,
            stdout,
            stderr,
        ),
        ExecMode::Interactive => {
            run_interactive(program, arguments, options.interrupt_policy, stderr)
        }
    }
}

/// Logs `Execute: <command>` to `stderr` when debug logging is enabled.
pub(super) fn log_debug_command<S: AsRef<str>, E: Write>(
    program: &str,
    arguments: &[S],
    stderr: &mut E,
) {
    if log::is_debug_enabled() {
        let formatted = format::format_command(program, arguments);
        log::write_debug(stderr, &format!("Execute: {formatted}"));
    }
}

/// Reads at most `max_bytes` from `reader` without exceeding `max_bytes` capacity and drains remaining bytes to EOF so pipe writers never receive `SIGPIPE`.
pub(super) fn read_bounded_bytes<R: Read>(
    mut reader: R,
    max_bytes: usize,
) -> io::Result<(Vec<u8>, bool)> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; INITIAL_CAPTURE_CAPACITY];
    let mut truncated = false;
    loop {
        let bytes_read = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if !truncated && append_bounded_chunk(&mut buffer, &chunk[..bytes_read], max_bytes) {
            truncated = true;
        }
    }
    Ok((buffer, truncated))
}

/// Reads up to `max_bytes` from an optional child stream pipe, returning an empty buffer when `None`.
pub(super) fn read_optional_pipe<R: Read>(
    pipe: Option<R>,
    max_bytes: usize,
) -> io::Result<Vec<u8>> {
    let Some(reader) = pipe else {
        return Ok(Vec::new());
    };
    let (bytes, _) = read_bounded_bytes(reader, max_bytes)?;
    Ok(bytes)
}

/// Writes a warning to `stderr` when `status` exited with a non-zero code or was terminated by a signal,
/// suppressing `SIGINT` warnings when `interrupt_policy` is [`InterruptPolicy::QuietOnSigint`].
pub(super) fn warn_on_exit_failure<E: Write>(
    status: ExitStatus,
    interrupt_policy: InterruptPolicy,
    stderr: &mut E,
) {
    if status.success() || is_quiet_sigint(status, interrupt_policy) {
        return;
    }
    if let Some(code) = status.code() {
        log::write_warning(stderr, &format!("Command exited with code '{code}'."));
        return;
    }
    log::write_warning(stderr, "Command terminated by signal.");
}

/// Writes `prefix` (when non-empty, without trailing spaces) and the shell-escaped simulated command line, preserving leading space indentation from `prefix`.
pub(super) fn write_simulated_command<S: AsRef<str>, W: Write>(
    program: &str,
    arguments: &[S],
    prefix: &str,
    stdout: &mut W,
) {
    let formatted = format::format_command(program, arguments);
    let trimmed_prefix = prefix.trim_end_matches(' ');
    if !trimmed_prefix.is_empty() {
        log::write_print(stdout, trimmed_prefix);
    }
    let indent_len = prefix
        .len()
        .saturating_sub(prefix.trim_start_matches(' ').len());
    let indent = &prefix[..indent_len];
    if indent.is_empty() {
        log::write_print(stdout, &formatted);
    } else {
        log::write_print(stdout, &format!("{indent}{formatted}"));
    }
}

/// Appends up to the remaining bytes of `chunk` into `buffer` within `max_bytes`, returning `true` when `chunk` exceeded the remaining capacity.
fn append_bounded_chunk(buffer: &mut Vec<u8>, chunk: &[u8], max_bytes: usize) -> bool {
    let remaining = max_bytes.saturating_sub(buffer.len());
    let to_copy = chunk.len().min(remaining);
    if to_copy > 0 {
        let target_len = buffer.len() + to_copy;
        if buffer.capacity() < target_len {
            let desired = target_len
                .max(buffer.capacity().saturating_mul(2))
                .max(INITIAL_CAPTURE_CAPACITY.min(max_bytes))
                .min(max_bytes);
            buffer.reserve_exact(desired.saturating_sub(buffer.len()));
        }
        buffer.extend_from_slice(&chunk[..to_copy]);
    }
    chunk.len() > remaining
}

/// Drains bounded `stdout` and `stderr` concurrently from `child` without pipe deadlocks and reaps `child`.
fn capture_child_streams(child: &mut Child, max_bytes: usize) -> io::Result<CapturedOutput> {
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (stdout_result, stderr_result) = thread::scope(|scope| {
        let stderr_handle = match thread::Builder::new()
            .spawn_scoped(scope, move || read_optional_pipe(stderr_pipe, max_bytes))
        {
            Ok(handle) => handle,
            Err(error) => {
                let mut guard = ChildGuard::new(child);
                guard.kill_and_reap();
                return (Err(error), Ok(Vec::new()));
            }
        };
        let mut guard = ChildGuard::new(child);
        let stdout_result = read_optional_pipe(stdout_pipe, max_bytes);
        if stdout_result.is_err() {
            guard.kill_and_reap();
        }
        let stderr_result = stderr_handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("stderr reader thread panicked")));
        if stderr_result.is_err() {
            guard.kill_and_reap();
        } else if stdout_result.is_ok() {
            guard.disarm();
        }
        (stdout_result, stderr_result)
    });
    let mut guard = ChildGuard::new(child);
    let stdout = stdout_result?;
    let stderr = stderr_result?;
    let status = guard.wait()?;
    Ok(CapturedOutput {
        status,
        stderr,
        stdout,
    })
}

/// Writes each line of `text` to `writer`, prepending `clamped_prefix` to the first emitted line within [`log::MAX_LOG_MESSAGE_BYTES`].
fn emit_captured_lines<W: Write>(
    text: &str,
    clamped_prefix: &str,
    writer: &mut W,
    output_captured: &mut bool,
) {
    let remaining_after_prefix = log::MAX_LOG_MESSAGE_BYTES.saturating_sub(clamped_prefix.len());
    for line in text.lines() {
        if *output_captured || clamped_prefix.is_empty() {
            log::write_print(writer, line);
        } else {
            let clamped_line = string::clamp_utf8_prefix(line, remaining_after_prefix);
            log::write_print(writer, &format!("{clamped_prefix}{clamped_line}"));
        }
        *output_captured = true;
    }
}

/// Evaluates whether `status` represents an expected `SIGINT` interruption under `interrupt_policy`.
#[inline]
#[must_use]
fn is_quiet_sigint(status: ExitStatus, interrupt_policy: InterruptPolicy) -> bool {
    interrupt_policy == InterruptPolicy::QuietOnSigint
        && (status.signal() == Some(SIGINT) || status.code() == Some(EXIT_CODE_SIGINT))
}

/// Prefixes bare relative editor file paths with `./` so editors never parse them as options.
#[must_use]
fn normalize_editor_target(raw_path: &str) -> Cow<'_, str> {
    if raw_path.starts_with('/') || raw_path.starts_with("./") {
        return Cow::Borrowed(raw_path);
    }
    Cow::Owned(format!("./{raw_path}"))
}

/// Executes `program` with `arguments`, writing bounded `stdout` to `stdout`, bounded `stderr` to `stderr`, and logging exit warnings to `stderr`.
fn run_captured<S, W, E>(
    program: &str,
    arguments: &[S],
    prefix: &str,
    max_bytes: usize,
    interrupt_policy: InterruptPolicy,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    S: AsRef<str>,
    W: Write,
    E: Write,
{
    let mut child = build_command(program, arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let captured = capture_child_streams(&mut child, max_bytes)?;
    let stdout_text = String::from_utf8_lossy(&captured.stdout);
    let stderr_text = String::from_utf8_lossy(&captured.stderr);
    let clamped_prefix = string::clamp_utf8_prefix(prefix, log::MAX_LOG_MESSAGE_BYTES);
    let mut output_captured = false;
    emit_captured_lines(&stdout_text, clamped_prefix, stdout, &mut output_captured);
    emit_captured_lines(&stderr_text, clamped_prefix, stderr, &mut output_captured);
    if !output_captured {
        let ellipsis_prefix =
            string::clamp_utf8_prefix(clamped_prefix, log::MAX_LOG_MESSAGE_BYTES.saturating_sub(3));
        log::write_print(stdout, &format!("{ellipsis_prefix}..."));
    }
    warn_on_exit_failure(captured.status, interrupt_policy, stderr);
    Ok(ExecOutcome::from_status_with_policy(
        captured.status,
        interrupt_policy,
    ))
}

/// Executes `program` with `arguments` interactively, inheriting standard streams and logging exit warnings to `stderr`.
fn run_interactive<S, E>(
    program: &str,
    arguments: &[S],
    interrupt_policy: InterruptPolicy,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    S: AsRef<str>,
    E: Write,
{
    let status = build_command(program, arguments).status()?;
    warn_on_exit_failure(status, interrupt_policy, stderr);
    Ok(ExecOutcome::from_status_with_policy(
        status,
        interrupt_policy,
    ))
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
