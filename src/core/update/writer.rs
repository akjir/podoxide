// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Line- and carriage-return-aware indented writer adapter for nested pod output.

use std::io::{self, Write};

/// Writer adapter that prepends a fixed indentation prefix to every non-empty line and carriage-return rewrite.
pub struct IndentedWriter<'a, W: Write> {
    at_line_start: bool,
    indent: &'a str,
    inner: &'a mut W,
}

impl<'a, W: Write> IndentedWriter<'a, W> {
    /// Creates an [`IndentedWriter`] that prefixes non-empty lines written to `inner` with `indent`.
    #[must_use]
    pub const fn new(inner: &'a mut W, indent: &'a str) -> Self {
        Self {
            at_line_start: true,
            indent,
            inner,
        }
    }
}

impl<W: Write> Write for IndentedWriter<'_, W> {
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for segment in buf.split_inclusive(|&byte| byte == b'\n' || byte == b'\r') {
            if self.at_line_start && segment != b"\n" && segment != b"\r" {
                self.inner.write_all(self.indent.as_bytes())?;
            }
            self.inner.write_all(segment)?;
            self.at_line_start = segment.ends_with(b"\n") || segment.ends_with(b"\r");
        }
        Ok(buf.len())
    }
}
