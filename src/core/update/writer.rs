// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Line- and carriage-return-aware indented writer adapter for nested pod output.

use std::io::{self, Write};

/// Writer adapter that prepends a fixed indentation prefix to every non-empty line and carriage-return rewrite.
pub struct IndentedWriter<'a, W: Write> {
    at_line_start: bool,
    indent: &'a str,
    indent_offset: usize,
    inner: &'a mut W,
}

impl<'a, W: Write> IndentedWriter<'a, W> {
    /// Creates an [`IndentedWriter`] that prefixes non-empty lines written to `inner` with `indent`.
    #[must_use]
    pub const fn new(inner: &'a mut W, indent: &'a str) -> Self {
        Self {
            at_line_start: true,
            indent,
            indent_offset: 0,
            inner,
        }
    }

    /// Writes any remaining bytes of `self.indent` to `self.inner`, preserving progress across partial writes.
    fn write_indent(&mut self) -> io::Result<()> {
        let indent_bytes = self.indent.as_bytes();
        while self.indent_offset < indent_bytes.len() {
            match self.inner.write(&indent_bytes[self.indent_offset..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write indentation prefix",
                    ));
                }
                Ok(count) => self.indent_offset += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.indent_offset = 0;
        self.at_line_start = false;
        Ok(())
    }

    /// Writes `segment` to `self.inner`, retrying [`io::ErrorKind::Interrupted`].
    fn write_segment(&mut self, segment: &[u8]) -> io::Result<usize> {
        loop {
            match self.inner.write(segment) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                result => return result,
            }
        }
    }
}

impl<W: Write> Write for IndentedWriter<'_, W> {
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut written = 0;
        for segment in buffer.split_inclusive(|&byte| byte == b'\n' || byte == b'\r') {
            if self.at_line_start
                && segment != b"\n"
                && segment != b"\r"
                && let Err(error) = self.write_indent()
            {
                return if written > 0 { Ok(written) } else { Err(error) };
            }
            let count = match self.write_segment(segment) {
                Ok(count) => count,
                Err(error) => return if written > 0 { Ok(written) } else { Err(error) },
            };
            written += count;
            if count < segment.len() {
                return Ok(written);
            }
            self.at_line_start = segment.ends_with(b"\n") || segment.ends_with(b"\r");
        }
        Ok(written)
    }
}
