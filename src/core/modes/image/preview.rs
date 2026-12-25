// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Dynamic column alignment and preview table rendering for `pods image prune --preview`.

use std::io::Write;
use std::iter;

use crate::io::log::{self, MAX_LOG_MESSAGE_BYTES};
use crate::utilities::format::{self, MAX_FORMATTED_LINE_BYTES};
use crate::utilities::string;

const BULLET_PREFIX: &str = "  - ";
const CREATED_WRAPPER_CHARS: usize = 3;
const MIN_NAME_WIDTH: usize = 45;
const MIN_SIZE_GAP: usize = 2;
const MIN_TARGET_COLUMN: usize = 75;
const TOTAL_LABEL: &str = "Total space reclaimable:";

/// Structured preview entry for a distinct prunable container image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PreviewEntry {
    pub(super) created: String,
    pub(super) display_name: String,
    pub(super) size: String,
}

/// Computed dynamic column widths for rendering the image prune preview table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PreviewLayout {
    name_width: usize,
    separator_width: usize,
    target_column: usize,
}

/// Formats and writes the aligned image prune preview list, dynamic separator, and reclaimable space total (prefixed with `>= ` when `truncated` is `true`) to `stdout`.
pub(super) fn write_preview_results<W: Write>(
    entries: &[PreviewEntry],
    total_bytes: u64,
    truncated: bool,
    stdout: &mut W,
) {
    let reclaimable = if truncated {
        format!(">= {}", format::format_bytes(total_bytes))
    } else {
        format::format_bytes(total_bytes)
    };
    let layout = compute_preview_layout(entries, &reclaimable);
    log::write_print(stdout, "Images to be pruned:");
    let mut line_buffer = String::with_capacity(
        layout
            .separator_width
            .min(MAX_LOG_MESSAGE_BYTES)
            .saturating_add(1),
    );
    for entry in entries {
        write_preview_entry(&mut line_buffer, entry, layout, stdout);
    }
    let separator = "-".repeat(layout.separator_width);
    log::write_print(stdout, &separator);
    log::write_print(
        stdout,
        &format::format_line(TOTAL_LABEL, &reclaimable, layout.target_column),
    );
}

/// Computes dynamic name, target, and separator widths across all preview `entries` and `reclaimable`.
#[must_use]
fn compute_preview_layout(entries: &[PreviewEntry], reclaimable: &str) -> PreviewLayout {
    let mut name_width = MIN_NAME_WIDTH;
    let mut max_created_chars = 0usize;
    let mut max_size_chars = string::sanitized_display_width(reclaimable, MAX_LOG_MESSAGE_BYTES);
    for entry in entries {
        name_width = name_width.max(string::sanitized_display_width(
            &entry.display_name,
            MAX_LOG_MESSAGE_BYTES,
        ));
        max_created_chars = max_created_chars.max(string::sanitized_display_width(
            &entry.created,
            MAX_LOG_MESSAGE_BYTES,
        ));
        max_size_chars = max_size_chars.max(string::sanitized_display_width(
            &entry.size,
            MAX_LOG_MESSAGE_BYTES,
        ));
    }
    name_width = name_width.min(MAX_FORMATTED_LINE_BYTES);
    let max_left = BULLET_PREFIX
        .len()
        .saturating_add(name_width)
        .saturating_add(CREATED_WRAPPER_CHARS)
        .saturating_add(max_created_chars)
        .max(TOTAL_LABEL.len());
    let target_column = max_left
        .saturating_add(MIN_SIZE_GAP)
        .clamp(MIN_TARGET_COLUMN, MAX_FORMATTED_LINE_BYTES);
    let separator_width = target_column
        .saturating_add(max_size_chars)
        .clamp(MIN_TARGET_COLUMN, MAX_FORMATTED_LINE_BYTES);
    PreviewLayout {
        name_width,
        separator_width,
        target_column,
    }
}

/// Appends up to `count` ASCII spaces into `buffer` without exceeding [`MAX_LOG_MESSAGE_BYTES`].
fn push_bounded_spaces(buffer: &mut String, count: usize) {
    let remaining = MAX_LOG_MESSAGE_BYTES.saturating_sub(buffer.len());
    let bounded = count.min(remaining);
    if bounded > 0 {
        buffer.extend(iter::repeat_n(' ', bounded));
    }
}

/// Appends sanitized `text` into `buffer` within the remaining [`MAX_LOG_MESSAGE_BYTES`] budget and returns its terminal display width.
fn push_sanitized(buffer: &mut String, text: &str) -> usize {
    let remaining = MAX_LOG_MESSAGE_BYTES.saturating_sub(buffer.len());
    string::push_sanitized_display(buffer, text, remaining)
}

/// Formats a single [`PreviewEntry`] into reusable `buffer` within [`MAX_LOG_MESSAGE_BYTES`] and writes the line to `stdout`.
fn write_preview_entry<W: Write>(
    buffer: &mut String,
    entry: &PreviewEntry,
    layout: PreviewLayout,
    stdout: &mut W,
) {
    buffer.clear();
    buffer.push_str(BULLET_PREFIX);
    let name_chars = push_sanitized(buffer, &entry.display_name);
    let name_pad = layout.name_width.saturating_sub(name_chars);
    push_bounded_spaces(buffer, name_pad);
    let _ = push_sanitized(buffer, " (");
    let created_chars = push_sanitized(buffer, &entry.created);
    let _ = push_sanitized(buffer, ")");
    let left_chars = BULLET_PREFIX
        .len()
        .saturating_add(name_chars.max(layout.name_width))
        .saturating_add(CREATED_WRAPPER_CHARS)
        .saturating_add(created_chars);
    let clamped_target = layout.target_column.min(MAX_FORMATTED_LINE_BYTES);
    let size_pad = clamped_target.saturating_sub(left_chars).max(1);
    push_bounded_spaces(buffer, size_pad);
    let _ = push_sanitized(buffer, &entry.size);
    buffer.truncate(buffer.trim_end_matches(' ').len());
    buffer.push('\n');
    let _ = stdout.write_all(buffer.as_bytes());
}
