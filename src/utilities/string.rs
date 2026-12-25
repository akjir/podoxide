// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Zero-copy UTF-8 string clamping, character sanitization, identifier validation, and ASCII parsing helpers.

/// Maximum byte length stored or formatted for an offending CLI argument, PSL token, or line snippet.
pub const MAX_ERROR_TOKEN_BYTES: usize = 256;

/// Returns the terminal column display width (`0`, `1`, or `2`) of `character`.
#[inline]
#[must_use]
pub const fn char_display_width(character: char) -> usize {
    if character.is_ascii() {
        return if character.is_ascii_control() { 0 } else { 1 };
    }
    if is_zero_width_display_char(character) {
        return 0;
    }
    if is_wide_display_char(character) {
        return 2;
    }
    1
}

/// Truncates `input` at the largest valid UTF-8 character boundary not exceeding `max_bytes`.
#[must_use]
pub fn clamp_utf8_prefix(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut boundary = max_bytes;
    while boundary > 0 && !input.is_char_boundary(boundary) {
        boundary -= 1;
    }
    &input[..boundary]
}

/// Evaluates whether `value` contains any control, line-separator, or Unicode bidirectional formatting character.
#[must_use]
pub fn contains_control_or_bidi(value: &str) -> bool {
    value.chars().any(|character| {
        character.is_control()
            || matches!(character, '\u{2028}' | '\u{2029}')
            || is_bidi_control(character)
    })
}

/// Evaluates whether `value` contains any whitespace, control, or bidirectional formatting character.
#[must_use]
pub fn contains_control_or_whitespace(value: &str) -> bool {
    value.chars().any(|character| {
        character.is_whitespace() || character.is_control() || is_bidi_control(character)
    })
}

/// Returns the byte length of the `\<char>` escape sequence starting at `backslash_index` in `text`.
#[must_use]
pub fn escape_sequence_byte_len(text: &str, backslash_index: usize) -> usize {
    backslash_index
        .checked_add(1)
        .and_then(|next| text.get(next..))
        .and_then(|rest| rest.chars().next())
        .map_or(1, |character| 1 + character.len_utf8())
}

/// Evaluates whether `character` is a Unicode bidirectional formatting control character.
#[inline]
#[must_use]
pub const fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Evaluates whether `value` is empty or represents an explicit empty quote pair (`""` or `''`).
#[inline]
#[must_use]
pub fn is_empty_value_literal(value: &str) -> bool {
    value.is_empty() || value == "\"\"" || value == "''"
}

/// Evaluates whether `byte` is a valid continuation byte in an ASCII identifier (`[A-Za-z0-9_-]`).
#[inline]
#[must_use]
pub const fn is_identifier_continue(byte: u8) -> bool {
    is_identifier_start(byte) || byte.is_ascii_digit() || byte == b'-'
}

/// Evaluates whether `byte` is a valid leading byte in an ASCII identifier (`[A-Za-z_]`).
#[inline]
#[must_use]
pub const fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

/// Evaluates whether `byte` can appear unquoted in a formatted shell command token (`[A-Za-z0-9_\-./:=@]`).
#[inline]
#[must_use]
pub const fn is_safe_shell_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/' | b':' | b'=' | b'@')
}

/// Evaluates whether `suffix` is a valid relative container suffix after `*` (`[a-z0-9_][a-z0-9_.-]*` without `..`).
#[must_use]
pub fn is_valid_container_suffix(suffix: &str) -> bool {
    let Some((&first, rest)) = suffix.as_bytes().split_first() else {
        return false;
    };
    let valid_first = first.is_ascii_lowercase() || first.is_ascii_digit() || first == b'_';
    valid_first && is_valid_pod_name_rest(rest) && !suffix.contains("..")
}

/// Evaluates whether `target` is a valid `@<group>` reference or recipe stem identifier.
#[must_use]
pub fn is_valid_group_target(target: &str) -> bool {
    if let Some(group_name) = target.strip_prefix('@') {
        return is_valid_identifier(group_name);
    }
    is_valid_recipe_identifier(target)
}

/// Evaluates whether `identifier` is a valid PSL or group identifier (`[A-Za-z_][A-Za-z0-9_-]*`).
#[must_use]
pub fn is_valid_identifier(identifier: &str) -> bool {
    let Some((&first, rest)) = identifier.as_bytes().split_first() else {
        return false;
    };
    is_identifier_start(first) && rest.iter().copied().all(is_identifier_continue)
}

/// Evaluates whether `value` is a valid `--tail` argument (non-negative ASCII integer or `"all"` case-insensitively).
#[must_use]
pub fn is_valid_log_tail(value: &str) -> bool {
    parse_ascii_u32(value).is_some() || value.eq_ignore_ascii_case("all")
}

/// Evaluates whether `value` is a valid `--since` or `--until` duration or timestamp without control characters or a leading dash.
#[must_use]
pub fn is_valid_log_time(value: &str) -> bool {
    is_valid_text(value) && !value.trim_start().starts_with('-')
}

/// Evaluates whether `name` is a valid normalized pod or container name (`[a-z0-9][a-z0-9_.-]*` without `..`).
#[must_use]
pub fn is_valid_pod_or_container_name(name: &str) -> bool {
    let Some((&first, rest)) = name.as_bytes().split_first() else {
        return false;
    };
    let valid_first = first.is_ascii_lowercase() || first.is_ascii_digit();
    valid_first && is_valid_pod_name_rest(rest) && !name.contains("..")
}

/// Evaluates whether `identifier` is a valid recipe identifier (`[A-Za-z0-9_][A-Za-z0-9_-]*`).
#[must_use]
pub fn is_valid_recipe_identifier(identifier: &str) -> bool {
    let Some((&first, rest)) = identifier.as_bytes().split_first() else {
        return false;
    };
    (first.is_ascii_alphanumeric() || first == b'_')
        && rest.iter().copied().all(is_identifier_continue)
}

/// Evaluates whether `segment` is a safe, non-empty CLI target component without path separators, leading dashes, `@`, or control/whitespace characters.
#[must_use]
pub fn is_valid_target_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.starts_with('-')
        && !segment.starts_with('@')
        && !segment.contains('/')
        && !contains_control_or_whitespace(segment)
}

/// Evaluates whether `value` contains at least one non-whitespace character and is free of control and Unicode BiDi characters.
#[must_use]
pub fn is_valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !contains_control_or_bidi(value)
}

/// Evaluates whether `value` is a non-empty single token without leading hyphens, whitespace, or control characters.
#[must_use]
pub fn is_valid_token(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('-') && !contains_control_or_whitespace(value)
}

/// Evaluates whether `name` is a valid unmanaged Podman container name (`[A-Za-z0-9][A-Za-z0-9_.-]*` without `..`).
#[must_use]
pub fn is_valid_unmanaged_container_name(name: &str) -> bool {
    let Some((&first, rest)) = name.as_bytes().split_first() else {
        return false;
    };
    first.is_ascii_alphanumeric() && is_valid_unmanaged_name_rest(rest) && !name.contains("..")
}

/// Normalizes `input` by trimming whitespace, lowercasing characters, and collapsing internal whitespace runs into `'_'`.
#[must_use]
pub fn normalize_name(input: &str) -> String {
    let trimmed = input.trim();
    let mut normalized = String::with_capacity(trimmed.len());
    let mut in_whitespace = false;
    for character in trimmed.chars() {
        append_normalized_char(&mut normalized, character, &mut in_whitespace);
    }
    normalized
}

/// Parses a non-empty ASCII decimal digit slice into a `u32`, rejecting signs and non-digits.
#[must_use]
pub fn parse_ascii_u32(segment: &str) -> Option<u32> {
    if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    segment.parse::<u32>().ok()
}

/// Parses `value` as a decimal TCP/UDP port number in `1..=65535`.
#[must_use]
pub fn parse_valid_port(value: &str) -> Option<u16> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u16>().ok().filter(|&port| port > 0)
}

/// Appends shell-escaped `value` directly into `output` without allocating an intermediate `String`.
pub fn push_escaped_shell(output: &mut String, value: &str) {
    if value.is_empty() {
        output.push_str("''");
        return;
    }
    if value.bytes().all(is_safe_shell_byte) {
        output.push_str(value);
        return;
    }
    output.push('\'');
    for character in value.chars() {
        if character == '\'' {
            output.push_str("'\\''");
        } else {
            output.push(character);
        }
    }
    output.push('\'');
}

/// Clamps `input` to `max_bytes`, appends sanitized characters into `output`, and returns the total terminal display width.
#[must_use]
pub fn push_sanitized_display(output: &mut String, input: &str, max_bytes: usize) -> usize {
    let clamped = clamp_utf8_prefix(input, max_bytes);
    if clamped.bytes().all(is_printable_ascii_byte) {
        output.push_str(clamped);
        return clamped.len();
    }
    let mut display_width = 0usize;
    for character in clamped.chars() {
        let sanitized = sanitize_char(character);
        output.push(sanitized);
        display_width = display_width.saturating_add(char_display_width(sanitized));
    }
    display_width
}

/// Clamps `input` to `max_bytes` and appends characters sanitized with [`sanitize_char`] into `output`.
pub fn push_sanitized_str(output: &mut String, input: &str, max_bytes: usize) {
    let clamped = clamp_utf8_prefix(input, max_bytes);
    if clamped.bytes().all(is_printable_ascii_byte) {
        output.push_str(clamped);
        return;
    }
    for character in clamped.chars() {
        output.push(sanitize_char(character));
    }
}

/// Replaces control characters, Unicode line/paragraph separators, and bidirectional formatting characters with an ASCII space.
#[inline]
#[must_use]
pub const fn sanitize_char(character: char) -> char {
    if matches!(
        character,
        '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}' | '\u{2028}' | '\u{2029}'
    ) || is_bidi_control(character)
    {
        return ' ';
    }
    character
}

/// Clamps `input` to `max_bytes` on a UTF-8 character boundary and replaces control and bidirectional characters with ASCII spaces.
#[must_use]
pub fn sanitize_text(input: &str, max_bytes: usize) -> String {
    let clamped = clamp_utf8_prefix(input, max_bytes);
    let mut sanitized = String::with_capacity(clamped.len());
    push_sanitized_str(&mut sanitized, clamped, clamped.len());
    sanitized
}

/// Computes the terminal column display width of `input` clamped to `max_bytes` after applying [`sanitize_char`].
#[must_use]
pub fn sanitized_display_width(input: &str, max_bytes: usize) -> usize {
    let clamped = clamp_utf8_prefix(input, max_bytes);
    if clamped.bytes().all(is_printable_ascii_byte) {
        return clamped.len();
    }
    clamped.chars().fold(0usize, |width, character| {
        width.saturating_add(char_display_width(sanitize_char(character)))
    })
}

/// Maps an escaped byte following `\` inside a double-quoted PSL string to its decoded character.
#[inline]
#[must_use]
pub const fn unescape_psl_byte(byte: u8) -> Option<char> {
    match byte {
        b'"' => Some('"'),
        b'\\' => Some('\\'),
        b'n' => Some('\n'),
        b'r' => Some('\r'),
        b't' => Some('\t'),
        _ => None,
    }
}

/// Appends `character` (lowercased, or collapsed to `'_'` on whitespace transitions) to `normalized`.
fn append_normalized_char(normalized: &mut String, character: char, in_whitespace: &mut bool) {
    if character.is_whitespace() {
        if !*in_whitespace {
            normalized.push('_');
            *in_whitespace = true;
        }
        return;
    }
    *in_whitespace = false;
    for lower in character.to_lowercase() {
        normalized.push(lower);
    }
}

/// Evaluates whether `byte` is printable ASCII (`0x20..=0x7E`), requiring neither sanitization nor multi-column width lookup.
#[inline]
#[must_use]
const fn is_printable_ascii_byte(byte: u8) -> bool {
    matches!(byte, 0x20..=0x7E)
}

/// Evaluates whether every trailing byte of a pod or container name matches `[a-z0-9_.-]`.
#[must_use]
fn is_valid_pod_name_rest(rest: &[u8]) -> bool {
    rest.iter().copied().all(|byte| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || byte == b'_'
            || byte == b'-'
            || byte == b'.'
    })
}

/// Evaluates whether every trailing byte of an unmanaged container name matches `[A-Za-z0-9_.-]`.
#[must_use]
fn is_valid_unmanaged_name_rest(rest: &[u8]) -> bool {
    rest.iter()
        .copied()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte == b'.')
}

/// Evaluates whether a non-ASCII `character` occupies two terminal columns (East Asian Wide/Fullwidth and common emoji blocks).
#[inline]
#[must_use]
const fn is_wide_display_char(character: char) -> bool {
    matches!(
        character as u32,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F9FF
            | 0x1FA00..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

/// Evaluates whether a non-ASCII `character` occupies zero terminal columns (combining marks, joiners, variation selectors, and C1/format controls).
#[inline]
#[must_use]
const fn is_zero_width_display_char(character: char) -> bool {
    matches!(
        character as u32,
        0x0080..=0x009F
            | 0x00AD
            | 0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200D
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0xE0100..=0xE01EF
    )
}

#[cfg(test)]
mod tests {
    use super::{
        char_display_width, clamp_utf8_prefix, contains_control_or_bidi,
        contains_control_or_whitespace, escape_sequence_byte_len, is_bidi_control,
        is_empty_value_literal, is_identifier_continue, is_identifier_start, is_safe_shell_byte,
        is_valid_container_suffix, is_valid_group_target, is_valid_identifier, is_valid_log_tail,
        is_valid_log_time, is_valid_pod_or_container_name, is_valid_recipe_identifier,
        is_valid_target_segment, is_valid_text, is_valid_token, is_valid_unmanaged_container_name,
        normalize_name, parse_ascii_u32, parse_valid_port, push_escaped_shell,
        push_sanitized_display, push_sanitized_str, sanitize_char, sanitize_text,
        sanitized_display_width, unescape_psl_byte,
    };

    #[test]
    fn clamp_utf8_prefix_respects_character_boundaries() {
        assert_eq!(clamp_utf8_prefix("hello", 10), "hello");
        assert_eq!(clamp_utf8_prefix("hello", 5), "hello");
        assert_eq!(clamp_utf8_prefix("hello", 3), "hel");
        assert_eq!(clamp_utf8_prefix("hello", 0), "");

        let multi_byte = "aäö";
        assert_eq!(clamp_utf8_prefix(multi_byte, 1), "a");
        assert_eq!(clamp_utf8_prefix(multi_byte, 2), "a");
        assert_eq!(clamp_utf8_prefix(multi_byte, 3), "aä");
        assert_eq!(clamp_utf8_prefix(multi_byte, 4), "aä");
        assert_eq!(clamp_utf8_prefix(multi_byte, 5), "aäö");
        assert_eq!(clamp_utf8_prefix("ä", 1), "");
    }

    #[test]
    fn control_whitespace_bidi_and_sanitization_checks() {
        assert!(!contains_control_or_bidi("example app"));
        assert!(contains_control_or_bidi("example\napp"));
        assert!(contains_control_or_bidi("example\u{202E}app"));
        assert!(contains_control_or_bidi("example\u{2028}app"));
        assert!(contains_control_or_bidi("example\u{2029}app"));

        assert!(!contains_control_or_whitespace("example-app_1"));
        assert!(contains_control_or_whitespace("example app"));
        assert!(contains_control_or_whitespace("example\tapp"));
        assert!(contains_control_or_whitespace("example\napp"));
        assert!(contains_control_or_whitespace("example\0app"));
        assert!(contains_control_or_whitespace("example\u{202E}app"));
        assert!(contains_control_or_whitespace("example\u{2066}app"));

        assert!(is_bidi_control('\u{202E}'));
        assert!(is_bidi_control('\u{2066}'));
        assert!(!is_bidi_control('a'));

        assert_eq!(sanitize_char('A'), 'A');
        assert_eq!(sanitize_char('\n'), ' ');
        assert_eq!(sanitize_char('\x1b'), ' ');
        assert_eq!(sanitize_char('\u{202E}'), ' ');
        assert_eq!(sanitize_char('\u{2028}'), ' ');
        assert_eq!(sanitize_char('\u{2029}'), ' ');
        assert_eq!(sanitize_text("ok\nbad\u{202E}end", 6), "ok bad");
        assert_eq!(sanitize_text("ok\u{2028}bad\u{2029}x", 32), "ok bad x");

        assert!(is_empty_value_literal(""));
        assert!(is_empty_value_literal("\"\""));
        assert!(is_empty_value_literal("''"));
        assert!(!is_empty_value_literal("a"));
        assert!(!is_empty_value_literal("\"'\""));

        assert!(is_safe_shell_byte(b'a'));
        assert!(is_safe_shell_byte(b'@'));
        assert!(!is_safe_shell_byte(b' '));
        assert!(!is_safe_shell_byte(b'\''));
        for (raw, expected) in [
            ("", "''"),
            ("registry.io/alpine:latest", "registry.io/alpine:latest"),
            ("O'Hara", "'O'\\''Hara'"),
            ("Hancock 2", "'Hancock 2'"),
            ("echo 'hello world'", "'echo '\\''hello world'\\'''"),
        ] {
            let mut escaped = String::new();
            push_escaped_shell(&mut escaped, raw);
            assert_eq!(escaped, expected);
        }

        assert!(is_valid_text("Example Web Stack"));
        assert!(!is_valid_text(""));
        assert!(!is_valid_text("   "));
        assert!(!is_valid_text("bad\ntext"));
        assert!(!is_valid_text("bad\u{202E}text"));

        assert!(is_valid_token("docker.io/alpine:latest"));
        assert!(!is_valid_token(""));
        assert!(!is_valid_token("-flag"));
        assert!(!is_valid_token("two tokens"));
        assert!(!is_valid_token("bad\ntoken"));

        assert!(is_valid_log_tail("0"));
        assert!(is_valid_log_tail("25"));
        assert!(is_valid_log_tail("all"));
        assert!(is_valid_log_tail("ALL"));
        assert!(is_valid_log_tail("All"));
        assert!(!is_valid_log_tail(""));
        assert!(!is_valid_log_tail("-10"));
        assert!(!is_valid_log_tail("abc"));
        assert!(!is_valid_log_tail("10\n"));

        assert!(is_valid_log_time("1h"));
        assert!(is_valid_log_time("2026-01-01 12:00:00"));
        assert!(!is_valid_log_time(""));
        assert!(!is_valid_log_time("   "));
        assert!(!is_valid_log_time("-1h"));
        assert!(!is_valid_log_time(" -f"));
        assert!(!is_valid_log_time("1h\n"));
    }

    #[test]
    fn identifier_and_ascii_u32_validation() {
        assert!(is_identifier_start(b'a'));
        assert!(is_identifier_start(b'Z'));
        assert!(is_identifier_start(b'_'));
        assert!(!is_identifier_start(b'0'));
        assert!(!is_identifier_start(b'-'));

        assert!(is_identifier_continue(b'a'));
        assert!(is_identifier_continue(b'9'));
        assert!(is_identifier_continue(b'_'));
        assert!(is_identifier_continue(b'-'));
        assert!(!is_identifier_continue(b'.'));

        assert!(is_valid_identifier("backend_1-prod"));
        assert!(is_valid_identifier("_private"));
        assert!(!is_valid_identifier(""));
        assert!(!is_valid_identifier("1backend"));
        assert!(!is_valid_identifier("-backend"));
        assert!(!is_valid_identifier("back.end"));

        assert!(is_valid_recipe_identifier("10-database"));
        assert!(is_valid_recipe_identifier("example-app_1"));
        assert!(!is_valid_recipe_identifier(""));
        assert!(!is_valid_recipe_identifier("-bad"));
        assert!(!is_valid_recipe_identifier("bad.pod"));

        assert!(is_valid_group_target("@backend_1"));
        assert!(is_valid_group_target("10-database"));
        assert!(!is_valid_group_target("@1backend"));
        assert!(!is_valid_group_target("@"));
        assert!(!is_valid_group_target("bad.pod"));

        assert!(is_valid_target_segment("example-app"));
        assert!(is_valid_target_segment("*db"));
        assert!(!is_valid_target_segment(""));
        assert!(!is_valid_target_segment("."));
        assert!(!is_valid_target_segment(".."));
        assert!(!is_valid_target_segment("-flag"));
        assert!(!is_valid_target_segment("@group"));
        assert!(!is_valid_target_segment("a/b"));
        assert!(!is_valid_target_segment("a b"));

        assert_eq!(parse_ascii_u32("0"), Some(0));
        assert_eq!(parse_ascii_u32("580"), Some(580));
        assert_eq!(parse_ascii_u32(""), None);
        assert_eq!(parse_ascii_u32("+5"), None);
        assert_eq!(parse_ascii_u32("-5"), None);
        assert_eq!(parse_ascii_u32("5a"), None);
        assert_eq!(parse_ascii_u32("999999999999999999999"), None);

        assert_eq!(parse_valid_port("1"), Some(1));
        assert_eq!(parse_valid_port("8080"), Some(8080));
        assert_eq!(parse_valid_port("65535"), Some(65535));
        assert_eq!(parse_valid_port("0"), None);
        assert_eq!(parse_valid_port("65536"), None);
        assert_eq!(parse_valid_port(""), None);
        assert_eq!(parse_valid_port("+80"), None);
        assert_eq!(parse_valid_port("80a"), None);

        assert_eq!(normalize_name("      si  po"), "si_po");
        assert_eq!(normalize_name(" supR App  "), "supr_app");
        assert_eq!(normalize_name("  *DB\t\tServer "), "*db_server");
        assert_eq!(normalize_name(""), "");
        assert_eq!(normalize_name("   "), "");

        assert!(is_valid_pod_or_container_name("example-stack_1.0"));
        assert!(is_valid_pod_or_container_name("10_db"));
        assert!(!is_valid_pod_or_container_name("_internal"));
        assert!(!is_valid_pod_or_container_name(""));
        assert!(!is_valid_pod_or_container_name("-flag"));
        assert!(!is_valid_pod_or_container_name(".hidden"));
        assert!(!is_valid_pod_or_container_name("*db"));
        assert!(!is_valid_pod_or_container_name("Upper"));
        assert!(!is_valid_pod_or_container_name("a..b"));
        assert!(!is_valid_pod_or_container_name("a/b"));
        assert!(!is_valid_pod_or_container_name("a:b"));

        assert!(is_valid_unmanaged_container_name("MyApp_1"));
        assert!(is_valid_unmanaged_container_name("Upper_Case.2-beta"));
        assert!(is_valid_unmanaged_container_name("10_DB"));
        assert!(!is_valid_unmanaged_container_name(""));
        assert!(!is_valid_unmanaged_container_name("_leading"));
        assert!(!is_valid_unmanaged_container_name("-flag"));
        assert!(!is_valid_unmanaged_container_name(".hidden"));
        assert!(!is_valid_unmanaged_container_name("My..App"));
        assert!(!is_valid_unmanaged_container_name("My/App"));
        assert!(!is_valid_unmanaged_container_name("My App"));

        assert!(is_valid_container_suffix("db"));
        assert!(is_valid_container_suffix("_db"));
        assert!(is_valid_container_suffix("1_app.0"));
        assert!(!is_valid_container_suffix(""));
        assert!(!is_valid_container_suffix("-bad"));
        assert!(!is_valid_container_suffix(".bad"));
        assert!(!is_valid_container_suffix("a..b"));
    }

    #[test]
    fn display_width_push_helpers_and_psl_escapes_handle_unicode_and_bounds() {
        assert_eq!(char_display_width('a'), 1);
        assert_eq!(char_display_width('\n'), 0);
        assert_eq!(char_display_width('\u{0301}'), 0);
        assert_eq!(char_display_width('中'), 2);
        assert_eq!(char_display_width('\u{1F600}'), 2);

        assert_eq!(sanitized_display_width("abc", 10), 3);
        assert_eq!(sanitized_display_width("a\n中", 10), 4);
        assert_eq!(sanitized_display_width("e\u{0301}", 10), 1);

        let mut display_buffer = String::new();
        let width = push_sanitized_display(&mut display_buffer, "hi\u{202E}中", 16);
        assert_eq!(display_buffer, "hi 中");
        assert_eq!(width, 5);

        let mut plain_buffer = String::new();
        push_sanitized_str(&mut plain_buffer, "ab\ncd", 4);
        assert_eq!(plain_buffer, "ab c");

        let mut shell_buffer = String::new();
        push_escaped_shell(&mut shell_buffer, "O'Hara");
        assert_eq!(shell_buffer, "'O'\\''Hara'");

        assert_eq!(escape_sequence_byte_len("\\n", 0), 2);
        assert_eq!(escape_sequence_byte_len("\\é", 0), 3);
        assert_eq!(escape_sequence_byte_len("\\", 0), 1);

        assert_eq!(unescape_psl_byte(b'"'), Some('"'));
        assert_eq!(unescape_psl_byte(b'\\'), Some('\\'));
        assert_eq!(unescape_psl_byte(b'n'), Some('\n'));
        assert_eq!(unescape_psl_byte(b'r'), Some('\r'));
        assert_eq!(unescape_psl_byte(b't'), Some('\t'));
        assert_eq!(unescape_psl_byte(b'x'), None);
    }
}
