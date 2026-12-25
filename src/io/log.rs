// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Structured output and diagnostic logging for Podoxide.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::io::{self, Write};
#[cfg(test)]
use std::marker::PhantomData;

use crate::error::PodError;
use crate::utilities::string;

/// Maximum payload bytes written per diagnostic or output line.
pub const MAX_LOG_MESSAGE_BYTES: usize = 4096;

/// Initial capacity reserved for scratch line-formatting buffers.
const INITIAL_LINE_BUFFER_CAPACITY: usize = 128;
/// Minimum digit width used for 1-based line numbers in [`write_numbered_lines`].
const MIN_LINE_NUMBER_WIDTH: usize = 3;

thread_local! {
    /// Thread-local capture buffer silencing `log::debug` stderr output while a `DebugGuard` is active in tests.
    #[cfg(test)]
    static DEBUG_CAPTURE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// Thread-local flag controlling whether `DEBUG:` messages are emitted.
    static DEBUG_ENABLED: Cell<bool> = const { Cell::new(false) };
    /// Thread-local reusable line-formatting scratch buffer bounded by [`MAX_LOG_MESSAGE_BYTES`].
    static LINE_SCRATCH: RefCell<String> = const { RefCell::new(String::new()) };
}

/// RAII guard restoring the thread-local debug logging state and capturing `log::debug` output when dropped in tests.
#[cfg(test)]
pub(crate) struct DebugGuard {
    _not_send: PhantomData<*const ()>,
    previous: bool,
    previous_capture: Option<Vec<u8>>,
}

#[cfg(test)]
impl DebugGuard {
    /// Sets the thread-local debug state to `enabled` and captures `log::debug` output until dropped.
    #[must_use]
    pub(crate) fn new(enabled: bool) -> Self {
        let previous = is_debug_enabled();
        set_debug_enabled(enabled);
        let previous_capture = DEBUG_CAPTURE.with(|cell| cell.borrow_mut().replace(Vec::new()));
        Self {
            _not_send: PhantomData,
            previous,
            previous_capture,
        }
    }

    /// Returns the UTF-8 `log::debug` output captured since this guard was created.
    #[must_use]
    pub(crate) fn captured_output(&self) -> String {
        DEBUG_CAPTURE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|bytes| String::from_utf8(bytes.clone()).unwrap_or_default())
                .unwrap_or_default()
        })
    }
}

#[cfg(test)]
impl Drop for DebugGuard {
    fn drop(&mut self) {
        set_debug_enabled(self.previous);
        let previous_capture = self.previous_capture.take();
        DEBUG_CAPTURE.with(|cell| {
            *cell.borrow_mut() = previous_capture;
        });
    }
}

/// Writes a debug diagnostic message (`DEBUG: <message>`) to standard error when debug mode is enabled.
pub fn debug(message: &str) {
    if !is_debug_enabled() {
        return;
    }
    #[cfg(test)]
    if capture_debug_message(message) {
        return;
    }
    let _ = write_line(&mut io::stderr().lock(), "DEBUG: ", message);
}

/// Returns `true` when verbose debug logging is enabled.
#[inline]
#[must_use]
pub fn is_debug_enabled() -> bool {
    DEBUG_ENABLED.get()
}

/// Enables or disables verbose debug logging.
pub fn set_debug_enabled(enabled: bool) {
    DEBUG_ENABLED.set(enabled);
}

/// Writes a debug diagnostic message (`DEBUG: <message>`) to `writer` when debug mode is enabled.
pub fn write_debug<W: Write>(writer: &mut W, message: &str) {
    if is_debug_enabled() {
        let _ = write_line(writer, "DEBUG: ", message);
    }
}

/// Writes an informational diagnostic message (`INFO: <message>`) to the provided output stream.
pub fn write_info<W: Write>(writer: &mut W, message: &str) {
    let _ = write_line(writer, "INFO: ", message);
}

/// Writes each line of `content` prefixed with its right-aligned 1-based line number to `writer`.
pub fn write_numbered_lines<W: Write>(writer: &mut W, content: &str) {
    let total_lines = content.lines().count();
    if total_lines == 0 {
        return;
    }
    let width = (total_lines.checked_ilog10().unwrap_or(0) as usize + 1).max(MIN_LINE_NUMBER_WIDTH);
    let mut line_buffer = String::with_capacity(INITIAL_LINE_BUFFER_CAPACITY);
    for (zero_based, line) in content.lines().enumerate() {
        line_buffer.clear();
        let line_number = zero_based + 1;
        let _ = write!(&mut line_buffer, "{line_number:>width$}: ");
        let remaining = MAX_LOG_MESSAGE_BYTES.saturating_sub(line_buffer.len());
        string::push_sanitized_str(&mut line_buffer, line, remaining);
        line_buffer.push('\n');
        if writer.write_all(line_buffer.as_bytes()).is_err() {
            break;
        }
    }
}

/// Writes a structured [`PodError`] (including any multi-line compiler diagnostic) to `writer`.
pub fn write_pod_error<W: Write>(writer: &mut W, error: &PodError) {
    let rendered = error.to_string();
    if error.diagnostic().is_none() {
        let _ = write_line(writer, "ERROR: ", &rendered);
        return;
    }
    let mut lines = rendered.lines();
    if let Some(header) = lines.next()
        && write_line(writer, "ERROR: ", header).is_err()
    {
        return;
    }
    for body_line in lines {
        if write_line(writer, "", body_line).is_err() {
            break;
        }
    }
}

/// Writes a standard output line (`<message>`) to the provided output stream.
pub fn write_print<W: Write>(writer: &mut W, message: &str) {
    let _ = write_line(writer, "", message);
}

/// Writes a warning diagnostic message (`WARNING: <message>`) to the provided output stream.
pub fn write_warning<W: Write>(writer: &mut W, message: &str) {
    let _ = write_line(writer, "WARNING: ", message);
}

/// Routes a debug message into the thread-local test capture buffer when active.
#[cfg(test)]
fn capture_debug_message(message: &str) -> bool {
    DEBUG_CAPTURE.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut()
            && let Some(buffer) = slot.as_mut()
        {
            let _ = write_line(buffer, "DEBUG: ", message);
            return true;
        }
        false
    })
}

/// Formats `prefix` and `clamped` into `buffer` and writes the terminated line to `writer`.
fn format_and_write_line<W: Write>(
    writer: &mut W,
    buffer: &mut String,
    prefix: &str,
    clamped: &str,
) -> io::Result<()> {
    buffer.clear();
    let needed = prefix.len() + clamped.len() + 1;
    buffer.reserve(needed);
    buffer.push_str(prefix);
    string::push_sanitized_str(buffer, clamped, clamped.len());
    buffer.push('\n');
    writer.write_all(buffer.as_bytes())
}

/// Formats a single sanitized output line with `prefix`, clamped to [`MAX_LOG_MESSAGE_BYTES`], and writes it to `writer`.
fn write_line<W: Write>(writer: &mut W, prefix: &str, message: &str) -> io::Result<()> {
    let clamped = string::clamp_utf8_prefix(message, MAX_LOG_MESSAGE_BYTES);
    LINE_SCRATCH.with(|cell| {
        if let Ok(mut buffer) = cell.try_borrow_mut() {
            format_and_write_line(writer, &mut buffer, prefix, clamped)
        } else {
            let mut fallback = String::with_capacity(prefix.len() + clamped.len() + 1);
            format_and_write_line(writer, &mut fallback, prefix, clamped)
        }
    })
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};
    use std::thread;

    use crate::error::{CliError, CliErrorKind, PodError, RecipeError, RecipeErrorKind};
    use crate::io::system::test_support::BrokenPipeWriter;
    use super::{
        DebugGuard, MAX_LOG_MESSAGE_BYTES, debug, is_debug_enabled, set_debug_enabled, write_debug,
        write_info, write_numbered_lines, write_pod_error, write_print, write_warning,
    };

    #[test]
    fn debug_guard_restores_state_across_panics() {
        let _baseline = DebugGuard::new(false);
        assert!(!is_debug_enabled());

        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            let _active = DebugGuard::new(true);
            assert!(is_debug_enabled());
            panic!("intentional test panic");
        }));
        assert!(result.is_err());
        assert!(!is_debug_enabled());
    }

    #[test]
    fn red_team_control_escape_bidi_and_oversized_utf8_bounds() {
        let mut buffer = Vec::new();
        write_warning(
            &mut buffer,
            "bad\nINFO: Forged line\rWARNING: Overwritten\x1b[31mANSI\0null\u{009b}CSI\u{202e}RLO",
        );
        let output = String::from_utf8(buffer).unwrap();
        assert_eq!(output.lines().count(), 1);
        assert!(output.starts_with("WARNING: "));
        assert!(!output.contains('\r'));
        assert!(!output.contains('\x1b'));
        assert!(!output.contains('\0'));
        assert!(!output.contains('\u{009b}'));
        assert!(!output.contains('\u{202e}'));

        let multi_byte = "ä".repeat((MAX_LOG_MESSAGE_BYTES / 2) + 50);
        let mut oversized_buffer = Vec::new();
        write_print(&mut oversized_buffer, &format!("x{multi_byte}"));
        let oversized_output = String::from_utf8(oversized_buffer).unwrap();
        let trimmed = oversized_output.trim_end_matches('\n');
        assert!(trimmed.len() <= MAX_LOG_MESSAGE_BYTES);
        assert!(trimmed.ends_with('ä'));

        let mut failing = BrokenPipeWriter;
        write_info(&mut failing, "graceful broken pipe handling");
        write_print(&mut failing, "graceful broken pipe handling");
        write_warning(&mut failing, "graceful broken pipe handling");
        write_numbered_lines(&mut failing, "line1\nline2\n");
    }

    #[test]
    fn thread_local_debug_state_isolation() {
        let _guard = DebugGuard::new(false);
        assert!(!is_debug_enabled());

        let spawned_state = thread::spawn(|| {
            let _child_guard = DebugGuard::new(true);
            is_debug_enabled()
        })
        .join()
        .unwrap();

        assert!(spawned_state);
        assert!(!is_debug_enabled());

        set_debug_enabled(true);
        assert!(is_debug_enabled());

        let child_inherits_false = thread::spawn(is_debug_enabled).join().unwrap();
        assert!(!child_inherits_false);
    }

    #[test]
    fn write_and_stderr_logging_levels_and_debug_toggle() {
        let _baseline = DebugGuard::new(false);
        let mut buffer = Vec::new();

        assert!(!is_debug_enabled());
        write_debug(&mut buffer, "Suppressed debug message.");
        debug("suppressed stderr debug output");
        assert!(buffer.is_empty());

        let enabled = DebugGuard::new(true);
        assert!(is_debug_enabled());
        debug("captured stderr debug output");
        assert_eq!(
            enabled.captured_output(),
            "DEBUG: captured stderr debug output\n"
        );
        write_debug(&mut buffer, "Debug mode is enabled.");
        write_info(&mut buffer, "Simulate mode is active.");
        write_warning(
            &mut buffer,
            "Podoxide is running with elevated privileges (sudo).",
        );
        write_print(&mut buffer, "Podoxide 0.1.0");
        write_numbered_lines(&mut buffer, "first line\nsecond line\n");

        let output = String::from_utf8(buffer).unwrap();
        assert!(output.contains("DEBUG: Debug mode is enabled.\n"));
        assert!(!output.contains("Suppressed debug message."));
        assert!(output.contains("INFO: Simulate mode is active.\n"));
        assert!(output.contains("WARNING: Podoxide is running with elevated privileges (sudo).\n"));
        assert!(output.contains("Podoxide 0.1.0\n"));
        assert!(output.contains("  1: first line\n  2: second line\n"));

        let mut diagnostic_buffer = Vec::new();
        let recipe_error = RecipeError::with_token(
            RecipeErrorKind::InvalidVolume,
            28,
            "/var/lib/db/data:Z",
        )
        .with_diagnostic(
            &format!(
                "{}    volume   data /var/lib/db/data:Z # Mounts 'data' with SELinux label 'Z'\n",
                "\n".repeat(27)
            ),
            "./recipe.pod",
        );
        let pod_error_value = PodError::from(recipe_error);
        write_pod_error(&mut diagnostic_buffer, &pod_error_value);
        let diagnostic_output = String::from_utf8(diagnostic_buffer).unwrap();
        assert!(diagnostic_output.starts_with(
            "ERROR: Recipe error: line 28: invalid volume mount in recipe: '/var/lib/db/data:Z'\n"
        ));
        assert!(diagnostic_output.contains(" --> ./recipe.pod:28:19\n"));
        assert!(diagnostic_output.contains("28 |     volume   data /var/lib/db/data:Z"));
        assert!(diagnostic_output.contains("   |                   ^^^^^^^^^^^^^^^^^^"));
        assert!(diagnostic_output.contains("= help: pass volume options"));

        let mut plain_buffer = Vec::new();
        let plain_error =
            PodError::from(CliError::with_argument(CliErrorKind::UnknownFlag, "--bad"));
        write_pod_error(&mut plain_buffer, &plain_error);
        let plain_output = String::from_utf8(plain_buffer).unwrap();
        assert_eq!(plain_output.lines().count(), 1);
        assert!(plain_output.starts_with("ERROR: CLI error:"));
    }

    #[test]
    fn write_numbered_lines_handles_empty_crlf_and_four_digit_line_counts() {
        let mut empty_buffer = Vec::new();
        write_numbered_lines(&mut empty_buffer, "");
        assert!(empty_buffer.is_empty());

        let mut crlf_buffer = Vec::new();
        write_numbered_lines(&mut crlf_buffer, "alpha\r\nbeta\r\n");
        assert_eq!(
            String::from_utf8(crlf_buffer).unwrap(),
            "  1: alpha\n  2: beta\n"
        );

        let thousand = "x\n".repeat(1000);
        let mut large_buffer = Vec::new();
        write_numbered_lines(&mut large_buffer, &thousand);
        let large_output = String::from_utf8(large_buffer).unwrap();
        let mut lines = large_output.lines();
        assert_eq!(lines.next(), Some("   1: x"));
        assert_eq!(lines.last(), Some("1000: x"));
    }
}
