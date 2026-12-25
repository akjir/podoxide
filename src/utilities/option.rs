// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Podman CLI `option` directive validation, managed-flag filtering, and quote-aware token splitting.

use std::borrow::Cow;

use crate::utilities::string;

/// Podman resource kind governing which managed CLI flags are disallowed in `option` directives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionTarget {
    /// Container creation options (`podman create`).
    Container,
    /// Pod creation options (`podman pod create`).
    Pod,
}

/// Appends `option` directive tokens from `options` into `arguments`, splitting combined `--flag value` entries without cloning borrowed slices.
pub fn append_option_tokens<'a>(arguments: &mut Vec<Cow<'a, str>>, options: &'a [String]) {
    for option in options {
        append_single_option(arguments, option);
    }
}

/// Evaluates an `option` sequence structurally for `target`, returning the 0-based index of the first invalid, bare-positional, or managed-flag entry.
#[must_use]
pub fn find_invalid_option_index<S: AsRef<str>>(
    options: &[S],
    target: OptionTarget,
) -> Option<usize> {
    let mut expects_optional_value = false;
    for (index, raw_option) in options.iter().enumerate() {
        let option = raw_option.as_ref();
        if !is_valid_option_value(option) {
            return Some(index);
        }
        let trimmed = option.trim();
        if trimmed.starts_with('-') {
            let flag_name = extract_flag_name(trimmed);
            if is_managed_option_flag(flag_name, target) {
                return Some(index);
            }
            expects_optional_value = split_assigned_token(trimmed).is_none()
                && split_first_whitespace(trimmed).is_none();
            continue;
        }
        if !expects_optional_value {
            return Some(index);
        }
        expects_optional_value = false;
    }
    None
}

/// Evaluates whether `value` is a valid `option` directive argument with well-formed text and balanced inner quotes.
#[must_use]
pub fn is_valid_option_value(value: &str) -> bool {
    if !string::is_valid_text(value) {
        return false;
    }
    let trimmed = value.trim();
    if trimmed.starts_with('=') {
        return false;
    }
    if starts_with_quote(trimmed) {
        if let Some((inner, _, _)) = inspect_single_wrapped(trimmed) {
            return is_valid_unquoted_option_token(inner);
        }
        return has_valid_shell_quoting(trimmed);
    }
    if let Some((key, assigned)) = split_assigned_token(trimmed) {
        return is_valid_assigned_value(key, assigned);
    }
    if !trimmed.starts_with('-') {
        return has_valid_shell_quoting(trimmed);
    }
    if let Some((flag, rest)) = split_first_whitespace(trimmed) {
        return is_valid_flag_token(flag) && is_valid_option_rest(rest);
    }
    is_valid_flag_token(trimmed)
}

/// Appends `flag` and its whitespace-separated `rest` value (unquoting `'...'`, `"..."`, or `KEY='...'`) to `arguments`.
fn append_flag_and_rest<'a>(arguments: &mut Vec<Cow<'a, str>>, flag: &'a str, rest: &'a str) {
    arguments.push(Cow::Borrowed(flag));
    if let Some(unquoted) = unquote_single_wrapped(rest) {
        arguments.push(unquoted);
        return;
    }
    if let Some((key, value)) = split_assigned_token(rest) {
        arguments.push(format_assigned_token(rest, key, value));
        return;
    }
    arguments.push(Cow::Borrowed(rest));
}

/// Appends a single `option` directive token (or whitespace-split `--flag value` pair) to `arguments`.
fn append_single_option<'a>(arguments: &mut Vec<Cow<'a, str>>, option: &'a str) {
    let trimmed = option.trim();
    if let Some(unquoted) = unquote_single_wrapped(trimmed) {
        arguments.push(unquoted);
        return;
    }
    if let Some((key, value)) = split_assigned_token(trimmed) {
        arguments.push(format_assigned_token(trimmed, key, value));
        return;
    }
    if !trimmed.starts_with('-') {
        arguments.push(Cow::Borrowed(trimmed));
        return;
    }
    if let Some((flag, rest)) = split_first_whitespace(trimmed) {
        append_flag_and_rest(arguments, flag, rest);
        return;
    }
    arguments.push(Cow::Borrowed(trimmed));
}

/// Returns the leading flag token from a trimmed flag-prefixed option string (stripping any `=` or whitespace value).
#[must_use]
fn extract_flag_name(trimmed: &str) -> &str {
    if let Some((flag, _)) = split_assigned_token(trimmed) {
        return flag;
    }
    if let Some((flag, _)) = split_first_whitespace(trimmed) {
        return flag;
    }
    trimmed
}

/// Formats a `key=value` or `--flag=value` token, borrowing `raw_token` when `value` has no outer quote wrapper.
#[must_use]
fn format_assigned_token<'a>(raw_token: &'a str, key: &str, value: &str) -> Cow<'a, str> {
    let Some((inner, is_double, has_escape)) = inspect_single_wrapped(value) else {
        return Cow::Borrowed(raw_token);
    };
    let mut output = String::with_capacity(key.len().saturating_add(1).saturating_add(inner.len()));
    output.push_str(key);
    output.push('=');
    if is_double && has_escape {
        push_unescaped_double_quoted(&mut output, inner);
    } else {
        output.push_str(inner);
    }
    Cow::Owned(output)
}

/// Evaluates whether quotes in `input` are properly opened and closed (allowing `\"`/`\\` inside double quotes and intra-word apostrophes).
#[must_use]
fn has_valid_shell_quoting(input: &str) -> bool {
    let bytes = input.as_bytes();
    let mut cursor = 0;
    while let Some(&byte) = bytes.get(cursor) {
        if byte == b'\'' && is_inline_apostrophe(bytes, cursor) {
            cursor += 1;
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            let Some(next_cursor) = scan_closed_quote_segment(input, cursor, byte) else {
                return false;
            };
            cursor = next_cursor;
            continue;
        }
        cursor += 1;
    }
    true
}

/// Inspects a single outer `'...'` or `"..."` pair spanning `value` without allocating, returning `(inner, is_double, has_escape)`.
#[must_use]
fn inspect_single_wrapped(value: &str) -> Option<(&str, bool, bool)> {
    if let Some(inner) = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return (!inner.contains('\'')).then_some((inner, false, false));
    }
    if let Some(inner) = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return scan_double_wrapped(inner).map(|has_escape| (inner, true, has_escape));
    }
    None
}

/// Evaluates whether the single quote at `index` in `bytes` is an intra-word apostrophe (for example, `don't`).
#[inline]
#[must_use]
fn is_inline_apostrophe(bytes: &[u8], index: usize) -> bool {
    let Some(previous) = index
        .checked_sub(1)
        .and_then(|position| bytes.get(position))
    else {
        return false;
    };
    let Some(next) = bytes.get(index + 1) else {
        return false;
    };
    previous.is_ascii_alphanumeric() && next.is_ascii_alphanumeric()
}

/// Evaluates whether `flag` collides with a Podoxide-managed Podman flag for `target` (including bundled boolean short flags).
#[must_use]
fn is_managed_option_flag(flag: &str, target: OptionTarget) -> bool {
    let is_short = !flag.starts_with("--");
    match target {
        OptionTarget::Container => {
            matches!(
                flag,
                "--name" | "--pod" | "--replace" | "--restart" | "--volume"
            ) || (is_short
                && flag.strip_prefix('-').is_some_and(|rest| {
                    rest.trim_start_matches(['i', 't', 'q', 'P'])
                        .starts_with('v')
                }))
        }
        OptionTarget::Pod => {
            matches!(flag, "--name" | "--publish" | "--replace")
                || (is_short
                    && flag
                        .strip_prefix('-')
                        .is_some_and(|rest| rest.trim_start_matches('q').starts_with(['n', 'p'])))
        }
    }
}

/// Evaluates whether the value side of a `key=value` or `--flag=value` option token is well-formed without allocating.
#[must_use]
fn is_valid_assigned_value(key: &str, assigned: &str) -> bool {
    let is_flag = key.starts_with('-');
    if assigned.is_empty() {
        return !is_flag;
    }
    if let Some((inner, _, _)) = inspect_single_wrapped(assigned) {
        return !is_flag || string::is_valid_text(inner);
    }
    has_valid_shell_quoting(assigned) && (!is_flag || string::is_valid_text(assigned))
}

/// Evaluates whether `flag` is a non-empty CLI flag token other than bare `-` or `--`.
#[must_use]
fn is_valid_flag_token(flag: &str) -> bool {
    flag.starts_with('-') && flag != "-" && flag != "--" && !flag.contains(['=', '"', '\''])
}

/// Evaluates whether the trailing value portion of a whitespace-separated `--flag <rest>` option is a valid single value.
#[must_use]
fn is_valid_option_rest(rest: &str) -> bool {
    if rest.starts_with(['=', '-']) {
        return false;
    }
    if starts_with_quote(rest) {
        return inspect_single_wrapped(rest).is_some_and(|(inner, _, _)| {
            string::is_valid_text(inner) && !inner.trim().starts_with(['=', '-'])
        });
    }
    if let Some((_, assigned)) = split_assigned_token(rest) {
        if starts_with_quote(assigned) {
            return inspect_single_wrapped(assigned).is_some();
        }
        return !assigned.contains(char::is_whitespace) && has_valid_shell_quoting(assigned);
    }
    !rest.contains(char::is_whitespace) && has_valid_shell_quoting(rest)
}

/// Evaluates whether the unquoted payload of a single-wrapped option token rejects leading flags and `=` delimiters.
#[must_use]
fn is_valid_unquoted_option_token(token: &str) -> bool {
    if !string::is_valid_text(token) {
        return false;
    }
    !token.trim().starts_with(['=', '-'])
}

/// Appends `inner` into `output`, unescaping `\"` and `\\` sequences inside a validated double-quoted option payload.
fn push_unescaped_double_quoted(output: &mut String, inner: &str) {
    let mut chars = inner.chars();
    while let Some(character) = chars.next() {
        if character == '\\'
            && let Some(next) = chars.next()
        {
            if next == '"' || next == '\\' {
                output.push(next);
            } else {
                output.push('\\');
                output.push(next);
            }
            continue;
        }
        output.push(character);
    }
}

/// Scans a single- or double-quoted segment starting at `start` in `input` and returns the byte offset after the closing quote.
#[must_use]
fn scan_closed_quote_segment(input: &str, start: usize, quote: u8) -> Option<usize> {
    let bytes = input.as_bytes();
    let opens_cleanly =
        start == 0 || bytes[start - 1].is_ascii_whitespace() || bytes[start - 1] == b'=';
    if !opens_cleanly {
        return None;
    }
    let mut cursor = start + 1;
    while let Some(&byte) = bytes.get(cursor) {
        if quote == b'"' && byte == b'\\' {
            if cursor + 1 >= bytes.len() {
                return None;
            }
            cursor += string::escape_sequence_byte_len(input, cursor);
            continue;
        }
        if byte == quote {
            let after = cursor + 1;
            return bytes
                .get(after)
                .is_none_or(u8::is_ascii_whitespace)
                .then_some(after);
        }
        cursor += 1;
    }
    None
}

/// Validates the interior `inner` of a double-quoted option token without allocating, returning `Some(has_escape)`.
#[must_use]
fn scan_double_wrapped(inner: &str) -> Option<bool> {
    let bytes = inner.as_bytes();
    let mut cursor = 0;
    let mut has_escape = false;
    while let Some(&byte) = bytes.get(cursor) {
        if byte == b'\\' {
            let &next = bytes.get(cursor + 1)?;
            if next == b'"' || next == b'\\' {
                has_escape = true;
            }
            cursor += string::escape_sequence_byte_len(inner, cursor);
            continue;
        }
        if byte == b'"' {
            return None;
        }
        cursor += 1;
    }
    Some(has_escape)
}

/// Splits `input` at the first `=` when the key or flag prefix is non-empty and free of whitespace and quotes.
#[must_use]
fn split_assigned_token(input: &str) -> Option<(&str, &str)> {
    let (key, value) = input.split_once('=')?;
    if key.is_empty()
        || key == "-"
        || key == "--"
        || key.contains(char::is_whitespace)
        || key.contains(['"', '\''])
    {
        return None;
    }
    Some((key, value))
}

/// Splits `input` at the first whitespace character into `(head, trimmed_tail)`.
#[must_use]
fn split_first_whitespace(input: &str) -> Option<(&str, &str)> {
    let (head, tail) = input.split_once(char::is_whitespace)?;
    Some((head, tail.trim_start()))
}

/// Evaluates whether `value` begins with an ASCII single or double quote (`'` or `"`).
#[inline]
#[must_use]
const fn starts_with_quote(value: &str) -> bool {
    matches!(value.as_bytes().first(), Some(b'\'' | b'"'))
}

/// Strips a single outer `'...'` or `"..."` pair spanning the entire `value`, unescaping `\"`/`\\` inside double quotes.
#[must_use]
fn unquote_single_wrapped(value: &str) -> Option<Cow<'_, str>> {
    let (inner, is_double, has_escape) = inspect_single_wrapped(value)?;
    if is_double && has_escape {
        let mut unescaped = String::with_capacity(inner.len());
        push_unescaped_double_quoted(&mut unescaped, inner);
        return Some(Cow::Owned(unescaped));
    }
    Some(Cow::Borrowed(inner))
}

#[cfg(test)]
#[path = "option_tests.rs"]
mod tests;
