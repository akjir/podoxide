// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Offline filesystem and PSL recipe/config data sources for shell tab completion.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::str::Chars;

use crate::core::config::{self, DEFAULT_CONFIG_PATH};
use crate::core::recipe::RECIPE_EXTENSION;
use crate::io::psl::{self, PslBlock, PslDirective, PslStatement};
use crate::io::system::{env, fs};
use crate::utilities::{path, string};
use super::CompletionOutput;

/// File extension matched when completing `--config` file paths.
const CONFIG_EXTENSION: &str = ".conf";

/// Parsed offline completion sources extracted from the active `pods.conf`.
#[derive(Debug)]
pub(super) struct ConfigSources {
    pub(super) groups: Vec<String>,
    pub(super) recipes: Vec<String>,
    pub(super) recipes_path: PathBuf,
}

impl Default for ConfigSources {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            recipes: Vec::new(),
            recipes_path: PathBuf::from("."),
        }
    }
}

/// Lists matching directories and `.conf` files for `--config` completion without invoking a shell.
#[must_use]
pub(super) fn complete_config_files(prefix: &str, option_prefix: &str) -> CompletionOutput {
    let home = env::home_dir();
    complete_config_files_with_roots(prefix, option_prefix, Path::new("."), home.as_deref())
}

/// Lists matching directories and `.conf` files for `--config` completion relative to `working_directory` and `home`.
#[must_use]
pub(super) fn complete_config_files_with_roots(
    prefix: &str,
    option_prefix: &str,
    working_directory: &Path,
    home: Option<&Path>,
) -> CompletionOutput {
    if prefix.starts_with(['-', '+']) {
        return CompletionOutput::default();
    }
    let (display_directory, base_part) = match prefix.rsplit_once('/') {
        Some((directory, base)) => (&prefix[..=directory.len()], base),
        None => ("", prefix),
    };
    if path::has_parent_dir(Path::new(display_directory)) {
        return CompletionOutput::default();
    }
    let Some(search_directory) =
        resolve_search_directory(display_directory, working_directory, home)
    else {
        return CompletionOutput::default();
    };
    if path::has_parent_dir(&search_directory) {
        return CompletionOutput::default();
    }
    let show_hidden = base_part.starts_with('.');
    let mut candidates = Vec::new();
    for entry in fs::list_completion_entries(&search_directory, CONFIG_EXTENSION) {
        if (!show_hidden && entry.name.starts_with('.'))
            || entry.name.starts_with(['-', '+'])
            || !entry.name.starts_with(base_part)
            || (!entry.is_dir && !path::matches_extension(&entry.name, Some(CONFIG_EXTENSION)))
        {
            continue;
        }
        let mut candidate = String::with_capacity(
            option_prefix
                .len()
                .saturating_add(display_directory.len())
                .saturating_add(entry.name.len())
                .saturating_add(1),
        );
        candidate.push_str(option_prefix);
        candidate.push_str(display_directory);
        candidate.push_str(&entry.name);
        if entry.is_dir && !option_prefix.is_empty() {
            candidate.push('/');
        }
        candidates.push(candidate);
    }
    candidates.sort_unstable();
    candidates.dedup();
    let nospace =
        !option_prefix.is_empty() && candidates.len() == 1 && candidates[0].ends_with('/');
    CompletionOutput {
        candidates,
        filenames: option_prefix.is_empty(),
        nospace,
    }
}

/// Evaluates whether a raw `--config` completion word resolves to a lexically valid `.conf` path.
#[must_use]
pub(super) fn is_valid_config_argument(config_argument: &str) -> bool {
    !string::is_empty_value_literal(config_argument)
        && resolve_config_file(config_argument).is_some()
}

/// Loads `recipes.path`, sorted `@group` names, and sorted registered recipe names from the active config.
#[must_use]
pub(super) fn load_config_sources(config_argument: &str) -> ConfigSources {
    let Some(config_path) = resolve_config_file(config_argument) else {
        return ConfigSources::default();
    };
    let Ok(content) = fs::read_file(&config_path) else {
        return ConfigSources::default();
    };
    let Ok(document) = psl::parse_psl(&content) else {
        return ConfigSources::default();
    };
    let mut sources = ConfigSources::default();
    let mut group_set = BTreeSet::new();
    let mut recipe_set = BTreeSet::new();
    for block in &document.blocks {
        if block.name == "recipes" {
            collect_recipes_block(
                block,
                &mut sources.recipes_path,
                &mut group_set,
                &mut recipe_set,
            );
        }
    }
    sources.groups = group_set.into_iter().collect();
    sources.recipes = recipe_set.into_iter().collect();
    sources
}

/// Parses a registered recipe file via PSL and returns sorted valid `command` block identifiers.
#[must_use]
pub(super) fn load_recipe_commands(recipes_path: &Path, recipe_name: &str) -> Vec<String> {
    let Some(recipe_path) = resolve_recipe_file(recipes_path, recipe_name) else {
        return Vec::new();
    };
    let Ok(content) = fs::read_file(&recipe_path) else {
        return Vec::new();
    };
    let Ok(document) = psl::parse_psl(&content) else {
        return Vec::new();
    };
    let mut commands = BTreeSet::new();
    for block in &document.blocks {
        if block.name != "pod" {
            continue;
        }
        collect_pod_commands(block, &mut commands);
    }
    commands.into_iter().collect()
}

/// Parses a registered recipe file via PSL and returns container targets (`<recipe>/<target>`) matching `container_prefix`.
#[must_use]
pub(super) fn load_recipe_containers(
    recipes_path: &Path,
    recipe_name: &str,
    container_prefix: &str,
) -> Vec<String> {
    let Some(recipe_path) = resolve_recipe_file(recipes_path, recipe_name) else {
        return Vec::new();
    };
    let Ok(content) = fs::read_file(&recipe_path) else {
        return Vec::new();
    };
    let Ok(document) = psl::parse_psl(&content) else {
        return Vec::new();
    };
    let want_star = container_prefix.starts_with('*');
    let mut containers = Vec::new();
    let mut container_index = 0_usize;
    for block in &document.blocks {
        if block.name != "container" || block.arguments.len() > 1 {
            continue;
        }
        container_index += 1;
        if let Some(target) =
            format_container_target(recipe_name, block, container_index, want_star)
        {
            containers.push(target);
        }
    }
    containers
}

/// Unquotes a Bash-escaped word (`'...'`, `"..."`, or `\` escapes) without invoking a shell.
#[must_use]
pub(super) fn unquote_shell_word(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\'', '"', '\\']) {
        return Cow::Borrowed(raw);
    }
    let mut result = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(character) = chars.next() {
        step_shell_unquote(
            character,
            &mut chars,
            &mut in_single,
            &mut in_double,
            &mut result,
        );
    }
    Cow::Owned(result)
}

/// Applies one statement inside a top-level `recipes` block to `recipes_path`, `group_set`, and `recipe_set`.
fn apply_recipes_statement(
    statement: &PslStatement<'_>,
    recipes_path: &mut PathBuf,
    group_set: &mut BTreeSet<String>,
    recipe_set: &mut BTreeSet<String>,
) {
    match statement {
        PslStatement::Block(sub_block) if sub_block.name == "groups" => {
            collect_groups_block(sub_block, group_set, recipe_set);
        }
        PslStatement::Directive(directive) if directive.name == "path" => {
            if let [value] = directive.arguments.as_slice()
                && path::is_valid_directory_path(value.as_ref())
            {
                *recipes_path = PathBuf::from(value.as_ref());
            }
        }
        _ => {}
    }
}

/// Records one group directive's `@<group>` name and non-group recipe members.
fn collect_group_directive(
    directive: &PslDirective<'_>,
    group_set: &mut BTreeSet<String>,
    recipe_set: &mut BTreeSet<String>,
) {
    if string::is_valid_identifier(directive.name) {
        group_set.insert(format!("@{}", directive.name));
    }
    for argument in &directive.arguments {
        let entry = argument.as_ref();
        if !entry.starts_with('@') && string::is_valid_recipe_identifier(entry) {
            recipe_set.insert(entry.to_owned());
        }
    }
}

/// Extracts valid `@<group>` names and recipe names from a `recipes.groups` PSL block.
fn collect_groups_block(
    block: &PslBlock<'_>,
    group_set: &mut BTreeSet<String>,
    recipe_set: &mut BTreeSet<String>,
) {
    for statement in &block.statements {
        if let PslStatement::Directive(directive) = statement {
            collect_group_directive(directive, group_set, recipe_set);
        }
    }
}

/// Extracts valid `command <name>` sub-block identifiers from a `pod` PSL block.
fn collect_pod_commands(pod_block: &PslBlock<'_>, commands: &mut BTreeSet<String>) {
    for statement in &pod_block.statements {
        let PslStatement::Block(sub_block) = statement else {
            continue;
        };
        if sub_block.name != "command" {
            continue;
        }
        let [name] = sub_block.arguments.as_slice() else {
            continue;
        };
        if string::is_valid_identifier(name.as_ref()) {
            commands.insert(name.as_ref().to_owned());
        }
    }
}

/// Extracts `recipes.path` and nested `groups` entries from a top-level `recipes` PSL block.
fn collect_recipes_block(
    block: &PslBlock<'_>,
    recipes_path: &mut PathBuf,
    group_set: &mut BTreeSet<String>,
    recipe_set: &mut BTreeSet<String>,
) {
    for statement in &block.statements {
        apply_recipes_statement(statement, recipes_path, group_set, recipe_set);
    }
}

/// Formats a single `<recipe>/<target>` completion entry from a `container` PSL block header.
#[must_use]
fn format_container_target(
    recipe_name: &str,
    block: &PslBlock<'_>,
    container_index: usize,
    want_star: bool,
) -> Option<String> {
    let Some(raw_header) = block.arguments.first() else {
        return Some(format!("{recipe_name}/{container_index}"));
    };
    let normalized = string::normalize_name(raw_header.as_ref());
    if normalized.is_empty() {
        return Some(format!("{recipe_name}/{container_index}"));
    }
    if let Some(suffix) = normalized.strip_prefix('*') {
        if !string::is_valid_container_suffix(suffix) {
            return None;
        }
        return if want_star {
            Some(format!("{recipe_name}/*{suffix}"))
        } else {
            Some(format!("{recipe_name}/{suffix}"))
        };
    }
    string::is_valid_pod_or_container_name(&normalized)
        .then(|| format!("{recipe_name}/{normalized}"))
}

/// Appends the unescaped character(s) following a `\` inside double quotes to `result`.
fn push_double_quoted_escape(chars: &mut Chars<'_>, result: &mut String) {
    match chars.next() {
        Some(escaped @ ('"' | '\\' | '$' | '`')) => result.push(escaped),
        Some(other) => {
            result.push('\\');
            result.push(other);
        }
        None => result.push('\\'),
    }
}

/// Resolves `config_argument` (unquoting shell words and expanding an unquoted leading `~/`) into a safe `.conf` file path.
#[must_use]
fn resolve_config_file(config_argument: &str) -> Option<PathBuf> {
    if config_argument.is_empty() {
        return Some(PathBuf::from(DEFAULT_CONFIG_PATH));
    }
    let expand_tilde = config_argument.starts_with("~/");
    let unquoted = unquote_shell_word(config_argument);
    if unquoted.is_empty() {
        return None;
    }
    let expanded = if expand_tilde && let Some(suffix) = unquoted.strip_prefix("~/") {
        if suffix.starts_with('/') {
            return None;
        }
        let home = env::home_dir()?;
        let home_text = home.to_str()?;
        Cow::Owned(format!("{}/{suffix}", home_text.trim_end_matches('/')))
    } else {
        unquoted
    };
    config::extract_config_stem(&expanded)?;
    Some(config::resolve_config_path(Some(Path::new(
        expanded.as_ref(),
    ))))
}

/// Resolves `<recipes_path>/<recipe_name>.pod` safely, rejecting traversal or invalid recipe identifiers.
#[must_use]
fn resolve_recipe_file(recipes_path: &Path, recipe_name: &str) -> Option<PathBuf> {
    if !string::is_valid_recipe_identifier(recipe_name) || !path::is_valid_directory(recipes_path) {
        return None;
    }
    Some(path::build_full_path(
        recipes_path,
        recipe_name,
        RECIPE_EXTENSION,
    ))
}

/// Resolves the filesystem directory to list for `--config` completion, rejecting double-slash `~//` prefixes and expanding `~/` inside `home`.
#[must_use]
fn resolve_search_directory(
    display_directory: &str,
    working_directory: &Path,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if display_directory.is_empty() {
        return Some(working_directory.to_path_buf());
    }
    if let Some(raw_suffix) = display_directory.strip_prefix("~/") {
        if raw_suffix.starts_with('/') {
            return None;
        }
        let home_directory = home?;
        return Some(if raw_suffix.is_empty() {
            home_directory.to_path_buf()
        } else {
            home_directory.join(raw_suffix)
        });
    }
    let path_value = Path::new(display_directory);
    if path_value.is_absolute() {
        Some(path_value.to_path_buf())
    } else {
        Some(working_directory.join(path_value))
    }
}

/// Advances the shell-word unquoting state machine by one character.
fn step_shell_unquote(
    character: char,
    chars: &mut Chars<'_>,
    in_single: &mut bool,
    in_double: &mut bool,
    result: &mut String,
) {
    if *in_single {
        if character == '\'' {
            *in_single = false;
        } else {
            result.push(character);
        }
        return;
    }
    if *in_double {
        if character == '"' {
            *in_double = false;
        } else if character == '\\' {
            push_double_quoted_escape(chars, result);
        } else {
            result.push(character);
        }
        return;
    }
    match character {
        '\'' => *in_single = true,
        '"' => *in_double = true,
        '\\' => {
            if let Some(escaped) = chars.next() {
                result.push(escaped);
            }
        }
        other => result.push(other),
    }
}
