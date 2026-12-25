// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods image prune`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Write};

use crate::core::context::Context;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{self, FIELD_DELIMITER, RECORD_DELIMITER};
use crate::io::log;
use crate::io::system::env::{self, ConfirmationInput};
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::format::{self, MAX_FORMATTED_LINE_BYTES};
use super::preview::{self, PreviewEntry};

const MAX_ALIAS_TAGS_PER_IMAGE: usize = 16;
const MAX_PREVIEW_RECORDS: usize = 1024;
const NONE_MARKER: &str = "<none>";
const PRUNE_PREFIX: &str = "Prune images: ";

/// Parsed metadata fields from a single `podman images --format` output line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ImageRecord<'a> {
    created: &'a str,
    id: &'a str,
    long_id: &'a str,
    repository: &'a str,
    size: &'a str,
    tag: &'a str,
}

/// Aggregated distinct image count, preview entries, total reclaimable bytes, and truncation or overflow state for prunable images.
#[derive(Debug, Default, Eq, PartialEq)]
struct PruneScan {
    image_count: usize,
    preview_entries: Vec<PreviewEntry>,
    size_overflow: bool,
    total_bytes: u64,
    truncated: bool,
}

impl PruneScan {
    /// Returns `true` when `total_bytes` represents a lower bound due to record truncation or `u64` saturation.
    #[inline]
    #[must_use]
    const fn is_lower_bound(&self) -> bool {
        self.truncated || self.size_overflow
    }
}

/// Previews reclaimable image disk space (`--preview`) or prunes dangling and unused
/// container images (`--all`, `--force`).
///
/// # Workflow
///
/// 1. Do not read any `.pod` recipe files.
/// 2. When `context.flags.preview` is `false` and `context.is_simulated()` is `true`,
///    simulate `podman image prune -f` (appending `-a` when `context.flags.all` is `true`).
/// 3. Otherwise, query in-use container images and candidate images via the Podman API,
///    filtering out images attached to existing containers, deduplicating multi-tagged images by
///    `long_id`, and summing reclaimable byte sizes in a single pass.
/// 4. If no prunable images exist, print `"No images found to prune."` and return.
/// 5. If `context.flags.preview` is `true`, print the dynamically aligned preview list and total
///    reclaimable space and return.
/// 6. Unless `context.flags.force` is `true`, prompt the user on `stderr` for interactive `"yes"`
///    confirmation (including the distinct prunable image count and total reclaimable space)
///    before executing `podman image prune -f` (`-a`). Declining or EOF aborts with
///    [`SystemError::AbortedExecution`](crate::error::SystemError::AbortedExecution).
///
/// # Errors
///
/// Returns [`PodError`] if querying or pruning images via `podman` fails, interactive I/O fails,
/// or the user declines interactive confirmation.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut stdin = io::stdin().lock();
    let mut query_in_use = podman::query_in_use_images;
    let mut query_images = podman::query_images;
    execute_with(
        context,
        ConfirmationInput::from_stdin(),
        &mut query_in_use,
        &mut query_images,
        &mut stdin,
        stdout,
        stderr,
    )
}

/// Appends a distinct alias tag from `record` onto `entry.display_name`, bounded by [`MAX_ALIAS_TAGS_PER_IMAGE`] and [`MAX_FORMATTED_LINE_BYTES`].
fn append_preview_alias(entry: &mut PreviewEntry, record: &ImageRecord<'_>) {
    let alias = format_display_name(record);
    let projected_len = entry
        .display_name
        .len()
        .saturating_add(2)
        .saturating_add(alias.len());
    if projected_len > MAX_FORMATTED_LINE_BYTES {
        return;
    }
    let mut tag_count = 0usize;
    for existing in entry.display_name.split(", ") {
        tag_count += 1;
        if existing == alias.as_ref() || tag_count >= MAX_ALIAS_TAGS_PER_IMAGE {
            return;
        }
    }
    entry.display_name.push_str(", ");
    entry.display_name.push_str(alias.as_ref());
}

/// Prompts the user on `stderr` and reads `reader` to confirm image pruning, returning `Ok(())` only when the user answers `"yes"`.
///
/// # Errors
///
/// Returns [`PodError::Io`] if writing the prompt or reading from `reader` fails, or
/// [`PodError::System`] with [`crate::error::SystemError::AbortedExecution`] if the user declines,
/// sends EOF, or exceeds the confirmation input byte bound.
fn confirm_prune<R: BufRead, E: Write>(
    is_all: bool,
    scan: &PruneScan,
    input_mode: ConfirmationInput,
    reader: &mut R,
    stderr: &mut E,
) -> Result<(), PodError> {
    let scope = if is_all { "unused" } else { "dangling" };
    let noun = if scan.image_count == 1 && !scan.truncated {
        "image"
    } else {
        "images"
    };
    let formatted_bytes = format::format_bytes(scan.total_bytes);
    let size_display = if scan.is_lower_bound() {
        format!(">= {formatted_bytes}")
    } else {
        formatted_bytes
    };
    let count_display = if scan.truncated {
        format!("at least {}", scan.image_count)
    } else {
        scan.image_count.to_string()
    };
    let prompt = format!(
        "Are you sure you want to prune {count_display} {scope} {noun} ({size_display})? Type 'yes' to proceed: "
    );
    env::confirm_prompt(&prompt, input_mode, reader, stderr)
}

/// Orchestrates `pods image prune` across simulate, `--preview`, and interactive or forced prune execution.
fn execute_with<R, W, E, F, G>(
    context: &Context,
    input_mode: ConfirmationInput,
    query_in_use: &mut F,
    query_images: &mut G,
    reader: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    R: BufRead,
    W: Write,
    E: Write,
    F: FnMut() -> Result<BTreeSet<String>, PodError>,
    G: FnMut(bool) -> Option<String>,
{
    let is_all = context.flags.all();
    let is_preview = context.flags.preview();
    if !is_preview && context.is_simulated() {
        return podman::prune_images(is_all, PRUNE_PREFIX, true, stdout, stderr);
    }
    let scan = scan_prunable_images(is_all, is_preview, query_in_use, query_images)?;
    if scan.image_count == 0 {
        log::write_print(stdout, "No images found to prune.");
        return Ok(ExecOutcome::Succeeded);
    }
    if is_preview {
        preview::write_preview_results(
            &scan.preview_entries,
            scan.total_bytes,
            scan.is_lower_bound(),
            stdout,
        );
        if scan.truncated {
            log::write_warning(
                stderr,
                &format!(
                    "Output truncated to {MAX_PREVIEW_RECORDS} images; total reclaimable space is a lower bound."
                ),
            );
        } else if scan.size_overflow {
            log::write_warning(
                stderr,
                "Total reclaimable space exceeded 64-bit byte limit; displayed total is a lower bound.",
            );
        }
        return Ok(ExecOutcome::Succeeded);
    }
    if !context.flags.force() {
        confirm_prune(is_all, &scan, input_mode, reader, stderr)?;
    }
    podman::prune_images(is_all, PRUNE_PREFIX, false, stdout, stderr)
}

/// Resolves the human-readable image label (`<id>`, `<repo>:<tag>`, or `<repo>`) for `record`, borrowing zero-copy when no tag join is required.
#[must_use]
fn format_display_name<'a>(record: &ImageRecord<'a>) -> Cow<'a, str> {
    if record.repository.is_empty() || record.repository == NONE_MARKER {
        let fallback = if record.id.is_empty() {
            record.long_id
        } else {
            record.id
        };
        return Cow::Borrowed(fallback);
    }
    if !record.tag.is_empty() && record.tag != NONE_MARKER {
        return Cow::Owned(format!("{}:{}", record.repository, record.tag));
    }
    Cow::Borrowed(record.repository)
}

/// Parses `line` and returns the [`ImageRecord`] when neither `long_id` nor `id` is in `in_use_images`.
#[must_use]
fn parse_candidate_record<'a>(
    line: &'a str,
    in_use_images: &BTreeSet<String>,
) -> Option<ImageRecord<'a>> {
    if line.trim().is_empty() {
        return None;
    }
    let record = parse_image_record(line)?;
    if (!record.long_id.is_empty() && in_use_images.contains(record.long_id))
        || (!record.id.is_empty() && in_use_images.contains(record.id))
    {
        return None;
    }
    Some(record)
}

/// Parses a control-delimited `podman images` record into an [`ImageRecord`].
#[must_use]
fn parse_image_record(record: &str) -> Option<ImageRecord<'_>> {
    let (raw_id, rest) = record.split_once(FIELD_DELIMITER)?;
    let (raw_long_id, rest) = rest.split_once(FIELD_DELIMITER)?;
    let id = raw_id.trim();
    let long_id = raw_long_id.trim();
    if id.is_empty() && long_id.is_empty() {
        return None;
    }
    let (repository, rest) = rest.split_once(FIELD_DELIMITER)?;
    let (tag, rest) = rest.split_once(FIELD_DELIMITER)?;
    let (size, rest) = rest.split_once(FIELD_DELIMITER)?;
    let created = rest
        .split_once(FIELD_DELIMITER)
        .map_or(rest, |(first, _)| first);
    Some(ImageRecord {
        created,
        id,
        long_id,
        repository,
        size,
        tag,
    })
}

/// Deduplicates and records a single candidate `record` into `scan`, returning `false` when [`MAX_PREVIEW_RECORDS`] is exceeded.
fn process_prunable_record<'a>(
    record: ImageRecord<'a>,
    include_entries: bool,
    seen_ids: &mut BTreeMap<&'a str, usize>,
    scan: &mut PruneScan,
) -> bool {
    let dedup_key = if record.long_id.is_empty() {
        record.id
    } else {
        record.long_id
    };
    if let Some(&entry_index) = seen_ids.get(dedup_key) {
        if include_entries && let Some(entry) = scan.preview_entries.get_mut(entry_index) {
            append_preview_alias(entry, &record);
        }
        return true;
    }
    if scan.image_count >= MAX_PREVIEW_RECORDS {
        scan.truncated = true;
        return false;
    }
    let entry_index = scan.preview_entries.len();
    seen_ids.insert(dedup_key, entry_index);
    scan.image_count += 1;
    let parsed_bytes = format::parse_size_to_bytes(record.size);
    match scan.total_bytes.checked_add(parsed_bytes) {
        Some(total) => scan.total_bytes = total,
        None => {
            scan.total_bytes = u64::MAX;
            scan.size_overflow = true;
        }
    }
    if include_entries {
        scan.preview_entries.push(PreviewEntry {
            created: String::from(record.created),
            display_name: format_display_name(&record).into_owned(),
            size: String::from(record.size),
        });
    }
    true
}

/// Queries Podman via `query_in_use` and `query_images`, filters out in-use images, deduplicates multi-tagged images by `long_id`, and accumulates the prunable image count, reclaimable bytes, and optional preview entries.
fn scan_prunable_images<F, G>(
    is_all: bool,
    include_entries: bool,
    query_in_use: &mut F,
    query_images: &mut G,
) -> Result<PruneScan, PodError>
where
    F: FnMut() -> Result<BTreeSet<String>, PodError>,
    G: FnMut(bool) -> Option<String>,
{
    let in_use_images = query_in_use()?;
    let output = query_images(is_all)
        .ok_or_else(|| PodError::from(io::Error::other("failed to query Podman images")))?;
    let preview_entries = if include_entries {
        let record_count = output
            .bytes()
            .filter(|&byte| byte == RECORD_DELIMITER as u8)
            .count();
        let capacity = collection::bounded_capacity(record_count, MAX_COLLECTION_PREALLOC);
        Vec::with_capacity(capacity)
    } else {
        Vec::new()
    };
    let mut scan = PruneScan {
        image_count: 0,
        preview_entries,
        size_overflow: false,
        total_bytes: 0,
        truncated: false,
    };
    let mut seen_ids = BTreeMap::new();

    for raw_record in output.split(RECORD_DELIMITER) {
        let record_text = raw_record.trim_start_matches(['\r', '\n']);
        let Some(record) = parse_candidate_record(record_text, &in_use_images) else {
            continue;
        };
        if !process_prunable_record(record, include_entries, &mut seen_ids, &mut scan) {
            break;
        }
    }

    Ok(scan)
}

#[cfg(test)]
#[path = "prune_tests.rs"]
mod tests;
