// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Output formatting helpers for `pods config inspect`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use crate::core::config::Config;
use crate::core::modes::targets::RecipeStatus;
use crate::core::recipe::RECIPE_EXTENSION;
use crate::io::log;
use crate::io::system::fs;
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::format::{self, DEFAULT_TARGET_COLUMN};
use crate::utilities::path;

/// Upper bound on rendered lines in the `Groups:` tree output.
pub(super) const MAX_GROUP_OUTPUT_LINES: usize = 4096;
/// Upper bound on pre-allocated capacity for unreferenced recipe line formatting.
const MAX_LINE_BUFFER_CAPACITY: usize = 128;
const UNREFERENCED_PREFIX: &str = "  • ";
const UNREFERENCED_PREFIX_CHARS: usize = 4;

/// Entry in the rendered group hierarchy output queue.
pub(super) enum GroupOutputLine {
    Status { line: String, status: &'static str },
    Text(String),
}

/// Mutable state accumulated while traversing configured recipe groups for display and validation.
#[derive(Default)]
pub(super) struct GroupValidationState<'a> {
    pub(super) depth_truncated: bool,
    pub(super) invalid_recipes: BTreeSet<&'a str>,
    pub(super) lines_truncated: bool,
    pub(super) max_line_length: usize,
    pub(super) missing_recipes: BTreeSet<&'a str>,
    pub(super) output_lines: Vec<GroupOutputLine>,
    pub(super) referenced_recipes: BTreeSet<&'a str>,
    pub(super) validation_cache: BTreeMap<&'a str, RecipeStatus>,
}

impl GroupValidationState<'_> {
    /// Creates a new empty [`GroupValidationState`].
    #[must_use]
    pub(super) fn new() -> Self {
        Self::default()
    }
}

/// Checks `config.pods.path` and `config.recipes.path` and writes the `Directories:` section to `stdout`.
pub(super) fn write_directories_section<W: Write>(
    config: &Config,
    total_recipe_files: Option<usize>,
    unreferenced_count: usize,
    stdout: &mut W,
) {
    log::write_print(stdout, "Directories:");

    let (pods_display, pods_status) = if config.pods.path.as_os_str().is_empty() {
        (Cow::Borrowed("-"), "[NOT SET]")
    } else if path::is_valid_directory(&config.pods.path) {
        let resolved = fs::get_absolute_path(&config.pods.path)
            .display()
            .to_string();
        let status = if fs::directory_exists(&config.pods.path) {
            "[OK]"
        } else {
            "[NOT FOUND]"
        };
        (Cow::Owned(resolved), status)
    } else {
        (
            Cow::Owned(config.pods.path.display().to_string()),
            "[NOT FOUND]",
        )
    };
    let pods_line = format!("  {:<14}{pods_display}", "Pods:");

    let recipes_status = format_recipes_directory_status(total_recipe_files, unreferenced_count);
    let recipes_display = if path::is_valid_directory(&config.recipes.path) {
        fs::get_absolute_path(&config.recipes.path)
            .display()
            .to_string()
    } else {
        config.recipes.path.display().to_string()
    };
    let recipes_line = format!("  {:<14}{recipes_display}", "Recipes:");

    let max_directory_line_length = pods_line.chars().count().max(recipes_line.chars().count());
    let directory_target_column =
        DEFAULT_TARGET_COLUMN.max(max_directory_line_length.saturating_add(1));

    log::write_print(
        stdout,
        &format::format_line(&pods_line, pods_status, directory_target_column),
    );
    log::write_print(
        stdout,
        &format::format_line(&recipes_line, &recipes_status, directory_target_column),
    );
    log::write_print(stdout, "");
}

/// Writes the `Groups:` header, rendered group hierarchy lines, and an optional truncation notice to `stdout`.
pub(super) fn write_groups_section<W: Write>(state: &GroupValidationState<'_>, stdout: &mut W) {
    log::write_print(stdout, "Groups:");
    let target_column = DEFAULT_TARGET_COLUMN.max(state.max_line_length.saturating_add(1));
    for item in &state.output_lines {
        match item {
            GroupOutputLine::Status { line, status } => {
                log::write_print(stdout, &format::format_line(line, status, target_column));
            }
            GroupOutputLine::Text(text) => {
                log::write_print(stdout, text);
            }
        }
    }
    if state.lines_truncated {
        log::write_print(
            stdout,
            &format!("  ... (output truncated at {MAX_GROUP_OUTPUT_LINES} lines)"),
        );
    }
}

/// Writes the resolved configuration file path and general settings to `stdout`.
pub(super) fn write_header_and_settings<W: Write>(config: &Config, simulate: bool, stdout: &mut W) {
    let config_path = fs::get_absolute_path(&config.path);
    let editor_display = if config.editor.is_empty() {
        "-"
    } else {
        config.editor.as_str()
    };
    log::write_print(stdout, &format!("Configuration: {}", config_path.display()));
    log::write_print(stdout, "");
    log::write_print(stdout, "Settings:");
    log::write_print(stdout, &format!("  Editor:       {editor_display}"));
    log::write_print(stdout, &format!("  Simulate:     {simulate}"));
    log::write_print(stdout, "");
}

/// Writes the `Unreferenced Recipes:` section to `stdout` when `unreferenced_files` is non-empty.
pub(super) fn write_unreferenced_section<W: Write>(unreferenced_files: &[String], stdout: &mut W) {
    if unreferenced_files.is_empty() {
        return;
    }
    log::write_print(stdout, "");
    log::write_print(stdout, "Unreferenced Recipes:");
    let target_column = unreferenced_target_column(unreferenced_files);
    let mut line_buffer = String::with_capacity(target_column.min(MAX_LINE_BUFFER_CAPACITY));
    for file in unreferenced_files {
        let stem = strip_recipe_extension(file);
        line_buffer.clear();
        line_buffer.push_str(UNREFERENCED_PREFIX);
        line_buffer.push_str(stem);
        log::write_print(
            stdout,
            &format::format_line(&line_buffer, "[UNREFERENCED]", target_column),
        );
    }
}

/// Writes the `Validation Summary:` section when missing, invalid, or unreferenced recipe files are detected.
pub(super) fn write_validation_summary<W: Write>(
    missing_recipes: &BTreeSet<&str>,
    invalid_recipes: &BTreeSet<&str>,
    unreferenced_count: usize,
    stdout: &mut W,
) {
    if missing_recipes.is_empty() && invalid_recipes.is_empty() && unreferenced_count == 0 {
        return;
    }
    log::write_print(stdout, "");
    log::write_print(stdout, "Validation Summary:");
    write_missing_recipes_summary(missing_recipes, stdout);
    write_invalid_recipes_summary(invalid_recipes, stdout);
    write_unreferenced_recipes_summary(unreferenced_count, stdout);
}

/// Formats the status badge for the `Recipes:` line in the `Directories:` section.
#[must_use]
fn format_recipes_directory_status(
    total_recipe_files: Option<usize>,
    unreferenced_count: usize,
) -> Cow<'static, str> {
    let Some(total_files) = total_recipe_files else {
        return Cow::Borrowed("[NOT FOUND]");
    };
    let known_count = total_files.saturating_sub(unreferenced_count);
    if unreferenced_count == 0 {
        let noun = recipe_noun(known_count);
        return Cow::Owned(format!("[OK, {known_count} known {noun} found]"));
    }
    let noun = recipe_noun(unreferenced_count);
    Cow::Owned(format!(
        "[OK, {known_count} known and {unreferenced_count} unreferenced {noun} found]"
    ))
}

/// Returns `"recipe"` for singular counts and `"recipes"` otherwise.
#[inline]
#[must_use]
const fn recipe_noun(count: usize) -> &'static str {
    if count == 1 { "recipe" } else { "recipes" }
}

/// Strips the trailing `.pod` extension from `file_name` when present.
#[inline]
#[must_use]
fn strip_recipe_extension(file_name: &str) -> &str {
    file_name
        .strip_suffix(RECIPE_EXTENSION)
        .unwrap_or(file_name)
}

/// Calculates the alignment target column for the `Unreferenced Recipes:` section.
#[must_use]
fn unreferenced_target_column(unreferenced_files: &[String]) -> usize {
    let max_stem_chars = unreferenced_files
        .iter()
        .map(|file| strip_recipe_extension(file).chars().count())
        .max()
        .unwrap_or(0);
    let max_line_length = max_stem_chars.saturating_add(UNREFERENCED_PREFIX_CHARS);
    DEFAULT_TARGET_COLUMN.max(max_line_length.saturating_add(1))
}

/// Writes the invalid recipe files bullet line to `stdout` when `invalid_recipes` is non-empty.
fn write_invalid_recipes_summary<W: Write>(invalid_recipes: &BTreeSet<&str>, stdout: &mut W) {
    if invalid_recipes.is_empty() {
        return;
    }
    let capacity = collection::bounded_capacity(invalid_recipes.len(), MAX_COLLECTION_PREALLOC);
    let mut invalid_list = Vec::with_capacity(capacity);
    invalid_list.extend(invalid_recipes.iter().copied());
    let hint = format::format_recipe_error_hint(&invalid_list);
    log::write_print(stdout, &format!("- {hint}"));
}

/// Writes the missing recipe files bullet line to `stdout` when `missing_recipes` is non-empty.
fn write_missing_recipes_summary<W: Write>(missing_recipes: &BTreeSet<&str>, stdout: &mut W) {
    if missing_recipes.is_empty() {
        return;
    }
    if missing_recipes.len() == 1
        && let Some(&single) = missing_recipes.iter().next()
    {
        log::write_print(stdout, &format!("- Recipe file for '{single}' not found!"));
        return;
    }
    let capacity = collection::bounded_capacity(missing_recipes.len(), MAX_COLLECTION_PREALLOC);
    let mut missing_list = Vec::with_capacity(capacity);
    missing_list.extend(missing_recipes.iter().copied());
    let joined = format::format_quoted_conjunction(&missing_list);
    log::write_print(stdout, &format!("- Recipe files for {joined} not found!"));
}

/// Writes the unreferenced recipes count bullet line to `stdout` when `unreferenced_count` is non-zero.
fn write_unreferenced_recipes_summary<W: Write>(unreferenced_count: usize, stdout: &mut W) {
    if unreferenced_count == 0 {
        return;
    }
    let noun = recipe_noun(unreferenced_count);
    log::write_print(
        stdout,
        &format!("- {unreferenced_count} unreferenced {noun} found!"),
    );
}
