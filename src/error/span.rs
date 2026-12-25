// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Token, quote, and column span resolution for compiler-style diagnostics.

use std::ops::ControlFlow;
use std::str::Chars;

use crate::utilities::string;

/// Diagnostic span resolution strategy for PSL syntax errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PslSpanKind {
    FirstToken,
    InvalidBlockHeader,
    InvalidEscapeSequence,
    TrimmedCode,
    UnclosedBlock,
    UnexpectedClosingBrace,
    UnterminatedString,
}

/// Event emitted while scanning quote-delimited source text in a single pass.
enum QuoteScanEvent {
    DoubleQuoteEscape {
        len: usize,
        next_byte: Option<u8>,
        start: usize,
    },
    QuoteToggle {
        offset: usize,
        opened: bool,
    },
    UnquotedByte {
        byte: u8,
        offset: usize,
    },
}

/// Computes the 1-based character column and span for a [`PslSpanKind`] on `sanitized_line`.
#[must_use]
pub(super) fn locate_psl_error_span(
    sanitized_line: &str,
    kind: PslSpanKind,
    column: Option<usize>,
) -> (usize, usize) {
    let code_slice = strip_inline_comment(sanitized_line);
    if let Some(column_number) = column {
        return locate_psl_span_at_column(sanitized_line, code_slice, kind, column_number);
    }

    match kind {
        PslSpanKind::FirstToken => highlight_first_token(code_slice),
        PslSpanKind::InvalidBlockHeader => {
            span_from_byte_offset(code_slice, find_unquoted_byte(code_slice, b'{'), 1)
        }
        PslSpanKind::InvalidEscapeSequence => find_invalid_escape_bytes(code_slice).map_or_else(
            || highlight_trimmed_code(code_slice),
            |(start, len)| byte_range_to_char_span(code_slice, start, len),
        ),
        PslSpanKind::TrimmedCode | PslSpanKind::UnclosedBlock => highlight_trimmed_code(code_slice),
        PslSpanKind::UnexpectedClosingBrace => {
            span_from_byte_offset(code_slice, find_unquoted_byte(code_slice, b'}'), 1)
        }
        PslSpanKind::UnterminatedString => find_unterminated_quote_byte(sanitized_line)
            .map_or_else(
                || highlight_trimmed_code(code_slice),
                |byte_offset| {
                    let byte_len = sanitized_line.len().saturating_sub(byte_offset).max(1);
                    byte_range_to_char_span(sanitized_line, byte_offset, byte_len)
                },
            ),
    }
}

/// Locates `token` inside `code_slice` and returns its 1-based `(col_number, span_len)`.
#[must_use]
pub(super) fn locate_token_span(
    code_slice: &str,
    token: Option<&str>,
    prefer_argument: bool,
) -> (usize, usize) {
    if let Some(target) = token
        && let Some((byte_start, byte_len)) =
            find_matching_token_bytes(code_slice, target, prefer_argument)
    {
        return byte_range_to_char_span(code_slice, byte_start, byte_len);
    }
    highlight_trimmed_code(code_slice)
}

/// Locates the `arg_index`-th token on `code_slice` when specified, falling back to [`locate_token_span`].
#[must_use]
pub(super) fn locate_token_span_at_arg(
    code_slice: &str,
    token: Option<&str>,
    prefer_argument: bool,
    arg_index: Option<usize>,
) -> (usize, usize) {
    if let Some(target_index) = arg_index
        && let Some((byte_start, byte_len)) = find_token_bytes_at_index(code_slice, target_index)
    {
        return byte_range_to_char_span(code_slice, byte_start, byte_len);
    }
    locate_token_span(code_slice, token, prefer_argument)
}

/// Strips any trailing `#` comment outside of single- or double-quoted strings.
#[must_use]
pub(super) fn strip_inline_comment(line: &str) -> &str {
    let comment_start = scan_quoted_text(line, |event| match event {
        QuoteScanEvent::UnquotedByte { byte: b'#', offset } => ControlFlow::Break(offset),
        _ => ControlFlow::Continue(()),
    });
    comment_start
        .and_then(|offset| line.get(..offset))
        .unwrap_or(line)
}

/// Converts a byte range `(byte_start, byte_len)` inside `line` into a 1-based character column and character span.
#[must_use]
fn byte_range_to_char_span(line: &str, byte_start: usize, byte_len: usize) -> (usize, usize) {
    let col_number = line
        .get(..byte_start)
        .map_or(1, |prefix| prefix.chars().count().saturating_add(1));
    let span_len = line
        .get(byte_start..byte_start.saturating_add(byte_len))
        .map_or(1, |slice| slice.chars().count().max(1));
    (col_number, span_len)
}

/// Evaluates whether a quote byte at `offset` in `bytes` can open a PSL quoted or assigned-quote string.
#[must_use]
fn can_open_psl_quote(bytes: &[u8], offset: usize) -> bool {
    if offset == 0 {
        return true;
    }
    let previous = bytes[offset - 1];
    if matches!(previous, b' ' | b'\t' | b'{' | b'}') {
        return true;
    }
    previous == b'='
        && offset >= 2
        && !matches!(bytes[offset - 2], b' ' | b'\t' | b'{' | b'}' | b'"' | b'\'')
}

/// Returns the character width (1 or 2) of a backslash escape sequence starting at 1-based `column`.
#[must_use]
fn escape_span_at_column(line: &str, column: usize) -> usize {
    line.chars()
        .skip(column.saturating_sub(1))
        .take(2)
        .count()
        .max(1)
}

/// Finds the byte offset and length of an invalid escape sequence inside a double-quoted string on `code_slice`.
#[must_use]
fn find_invalid_escape_bytes(code_slice: &str) -> Option<(usize, usize)> {
    scan_quoted_text(code_slice, |event| match event {
        QuoteScanEvent::DoubleQuoteEscape {
            len,
            next_byte: Some(next),
            start,
        } if string::unescape_psl_byte(next).is_none() => ControlFlow::Break((start, len)),
        _ => ControlFlow::Continue(()),
    })
}

/// Searches `code_slice` for a standalone token matching `target` (preferring argument tokens when `prefer_argument` is `true`).
#[must_use]
fn find_matching_token_bytes(
    code_slice: &str,
    target: &str,
    prefer_argument: bool,
) -> Option<(usize, usize)> {
    let mut first_match = None;
    let resolved = scan_code_tokens(code_slice, |index, start, end| {
        if token_matches_target(code_slice, start, end, target) {
            let span = (start, end - start);
            if !prefer_argument || index > 0 {
                return ControlFlow::Break(span);
            }
            first_match = Some(span);
        }
        ControlFlow::Continue(())
    });
    resolved.or(first_match)
}

/// Returns the `(byte_start, byte_len)` of the `target_index`-th token (`0` = directive name, `1..` = arguments) in `code_slice`.
#[must_use]
fn find_token_bytes_at_index(code_slice: &str, target_index: usize) -> Option<(usize, usize)> {
    scan_code_tokens(code_slice, |index, start, end| {
        if index == target_index {
            ControlFlow::Break((start, end - start))
        } else {
            ControlFlow::Continue(())
        }
    })
}

/// Finds the first byte offset of `target_byte` outside of single- or double-quoted strings in `code_slice`.
#[must_use]
fn find_unquoted_byte(code_slice: &str, target_byte: u8) -> Option<usize> {
    scan_quoted_text(code_slice, |event| match event {
        QuoteScanEvent::UnquotedByte { byte, offset } if byte == target_byte => {
            ControlFlow::Break(offset)
        }
        _ => ControlFlow::Continue(()),
    })
}

/// Finds the byte offset of an unclosed opening `"` or `'` quote on `line`.
#[must_use]
fn find_unterminated_quote_byte(line: &str) -> Option<usize> {
    let mut open_quote_offset = None;
    let _ = scan_quoted_text(line, |event| match event {
        QuoteScanEvent::QuoteToggle { offset, opened } => {
            open_quote_offset = opened.then_some(offset);
            ControlFlow::Continue(())
        }
        QuoteScanEvent::UnquotedByte { byte: b'#', .. } => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    });
    open_quote_offset
}

/// Computes the 1-based character column and span for the first horizontal-whitespace-delimited token on `code_slice`.
#[must_use]
fn highlight_first_token(code_slice: &str) -> (usize, usize) {
    let trimmed_start = code_slice.trim_start_matches([' ', '\t']);
    let first_token = trimmed_start
        .split([' ', '\t', '{', '}'])
        .next()
        .unwrap_or(trimmed_start);
    if first_token.is_empty() {
        return (1, 1);
    }
    let byte_start = code_slice.len() - trimmed_start.len();
    byte_range_to_char_span(code_slice, byte_start, first_token.len())
}

/// Computes the 1-based character column and span for the non-horizontal-whitespace portion of `code_slice`.
#[must_use]
fn highlight_trimmed_code(code_slice: &str) -> (usize, usize) {
    let trimmed_end = code_slice.trim_end_matches([' ', '\t']);
    let trimmed = trimmed_end.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() {
        return (1, 1);
    }
    let byte_start = trimmed_end.len() - trimmed.len();
    byte_range_to_char_span(code_slice, byte_start, trimmed.len())
}

/// Resolves a `(col_number, span_len)` diagnostic span from an explicit 1-based parser `column`.
#[must_use]
fn locate_psl_span_at_column(
    sanitized_line: &str,
    code_slice: &str,
    kind: PslSpanKind,
    column: usize,
) -> (usize, usize) {
    let effective_column = column.max(1);
    match kind {
        PslSpanKind::FirstToken | PslSpanKind::TrimmedCode => {
            token_span_at_column(code_slice, effective_column)
        }
        PslSpanKind::InvalidBlockHeader
        | PslSpanKind::UnclosedBlock
        | PslSpanKind::UnexpectedClosingBrace => (effective_column, 1),
        PslSpanKind::InvalidEscapeSequence => (
            effective_column,
            escape_span_at_column(sanitized_line, effective_column),
        ),
        PslSpanKind::UnterminatedString => {
            let total_chars = sanitized_line.chars().count();
            let span_len = total_chars.saturating_sub(effective_column - 1).max(1);
            (effective_column, span_len)
        }
    }
}

/// Advances `chars` by one PSL double-quoted character, resolving backslash escapes and sanitizing control characters.
#[must_use]
fn next_unescaped_char(chars: &mut Chars<'_>) -> Option<char> {
    let character = chars.next()?;
    if character != '\\' {
        return Some(string::sanitize_char(character));
    }
    let resolved = match chars.next() {
        Some('n' | 'r' | 't') => ' ',
        Some(escaped) => string::sanitize_char(escaped),
        None => '\\',
    };
    Some(resolved)
}

/// Evaluates whether a single- or double-quoted slice `raw_quoted` unquotes to `target`.
#[must_use]
fn quoted_value_matches(raw_quoted: &str, target: &str) -> bool {
    if let Some(inner) = raw_quoted
        .strip_prefix('\'')
        .and_then(|value| value.strip_suffix('\''))
    {
        return inner == target;
    }
    if let Some(inner) = raw_quoted
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
    {
        return if inner.contains('\\') {
            unescaped_double_quote_matches(inner, target)
        } else {
            inner == target
        };
    }
    false
}

/// Scans a bare (or assigned-quote `key="..."` / `key='...'`) token starting at `start` in `code_slice`.
#[must_use]
fn scan_bare_code_token(code_slice: &str, start: usize) -> (usize, usize) {
    let bytes = code_slice.as_bytes();
    let mut cursor = start;
    while let Some(character) = code_slice
        .get(cursor..)
        .and_then(|rest| rest.chars().next())
    {
        if character.is_whitespace()
            || character.is_control()
            || matches!(character, '{' | '}' | '#')
        {
            break;
        }
        if matches!(character, '"' | '\'') {
            if cursor > start.saturating_add(1) && bytes.get(cursor - 1) == Some(&b'=') {
                let (_, quote_end) = scan_quoted_code_token(code_slice, cursor, character as u8);
                return (start, quote_end);
            }
            break;
        }
        cursor += character.len_utf8();
    }
    (start, cursor)
}

/// Iterates bare and quoted code tokens in `code_slice` with 0-based indices until `on_token` breaks.
fn scan_code_tokens<T, F>(code_slice: &str, mut on_token: F) -> Option<T>
where
    F: FnMut(usize, usize, usize) -> ControlFlow<T>,
{
    let mut cursor = 0;
    let mut token_index = 0_usize;
    while let Some(character) = code_slice
        .get(cursor..)
        .and_then(|rest| rest.chars().next())
    {
        if character.is_whitespace() || matches!(character, '{' | '}') {
            cursor += character.len_utf8();
            continue;
        }
        let (token_start, token_end) = scan_next_code_token(code_slice, cursor);
        if token_end == token_start {
            cursor += character.len_utf8();
            continue;
        }
        if let ControlFlow::Break(value) = on_token(token_index, token_start, token_end) {
            return Some(value);
        }
        token_index += 1;
        cursor = token_end;
    }
    None
}

/// Scans a single bare or quoted token starting at `start` in `code_slice` and returns `(start, end)`.
#[must_use]
fn scan_next_code_token(code_slice: &str, start: usize) -> (usize, usize) {
    if let Some(quote @ (b'"' | b'\'')) = code_slice.as_bytes().get(start).copied() {
        return scan_quoted_code_token(code_slice, start, quote);
    }
    scan_bare_code_token(code_slice, start)
}

/// Scans a single- or double-quoted token starting at `start` with delimiter `quote` and returns `(start, end)`.
#[must_use]
fn scan_quoted_code_token(code_slice: &str, start: usize, quote: u8) -> (usize, usize) {
    let bytes = code_slice.as_bytes();
    let mut cursor = start + 1;
    while let Some(&byte) = bytes.get(cursor) {
        if quote == b'"' && byte == b'\\' {
            cursor += string::escape_sequence_byte_len(code_slice, cursor);
            continue;
        }
        if byte == quote {
            return (start, cursor + 1);
        }
        cursor += 1;
    }
    (start, bytes.len())
}

/// Scans `text` in a single pass tracking single- and double-quote state and emitting [`QuoteScanEvent`] items.
fn scan_quoted_text<T, F>(text: &str, mut on_event: F) -> Option<T>
where
    F: FnMut(QuoteScanEvent) -> ControlFlow<T>,
{
    let bytes = text.as_bytes();
    let mut in_double = false;
    let mut in_single = false;
    let mut index = 0;

    while index < bytes.len() {
        if let Some(event) =
            step_quoted_text(text, bytes, &mut index, &mut in_double, &mut in_single)
            && let ControlFlow::Break(value) = on_event(event)
        {
            return Some(value);
        }
    }
    None
}

/// Converts an optional byte offset and byte length in `code_slice` into a character span, or highlights `code_slice`.
#[must_use]
fn span_from_byte_offset(
    code_slice: &str,
    byte_offset: Option<usize>,
    byte_len: usize,
) -> (usize, usize) {
    byte_offset.map_or_else(
        || highlight_trimmed_code(code_slice),
        |byte_offset| byte_range_to_char_span(code_slice, byte_offset, byte_len),
    )
}

/// Splits an assigned-quote token (`<prefix>="<value>"` or `<prefix>='<value>'`) into `("<prefix>=", "<quoted>")` at the `=` immediately preceding the opening quote.
#[must_use]
fn split_assigned_quote(raw_token: &str) -> Option<(&str, &str)> {
    let bytes = raw_token.as_bytes();
    let quote_index = bytes
        .iter()
        .position(|&byte| matches!(byte, b'"' | b'\''))?;
    if quote_index > 1 && bytes[quote_index - 1] == b'=' {
        return Some(raw_token.split_at(quote_index));
    }
    None
}

/// Advances the quote-aware scanner by one step at `*index` and returns any significant [`QuoteScanEvent`].
fn step_quoted_text(
    text: &str,
    bytes: &[u8],
    index: &mut usize,
    in_double: &mut bool,
    in_single: &mut bool,
) -> Option<QuoteScanEvent> {
    let offset = *index;
    let byte = bytes[offset];
    if *in_double && byte == b'\\' {
        let len = string::escape_sequence_byte_len(text, offset);
        *index += len;
        return Some(QuoteScanEvent::DoubleQuoteEscape {
            len,
            next_byte: bytes.get(offset + 1).copied(),
            start: offset,
        });
    }
    *index += 1;
    if !*in_single && byte == b'"' && (*in_double || can_open_psl_quote(bytes, offset)) {
        *in_double = !*in_double;
        return Some(QuoteScanEvent::QuoteToggle {
            offset,
            opened: *in_double,
        });
    }
    if !*in_double && byte == b'\'' && (*in_single || can_open_psl_quote(bytes, offset)) {
        *in_single = !*in_single;
        return Some(QuoteScanEvent::QuoteToggle {
            offset,
            opened: *in_single,
        });
    }
    (!*in_double && !*in_single).then_some(QuoteScanEvent::UnquotedByte { byte, offset })
}

/// Evaluates whether `code_slice[start..end]` matches `target` directly, unquoted, or as an assigned `key="val"` token.
#[must_use]
fn token_matches_target(code_slice: &str, start: usize, end: usize, target: &str) -> bool {
    let Some(raw_token) = code_slice.get(start..end) else {
        return false;
    };
    if !target.is_empty() && raw_token == target {
        return true;
    }
    if quoted_value_matches(raw_token, target) {
        return true;
    }
    if let Some((raw_prefix, raw_quoted)) = split_assigned_quote(raw_token)
        && let Some(target_value) = target.strip_prefix(raw_prefix)
    {
        return quoted_value_matches(raw_quoted, target_value);
    }
    false
}

/// Computes `(column, span_len)` for the token starting at 1-based `column` within `code_slice`.
#[must_use]
fn token_span_at_column(code_slice: &str, column: usize) -> (usize, usize) {
    let Some((byte_start, first_char)) = code_slice.char_indices().nth(column.saturating_sub(1))
    else {
        return (column, 1);
    };
    if first_char.is_whitespace() || matches!(first_char, '{' | '}') {
        return (column, 1);
    }
    let (token_start, token_end) = scan_next_code_token(code_slice, byte_start);
    let span_len = code_slice
        .get(token_start..token_end)
        .map_or(1, |slice| slice.chars().count().max(1));
    (column, span_len)
}

/// Unescapes PSL backslash sequences in `inner`, sanitizes control characters, and compares the result to `target`.
#[must_use]
fn unescaped_double_quote_matches(inner: &str, target: &str) -> bool {
    if !inner.contains('\\') {
        return false;
    }
    let mut inner_chars = inner.chars();
    let mut target_chars = target.chars();
    while let Some(resolved) = next_unescaped_char(&mut inner_chars) {
        if target_chars.next() != Some(resolved) {
            return false;
        }
    }
    target_chars.next().is_none()
}

#[cfg(test)]
#[path = "span_tests.rs"]
mod tests;
