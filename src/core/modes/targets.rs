// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Shared target resolution, lifecycle dispatch, recipe inspection, and directory discovery helpers for CLI modes.

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::core::config::{self, Config};
use crate::core::container::Container;
use crate::core::context::Context;
use crate::core::pod::Pod;
use crate::core::recipe::{RECIPE_EXTENSION, Recipe};
use crate::error::{CliError, CliErrorKind, ConfigError, ConfigErrorKind, PodError, RecipeErrorKind};
use crate::io::exec::command::{self, ExecOutcome};
use crate::io::log;
use crate::io::system::fs;
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::{path, string};

/// Outcome of inspecting a configured `.pod` recipe file, retaining the loaded [`Recipe`] on success.
#[derive(Debug)]
pub(crate) enum RecipeInspection {
    Error,
    NotFound,
    Ok(Box<Recipe>),
}

impl RecipeInspection {
    /// Converts this inspection result into its lightweight [`RecipeStatus`] summary.
    #[inline]
    #[must_use]
    pub(crate) const fn status(&self) -> RecipeStatus {
        match self {
            Self::Error => RecipeStatus::Error,
            Self::NotFound => RecipeStatus::NotFound,
            Self::Ok(_) => RecipeStatus::Ok,
        }
    }
}

/// Lightweight validation status for a configured `.pod` recipe file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecipeStatus {
    Error,
    NotFound,
    Ok,
}

impl RecipeStatus {
    /// Returns the bracketed status badge for this recipe inspection outcome.
    #[inline]
    #[must_use]
    pub(crate) const fn badge(self) -> &'static str {
        match self {
            Self::Error => "[ERROR]",
            Self::NotFound => "[NOT FOUND]",
            Self::Ok => "[OK]",
        }
    }
}

/// Loaded target recipes paired with deduplicated `(recipe_name, container_index)` targets.
#[derive(Debug)]
pub(crate) struct ResolvedContainerTargets<'a> {
    pub(crate) recipes: BTreeMap<&'a str, Recipe>,
    pub(crate) targets: Vec<(&'a str, usize)>,
}

/// Validates `recipes_dir` and constructs the `<recipes.path>/<recipe_name>.pod` path.
///
/// # Errors
///
/// Returns [`PodError`] with [`ConfigErrorKind::InvalidPath`] if `recipes_dir` is not a valid
/// directory path.
pub(crate) fn build_recipe_path(
    recipes_dir: &Path,
    recipe_name: &str,
) -> Result<PathBuf, PodError> {
    if !path::is_valid_directory(recipes_dir) {
        return Err(PodError::from(ConfigError::without_line(
            ConfigErrorKind::InvalidPath,
            path::sanitize_path_token(recipes_dir),
        )));
    }
    Ok(path::build_full_path(
        recipes_dir,
        recipe_name,
        RECIPE_EXTENSION,
    ))
}

/// Parses and validates all `<recipe>/<container>` parameters in `context` and checks configuration membership.
///
/// Validates target syntax and mixed-target restrictions across every parameter before checking
/// deduplicated configuration membership so malformed or mixed CLI arguments always report CLI
/// errors first.
///
/// # Errors
///
/// Returns [`PodError`] with [`CliErrorKind::MixedTargets`] if any parameter omits `'/'`,
/// [`CliErrorKind::InvalidTarget`] if a segment is malformed, or [`ConfigErrorKind::RecipeNotFound`]
/// if a referenced recipe is not registered in `context.config`.
pub(crate) fn collect_container_specs(context: &Context) -> Result<Vec<(&str, &str)>, PodError> {
    let capacity = collection::bounded_capacity(context.parameters.len(), MAX_COLLECTION_PREALLOC);
    let mut specs = Vec::with_capacity(capacity);
    for parameter in &context.parameters {
        let Some((recipe_name, container_spec)) = parameter.split_once('/') else {
            return Err(PodError::from(CliError::with_argument(
                CliErrorKind::MixedTargets,
                parameter,
            )));
        };
        if !string::is_valid_target_segment(recipe_name)
            || !string::is_valid_target_segment(container_spec)
        {
            return Err(PodError::from(CliError::with_argument(
                CliErrorKind::InvalidTarget,
                parameter,
            )));
        }
        specs.push((recipe_name, container_spec));
    }
    let mut verified_recipes = BTreeSet::new();
    for &(recipe_name, _) in &specs {
        if verified_recipes.insert(recipe_name) && !context.config.has_recipe(recipe_name) {
            return Err(PodError::from(ConfigError::without_line(
                ConfigErrorKind::RecipeNotFound,
                recipe_name,
            )));
        }
    }
    Ok(specs)
}

/// Validates `editor` and executes or simulates `<editor> <file_path>` interactively.
///
/// # Errors
///
/// Returns [`PodError`] if `editor` is missing or invalid, or if spawning the editor fails.
pub(crate) fn edit_file_with_editor<W: Write, E: Write>(
    editor: &str,
    file_path: &Path,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let validated_editor = config::validate_editor(editor)?;
    command::exec_editor_with(validated_editor, file_path, simulate, stdout, stderr)
}

/// Expands `@<group>`, `<recipe>`, or `<recipe>/<container>` targets from `context.parameters`, pre-validates all target `.pod` recipes upfront, and executes `pod_action` or `container_action`.
///
/// # Errors
///
/// Returns [`PodError`] if `context.parameters` is empty, target validation or expansion fails, a
/// targeted `.pod` recipe file cannot be read or validated, a container target cannot be resolved,
/// or the lifecycle action fails.
pub(crate) fn execute_lifecycle_action<W, E, P, C>(
    context: &Context,
    pod_action: P,
    container_action: C,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&Recipe, bool, &mut W, &mut E) -> Result<ExecOutcome, PodError>,
    C: FnMut(&Container, &Pod, bool, &mut W, &mut E) -> Result<ExecOutcome, PodError>,
{
    let Some(first) = context.parameters.first() else {
        return Err(PodError::from(CliError::new(CliErrorKind::MissingTarget)));
    };
    if first.contains('/') {
        return execute_container_targets(context, container_action, stdout, stderr);
    }
    execute_pod_targets(context, pod_action, stdout, stderr)
}

/// Validates that `context.parameters` contain no container target slashes and expands `@<group>` and `<recipe>` targets.
///
/// # Errors
///
/// Returns [`PodError`] with [`CliErrorKind::MixedTargets`] if any parameter contains `'/'`, or
/// propagates configuration target expansion errors.
pub(crate) fn expand_pod_targets(context: &Context) -> Result<Vec<String>, PodError> {
    for parameter in &context.parameters {
        if parameter.contains('/') {
            return Err(PodError::from(CliError::with_argument(
                CliErrorKind::MixedTargets,
                parameter,
            )));
        }
    }
    context.config.expand_targets(&context.parameters)
}

/// Formats `prefix` followed by space-separated `targets`, bounded to [`log::MAX_LOG_MESSAGE_BYTES`].
#[must_use]
pub(crate) fn format_bounded_target_list(prefix: &str, targets: &[String]) -> String {
    let mut buffer = String::with_capacity(
        prefix
            .len()
            .saturating_add(targets.len().saturating_mul(16))
            .min(log::MAX_LOG_MESSAGE_BYTES),
    );
    buffer.push_str(string::clamp_utf8_prefix(
        prefix,
        log::MAX_LOG_MESSAGE_BYTES,
    ));
    for (index, target) in targets.iter().enumerate() {
        if buffer.len() >= log::MAX_LOG_MESSAGE_BYTES {
            break;
        }
        if index > 0 {
            buffer.push(' ');
        }
        let remaining = log::MAX_LOG_MESSAGE_BYTES.saturating_sub(buffer.len());
        buffer.push_str(string::clamp_utf8_prefix(target, remaining));
    }
    buffer
}

/// Loads and validates `<recipe_name>.pod` via [`Recipe::inspect`], classifying missing files separately from validation or I/O errors.
#[must_use]
pub(crate) fn inspect_recipe(config: &Config, recipe_name: &str) -> RecipeInspection {
    match Recipe::inspect(config, recipe_name) {
        Ok(recipe) => RecipeInspection::Ok(Box::new(recipe)),
        Err(PodError::Recipe(ref error)) if error.kind == RecipeErrorKind::NotFound => {
            RecipeInspection::NotFound
        }
        Err(_) => RecipeInspection::Error,
    }
}

/// Lists `.pod` filenames in `recipes_path` whose recipe stem is absent from `referenced_recipes`, paired with the total `.pod` file count, or returns `Ok(None)` when `recipes_path` is invalid or missing.
///
/// # Errors
///
/// Returns [`PodError::Io`] if reading an existing valid `recipes_path` directory fails.
pub(crate) fn list_unreferenced_recipes(
    recipes_path: &Path,
    referenced_recipes: &BTreeSet<&str>,
) -> Result<Option<(usize, Vec<String>)>, PodError> {
    if !path::is_valid_directory(recipes_path) {
        return Ok(None);
    }
    let mut files = match fs::list_directory(recipes_path, Some(RECIPE_EXTENSION)) {
        Ok(files) => files,
        Err(PodError::Io(error))
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let total_files = files.len();
    files.retain(|file| {
        let stem = file.strip_suffix(RECIPE_EXTENSION).unwrap_or(file.as_str());
        !referenced_recipes.contains(stem)
    });
    Ok(Some((total_files, files)))
}

/// Verifies that `recipe_name` is registered in `context.config` and loads and validates `<recipe_name>.pod`.
///
/// # Errors
///
/// Returns [`PodError`] if `recipe_name` is not registered in `context.config.recipes.groups`, or
/// if loading or validating `<recipes.path>/<recipe_name>.pod` fails.
pub(crate) fn load_registered_recipe(
    context: &Context,
    recipe_name: &str,
) -> Result<Recipe, PodError> {
    if !context.config.has_recipe(recipe_name) {
        return Err(PodError::from(ConfigError::without_line(
            ConfigErrorKind::RecipeNotFound,
            recipe_name,
        )));
    }
    Recipe::inspect(&context.config, recipe_name)
}

/// Loads and validates all target `.pod` recipes upfront in expansion order.
///
/// # Errors
///
/// Returns [`PodError`] if any target `.pod` recipe file cannot be read or fails validation.
pub(crate) fn load_target_recipes(
    config: &Config,
    targets: &[String],
) -> Result<Vec<Recipe>, PodError> {
    let capacity = collection::bounded_capacity(targets.len(), MAX_COLLECTION_PREALLOC);
    let mut recipes = Vec::with_capacity(capacity);
    for target in targets {
        recipes.push(Recipe::inspect(config, target)?);
    }
    Ok(recipes)
}

/// Extracts the single positional `<recipe>` parameter, validates its segment syntax, and verifies registration in `context.config.recipes.groups`.
///
/// # Errors
///
/// Returns [`PodError`] if no target is provided, extra arguments are present, the target segment
/// is malformed, or the recipe is not registered in `context.config`.
pub(crate) fn require_registered_recipe_name(context: &Context) -> Result<&str, PodError> {
    let target = require_single_parameter(context)?;
    if !string::is_valid_target_segment(target) {
        return Err(PodError::from(CliError::with_argument(
            CliErrorKind::InvalidTarget,
            target,
        )));
    }
    if !context.config.has_recipe(target) {
        return Err(PodError::from(ConfigError::without_line(
            ConfigErrorKind::RecipeNotFound,
            target,
        )));
    }
    Ok(target)
}

/// Extracts the single positional parameter from `context.parameters`.
///
/// # Errors
///
/// Returns [`PodError`] with [`CliErrorKind::MissingTarget`] when empty or
/// [`CliErrorKind::TooManyArguments`] when more than one parameter is present.
pub(crate) fn require_single_parameter(context: &Context) -> Result<&str, PodError> {
    let Some(target) = context.parameters.first() else {
        return Err(PodError::from(CliError::new(CliErrorKind::MissingTarget)));
    };
    if let Some(extra) = context.parameters.get(1) {
        return Err(PodError::from(CliError::with_argument(
            CliErrorKind::TooManyArguments,
            extra,
        )));
    }
    Ok(target)
}

/// Loads target recipes, resolves each container specification to its 0-based container index, and deduplicates `(recipe_name, container_index)` pairs in first-appearance order.
///
/// # Errors
///
/// Returns [`PodError`] if loading or validating a target recipe fails or any container
/// specification cannot be resolved.
pub(crate) fn resolve_container_targets<'a>(
    config: &Config,
    specs: &[(&'a str, &'a str)],
) -> Result<ResolvedContainerTargets<'a>, PodError> {
    let capacity = collection::bounded_capacity(specs.len(), MAX_COLLECTION_PREALLOC);
    let mut recipes = BTreeMap::new();
    let mut targets = Vec::with_capacity(capacity);
    let mut seen = BTreeSet::new();
    for &(recipe_name, container_spec) in specs {
        let recipe = load_or_get_recipe(&mut recipes, config, recipe_name)?;
        let container_index = recipe.resolve_container_index(container_spec)?;
        if seen.insert((recipe_name, container_index)) {
            targets.push((recipe_name, container_index));
        }
    }
    Ok(ResolvedContainerTargets { recipes, targets })
}

/// Resolves target recipe names from `context.parameters` or all configured recipes in `context.config`.
///
/// # Errors
///
/// Returns [`PodError`] if expanding `context.parameters` against `context.config.recipes.groups` fails.
pub(crate) fn resolve_target_recipes(context: &Context) -> Result<Vec<Cow<'_, str>>, PodError> {
    if !context.parameters.is_empty() {
        let expanded = context.config.expand_targets(&context.parameters)?;
        let capacity = collection::bounded_capacity(expanded.len(), MAX_COLLECTION_PREALLOC);
        let mut names = Vec::with_capacity(capacity);
        for target in expanded {
            names.push(Cow::Owned(target));
        }
        return Ok(names);
    }
    let recipes = context.config.get_recipes();
    let capacity = collection::bounded_capacity(recipes.len(), MAX_COLLECTION_PREALLOC);
    let mut names = Vec::with_capacity(capacity);
    for recipe in recipes {
        names.push(Cow::Borrowed(recipe));
    }
    Ok(names)
}

/// Splits `target` on an optional `'/'` separator and validates `<recipe>` and `<container>` segments when `'/'` is present.
///
/// When `'/'` is absent, returns `Ok((target, None))` without restricting `target` to lowercase
/// recipe identifiers so callers such as `connect` can accept unmanaged container names.
///
/// # Errors
///
/// Returns [`PodError`] with [`CliErrorKind::InvalidTarget`] when `'/'` is present and either
/// segment is empty or invalid.
pub(crate) fn split_recipe_container_spec(target: &str) -> Result<(&str, Option<&str>), PodError> {
    if let Some((recipe_name, container_spec)) = target.split_once('/') {
        if !string::is_valid_target_segment(recipe_name)
            || !string::is_valid_target_segment(container_spec)
        {
            return Err(PodError::from(CliError::with_argument(
                CliErrorKind::InvalidTarget,
                target,
            )));
        }
        return Ok((recipe_name, Some(container_spec)));
    }
    Ok((target, None))
}

/// Resolves, deduplicates, and executes `container_action` across explicit `<recipe>/<container>` targets.
fn execute_container_targets<W, E, C>(
    context: &Context,
    mut container_action: C,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    C: FnMut(&Container, &Pod, bool, &mut W, &mut E) -> Result<ExecOutcome, PodError>,
{
    let specs = collect_container_specs(context)?;
    if log::is_debug_enabled() {
        log::write_debug(
            stderr,
            &format_bounded_target_list("Targets   - ", &context.parameters),
        );
    }
    let resolved = resolve_container_targets(&context.config, &specs)?;
    let simulate = context.is_simulated();
    let mut outcome = ExecOutcome::Succeeded;
    for &(recipe_name, container_index) in &resolved.targets {
        let Some(recipe) = resolved.recipes.get(recipe_name) else {
            continue;
        };
        let Some(container) = recipe.containers.get(container_index) else {
            continue;
        };
        outcome = outcome.combine(container_action(
            container,
            &recipe.pod,
            simulate,
            stdout,
            stderr,
        )?);
    }
    Ok(outcome)
}

/// Expands `@<group>` and `<recipe>` targets, pre-validates all recipes upfront, and executes `pod_action` for each recipe.
fn execute_pod_targets<W, E, P>(
    context: &Context,
    mut pod_action: P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&Recipe, bool, &mut W, &mut E) -> Result<ExecOutcome, PodError>,
{
    let targets = expand_pod_targets(context)?;
    let recipes = load_target_recipes(&context.config, &targets)?;
    let simulate = context.is_simulated();
    let mut outcome = ExecOutcome::Succeeded;
    for recipe in &recipes {
        outcome = outcome.combine(pod_action(recipe, simulate, stdout, stderr)?);
    }
    Ok(outcome)
}

/// Returns the cached [`Recipe`] for `recipe_name` or loads, validates, and caches it.
fn load_or_get_recipe<'a, 'b>(
    recipes: &'b mut BTreeMap<&'a str, Recipe>,
    config: &Config,
    recipe_name: &'a str,
) -> Result<&'b Recipe, PodError> {
    match recipes.entry(recipe_name) {
        Entry::Occupied(entry) => Ok(entry.into_mut()),
        Entry::Vacant(entry) => {
            let recipe = Recipe::inspect(config, recipe_name)?;
            Ok(entry.insert(recipe))
        }
    }
}

#[cfg(test)]
#[path = "targets_tests.rs"]
mod tests;
