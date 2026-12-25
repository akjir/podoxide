// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Command-line formatting, byte size formatting, human-readable size parsing, and table column alignment helpers.

use std::iter;

use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::string;

/// Default target column for status alignment in formatted output lines.
pub const DEFAULT_TARGET_COLUMN: usize = 44;
/// Maximum byte length bound for formatted command and status alignment lines.
pub const MAX_FORMATTED_LINE_BYTES: usize = 4096;

const BYTES_PER_GB: u64 = 1_000_000_000;
const BYTES_PER_GIB: u64 = 1_073_741_824;
const BYTES_PER_KB: u64 = 1_000;
const BYTES_PER_KIB: u64 = 1_024;
const BYTES_PER_MB: u64 = 1_000_000;
const BYTES_PER_MIB: u64 = 1_048_576;
const BYTES_PER_PB: u64 = 1_000_000_000_000_000;
const BYTES_PER_PIB: u64 = 1_125_899_906_842_624;
const BYTES_PER_TB: u64 = 1_000_000_000_000;
const BYTES_PER_TIB: u64 = 1_099_511_627_776;
const ESTIMATED_ARG_BYTES: usize = 12;
const MAX_FRACTIONAL_DIGITS: usize = 18;
const MAX_SIZE_STRING_BYTES: usize = 64;
const PARSE_UNITS: &[(&str, u64)] = &[
    ("", 1),
    ("b", 1),
    ("byte", 1),
    ("bytes", 1),
    ("kb", BYTES_PER_KB),
    ("kib", BYTES_PER_KIB),
    ("mb", BYTES_PER_MB),
    ("mib", BYTES_PER_MIB),
    ("gb", BYTES_PER_GB),
    ("gib", BYTES_PER_GIB),
    ("tb", BYTES_PER_TB),
    ("tib", BYTES_PER_TIB),
    ("pb", BYTES_PER_PB),
    ("pib", BYTES_PER_PIB),
];
const QUOTED_ITEM_BYTES_ESTIMATE: usize = 16;
const SIZE_UNITS: &[(u64, &str)] = &[
    (BYTES_PER_KB, "kB"),
    (BYTES_PER_MB, "MB"),
    (BYTES_PER_GB, "GB"),
    (BYTES_PER_TB, "TB"),
    (BYTES_PER_PB, "PB"),
];

/// Formats a byte count into a human-readable decimal size string (`B`, `kB`, `MB`, `GB`, `TB`, or `PB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes < BYTES_PER_KB {
        return format!("{bytes} B");
    }
    for &(scale, label) in SIZE_UNITS {
        let tenths = ((bytes as f64 / scale as f64) * 10.0).round() as u64;
        if tenths < 10_000 || scale == BYTES_PER_PB {
            let whole = tenths / 10;
            let fraction = tenths % 10;
            return format!("{whole}.{fraction} {label}");
        }
    }
    format!("{bytes} B")
}

/// Formats `program` and `arguments` into a single shell-escaped command string.
#[must_use]
pub fn format_command<S: AsRef<str>>(program: &str, arguments: &[S]) -> String {
    let capacity = arguments
        .len()
        .saturating_mul(ESTIMATED_ARG_BYTES)
        .saturating_add(program.len().saturating_add(2))
        .min(MAX_FORMATTED_LINE_BYTES);
    let mut formatted = String::with_capacity(capacity);
    push_escaped_shell_program(&mut formatted, program);
    for argument in arguments {
        formatted.push(' ');
        string::push_escaped_shell(&mut formatted, argument.as_ref());
    }
    formatted
}

/// Formats a 1-based list index right-aligned to the digit width of `total_count` (for example, `"  1)"` when `total_count == 100`).
#[must_use]
pub fn format_index_prefix(index: usize, total_count: usize) -> String {
    let width = total_count.checked_ilog10().unwrap_or(0) as usize + 1;
    format!("{index:>width$})")
}

/// Formats `line` padded up to `target_column` (minimum 1 space) and appends `status`, reserving space within `MAX_FORMATTED_LINE_BYTES` so `status` is never truncated off.
#[must_use]
pub fn format_line(line: &str, status: &str, target_column: usize) -> String {
    let reserved = status.len().saturating_add(1);
    let max_left_bytes = MAX_FORMATTED_LINE_BYTES.saturating_sub(reserved);
    let clamped_left = string::clamp_utf8_prefix(line, max_left_bytes);
    let visible = clamped_left.chars().count();
    let max_padding = max_left_bytes
        .saturating_sub(clamped_left.len())
        .saturating_add(1);
    let desired_padding = target_column
        .min(MAX_FORMATTED_LINE_BYTES)
        .saturating_sub(visible)
        .max(1);
    let padding = desired_padding.min(max_padding.max(1));
    let capacity = clamped_left
        .len()
        .saturating_add(padding)
        .saturating_add(status.len())
        .min(MAX_FORMATTED_LINE_BYTES);
    let mut formatted = String::with_capacity(capacity);
    formatted.push_str(clamped_left);
    formatted.extend(iter::repeat_n(' ', padding));
    formatted.push_str(status);
    formatted
}

/// Formats a slice of items as `'item1', 'item2' and 'itemN'`.
#[must_use]
pub fn format_quoted_conjunction<S: AsRef<str>>(items: &[S]) -> String {
    let Some((last, prefix)) = items.split_last() else {
        return String::new();
    };
    if prefix.is_empty() {
        return format!("'{}'", last.as_ref());
    }
    let capacity = collection::bounded_capacity(
        items.len().saturating_mul(QUOTED_ITEM_BYTES_ESTIMATE),
        MAX_COLLECTION_PREALLOC,
    );
    let mut output = String::with_capacity(capacity);
    for (i, item) in prefix.iter().enumerate() {
        if i > 0 {
            output.push_str(", ");
        }
        output.push('\'');
        output.push_str(item.as_ref());
        output.push('\'');
    }
    output.push_str(" and '");
    output.push_str(last.as_ref());
    output.push('\'');
    output
}

/// Formats the remediation hint message for one or more recipes that failed inspection.
#[must_use]
pub fn format_recipe_error_hint<S: AsRef<str>>(invalid_recipes: &[S]) -> String {
    match invalid_recipes {
        [] => String::new(),
        [single] => {
            let name = single.as_ref();
            format!("Recipe '{name}' has errors! Run 'pods recipe inspect {name}' for details.")
        }
        many => {
            let joined = format_quoted_conjunction(many);
            format!("Recipes {joined} have errors! Run 'pods recipe inspect <recipe>' for details.")
        }
    }
}

/// Formats an application version header (`<app_name> <app_version>`), appending ` - <title>` when `mode_title` is non-empty.
#[must_use]
pub fn format_version_header(
    app_name: &str,
    app_version: &str,
    mode_title: Option<&str>,
) -> String {
    match mode_title {
        Some(title) if !title.is_empty() => format!("{app_name} {app_version} - {title}"),
        _ => format!("{app_name} {app_version}"),
    }
}

/// Parses a human-readable decimal or IEC size string (for example, `"1.5 MB"` or `"10 KiB"`) into an exact `u64` byte count, returning `0` on invalid input or `u64` overflow.
#[must_use]
pub fn parse_size_to_bytes(size_str: &str) -> u64 {
    let trimmed = size_str.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SIZE_STRING_BYTES {
        return 0;
    }
    let numeric_end = trimmed
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(trimmed.len());
    let (number_part, remainder) = trimmed.split_at(numeric_end);
    let Some((whole_part, fractional_part)) = split_decimal_number(number_part) else {
        return 0;
    };
    let Some(multiplier) = unit_multiplier(remainder.trim_start()) else {
        return 0;
    };
    scale_fixed_point_bytes(whole_part, fractional_part, multiplier).unwrap_or(0)
}

/// Parses up to [`MAX_FRACTIONAL_DIGITS`] fractional decimal digits into `(numerator, 10^digits)`.
#[must_use]
fn parse_fractional_digits(fractional_part: &str) -> Option<(u128, u128)> {
    let mut numerator = 0_u128;
    let mut divisor = 1_u128;
    for &byte in fractional_part
        .as_bytes()
        .iter()
        .take(MAX_FRACTIONAL_DIGITS)
    {
        let digit = u128::from(byte.checked_sub(b'0')?);
        numerator = numerator.checked_mul(10)?.checked_add(digit)?;
        divisor = divisor.checked_mul(10)?;
    }
    Some((numerator, divisor))
}

/// Appends shell-escaped `program` in command word position, quoting `=` so POSIX shells do not parse it as an environment assignment.
fn push_escaped_shell_program(output: &mut String, program: &str) {
    if !program.is_empty()
        && program.contains('=')
        && program.bytes().all(string::is_safe_shell_byte)
    {
        output.push('\'');
        output.push_str(program);
        output.push('\'');
        return;
    }
    string::push_escaped_shell(output, program);
}

/// Computes `round((whole + fractional) * multiplier)` using exact checked `u128` fixed-point arithmetic.
#[must_use]
fn scale_fixed_point_bytes(
    whole_part: &str,
    fractional_part: &str,
    multiplier: u64,
) -> Option<u64> {
    let scale = u128::from(multiplier);
    let whole: u128 = if whole_part.is_empty() {
        0
    } else {
        whole_part.parse::<u128>().ok()?
    };
    let whole_bytes = whole.checked_mul(scale)?;
    let (fraction_value, divisor) = parse_fractional_digits(fractional_part)?;
    let scaled_fraction = fraction_value.checked_mul(scale)?;
    let half_divisor = divisor / 2;
    let rounded_fraction = scaled_fraction.checked_add(half_divisor)? / divisor;
    let total = whole_bytes.checked_add(rounded_fraction)?;
    u64::try_from(total).ok()
}

/// Splits a validated unsigned decimal literal into `(whole_digits, fractional_digits)`.
#[must_use]
fn split_decimal_number(number_part: &str) -> Option<(&str, &str)> {
    if number_part.is_empty() {
        return None;
    }
    let (whole, fractional) = match number_part.split_once('.') {
        Some((whole, fractional)) => {
            if fractional.contains('.') {
                return None;
            }
            (whole, fractional)
        }
        None => (number_part, ""),
    };
    if whole.is_empty() && fractional.is_empty() {
        return None;
    }
    Some((whole, fractional))
}

/// Resolves the exact byte multiplier for a decimal (`B`, `kB`, `MB`, `GB`, `TB`, `PB`) or IEC (`KiB`..`PiB`) unit suffix.
#[must_use]
fn unit_multiplier(unit: &str) -> Option<u64> {
    for &(label, multiplier) in PARSE_UNITS {
        if unit.eq_ignore_ascii_case(label) {
            return Some(multiplier);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_TARGET_COLUMN, MAX_FORMATTED_LINE_BYTES, MAX_SIZE_STRING_BYTES, format_bytes,
        format_command, format_index_prefix, format_line, format_quoted_conjunction,
        format_recipe_error_hint, format_version_header, parse_size_to_bytes,
    };

    #[test]
    fn format_bytes_and_parse_size_to_bytes_handle_units_precision_and_invalid_inputs() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(500), "500 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1_500), "1.5 kB");
        assert_eq!(format_bytes(999_949), "999.9 kB");
        assert_eq!(format_bytes(999_950), "1.0 MB");
        assert_eq!(format_bytes(999_999), "1.0 MB");
        assert_eq!(format_bytes(1_500_000), "1.5 MB");
        assert_eq!(format_bytes(1_500_000_000), "1.5 GB");
        assert_eq!(format_bytes(999_999_999_999), "1.0 TB");
        assert_eq!(format_bytes(1_500_000_000_000), "1.5 TB");
        assert_eq!(format_bytes(2_500_000_000_000_000), "2.5 PB");

        assert_eq!(parse_size_to_bytes("500 B"), 500);
        assert_eq!(parse_size_to_bytes("1.5 kB"), 1_500);
        assert_eq!(parse_size_to_bytes("0.29 kB"), 290);
        assert_eq!(parse_size_to_bytes("1.15 MB"), 1_150_000);
        assert_eq!(parse_size_to_bytes("2 MB"), 2_000_000);
        assert_eq!(parse_size_to_bytes("1.25 GB"), 1_250_000_000);
        assert_eq!(parse_size_to_bytes("1.5 TB"), 1_500_000_000_000);
        assert_eq!(parse_size_to_bytes("10 TB"), 10_000_000_000_000);
        assert_eq!(parse_size_to_bytes("10 PB"), 10_000_000_000_000_000);
        assert_eq!(parse_size_to_bytes("10 KiB"), 10_240);
        assert_eq!(parse_size_to_bytes("2 MiB"), 2_097_152);
        assert_eq!(parse_size_to_bytes("1 GiB"), 1_073_741_824);
        assert_eq!(parse_size_to_bytes("1 TiB"), 1_099_511_627_776);
        assert_eq!(parse_size_to_bytes("1 PiB"), 1_125_899_906_842_624);
        assert_eq!(parse_size_to_bytes("1024"), 1_024);
        assert_eq!(parse_size_to_bytes("  10.5MB  "), 10_500_000);
        assert_eq!(parse_size_to_bytes("1 byte"), 1);
        assert_eq!(parse_size_to_bytes("100 bytes"), 100);

        for invalid in [
            "",
            "   ",
            "MB",
            ".",
            "1.2.3 MB",
            "-5 MB",
            "10 foo",
            "10 meters",
            "10 MB extra",
            "10 M2",
            "18446744073709551616 B",
            "20000 PB",
            &"9".repeat(MAX_SIZE_STRING_BYTES + 1),
        ] {
            assert_eq!(
                parse_size_to_bytes(invalid),
                0,
                "expected 0 for {invalid:?}"
            );
        }
        assert_eq!(parse_size_to_bytes("18446744073709551615 B"), u64::MAX);
    }

    #[test]
    fn format_command_and_index_prefix_handle_escaping_and_wide_totals() {
        assert_eq!(
            format_command("podman", &["run", "--name", "app", "O'Hara", "Hancock 2"]),
            "podman run --name app 'O'\\''Hara' 'Hancock 2'"
        );
        assert_eq!(format_command("", &["--version"]), "'' --version");
        assert_eq!(
            format_command("FOO=bar", &["--env=BAZ", "./pods.conf"]),
            "'FOO=bar' --env=BAZ ./pods.conf"
        );
        assert_eq!(format_index_prefix(1, 5), "1)");
        assert_eq!(format_index_prefix(1, 10), " 1)");
        assert_eq!(format_index_prefix(10, 10), "10)");
        assert_eq!(format_index_prefix(1, 100), "  1)");
        assert_eq!(format_index_prefix(10, 100), " 10)");
        assert_eq!(format_index_prefix(100, 100), "100)");
    }

    #[test]
    fn format_line_aligns_ascii_utf8_and_clamps_extreme_bounds() {
        assert_eq!(
            format_line("short_line", "[OK]", DEFAULT_TARGET_COLUMN),
            "short_line                                  [OK]"
        );
        assert_eq!(
            format_line("short_line", "[OK]", 20),
            "short_line          [OK]"
        );
        assert_eq!(
            format_line("this_is_a_very_long_line", "[OK]", 10),
            "this_is_a_very_long_line [OK]"
        );
        assert_eq!(format_line("überlänge", "[OK]", 14), "überlänge     [OK]");
        assert_eq!(format_line("  • group", "[OK]", 12), "  • group   [OK]");

        let clamped = format_line("x", "[OK]", usize::MAX);
        assert_eq!(clamped.len(), MAX_FORMATTED_LINE_BYTES);
        assert!(clamped.ends_with(" [OK]"));

        let oversized_left = "x".repeat(MAX_FORMATTED_LINE_BYTES + 500);
        let preserved_badge = format_line(&oversized_left, "[ERROR]", DEFAULT_TARGET_COLUMN);
        assert_eq!(preserved_badge.len(), MAX_FORMATTED_LINE_BYTES);
        assert!(preserved_badge.ends_with(" [ERROR]"));
    }

    #[test]
    fn format_quoted_conjunction_and_recipe_error_hint_handle_empty_single_and_multiple_items() {
        let empty: &[&str] = &[];
        assert_eq!(format_quoted_conjunction(empty), "");
        assert_eq!(format_quoted_conjunction(&["only"]), "'only'");
        assert_eq!(
            format_quoted_conjunction(&["first", "second"]),
            "'first' and 'second'"
        );
        assert_eq!(
            format_quoted_conjunction(&["first", "second", "third"]),
            "'first', 'second' and 'third'"
        );

        assert_eq!(format_recipe_error_hint(empty), "");
        assert_eq!(
            format_recipe_error_hint(&["nginx"]),
            "Recipe 'nginx' has errors! Run 'pods recipe inspect nginx' for details."
        );
        assert_eq!(
            format_recipe_error_hint(&["buci", "nginx"]),
            "Recipes 'buci' and 'nginx' have errors! Run 'pods recipe inspect <recipe>' for details."
        );
    }

    #[test]
    fn format_version_header_formats_default_and_mode_headers() {
        assert_eq!(
            format_version_header("Podoxide", "0.1.0", None),
            "Podoxide 0.1.0"
        );
        assert_eq!(
            format_version_header("Podoxide", "0.1.0", Some("")),
            "Podoxide 0.1.0"
        );
        assert_eq!(
            format_version_header("Podoxide", "0.1.0", Some("Command Mode")),
            "Podoxide 0.1.0 - Command Mode"
        );
    }
}
