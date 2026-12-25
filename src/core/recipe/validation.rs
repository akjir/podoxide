// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Semantic validation for parsed `.pod` recipes, port publish specifications, pod options, and commands.

use std::collections::{BTreeMap, BTreeSet};

use crate::core::config::Config;
use crate::core::container::{Container, validation as container_validation};
use crate::core::pod::{Pod, PodCommand, validation as pod_validation};
use crate::error::{RecipeError, RecipeErrorKind};
use crate::io::log;
use crate::utilities::{path, string};
use super::{Recipe, tokenizer};

/// Evaluates whether `(key, command)` is a populated, well-formed command entry matching [`Recipe::inspect`].
#[must_use]
pub(crate) fn is_valid_pod_command(key: &str, command: &PodCommand) -> bool {
    string::is_valid_identifier(key)
        && key == command.name
        && string::is_valid_text(&command.container)
        && tokenizer::validate_execute_syntax(&command.execute, key, 0).is_ok()
        && (command.description.is_empty() || string::is_valid_text(&command.description))
        && command.user.as_deref().is_none_or(string::is_valid_token)
}

/// Validates a [`PodCommand`] entry and returns its tokenized `execute` argument list.
///
/// # Errors
///
/// Returns [`RecipeError`] with [`RecipeErrorKind::InvalidCommand`] if any field is missing or
/// invalid or if `command.execute` fails tokenization or program validation.
pub(crate) fn validate_pod_command_tokens(
    key: &str,
    command: &PodCommand,
    line: usize,
) -> Result<Vec<String>, RecipeError> {
    validate_pod_command_fields(key, command, line)?;
    tokenizer::validate_execute_tokens(&command.execute, &command.name, line)
}

/// Validates required pod and container fields, applies default pod paths, and resolves container names.
pub(super) fn validate_recipe_inner(
    recipe: &mut Recipe,
    config: &Config,
    file_name: &str,
) -> Result<(), RecipeError> {
    if !recipe.has_pod || recipe.pod.id.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::MissingPodBlock,
            recipe.pod.line,
            file_name,
        ));
    }
    validate_pod_fields(&mut recipe.pod, config, file_name)?;
    if recipe.containers.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::MissingContainersBlock,
            recipe.pod.line,
            file_name,
        ));
    }
    validate_and_resolve_containers(&mut recipe.containers, &recipe.pod)?;
    validate_command_targets(recipe)
}

/// Validates `pod.path` or populates it from `<config.pods.path>/<pod.id>` when omitted.
fn resolve_pod_path(pod: &mut Pod, config: &Config, file_name: &str) -> Result<(), RecipeError> {
    let used_fallback = pod.path.as_os_str().is_empty();
    if used_fallback {
        if config.pods.path.as_os_str().is_empty() {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::MissingPodPath,
                pod.line,
                file_name,
            ));
        }
        if !path::is_valid_directory(&config.pods.path) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidPath,
                pod.line,
                &path::sanitize_path_token(&config.pods.path),
            ));
        }
        pod.path = path::build_full_path(&config.pods.path, &pod.id, "");
    }
    if !path::is_valid_directory(&pod.path) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidPath,
            pod.line,
            &path::sanitize_path_token(&pod.path),
        ));
    }
    if used_fallback && log::is_debug_enabled() {
        log::debug(&format!(
            "No pod path in recipe '{file_name}' set. Path '{}' used.",
            pod.path.display()
        ));
    }
    Ok(())
}

/// Resolves container names, validates each container and its resolved image, and rejects duplicate container names.
fn validate_and_resolve_containers(
    containers: &mut [Container],
    pod: &Pod,
) -> Result<(), RecipeError> {
    let mut seen_names = BTreeSet::new();
    for (index, container) in containers.iter_mut().enumerate() {
        container.ensure_name(&pod.id, index + 1)?;
        container.validate()?;
        container_validation::validate_resolved_image(container, pod)?;
        if !seen_names.insert(container.name.as_str()) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidContainerName,
                container.line,
                &container.name,
            ));
        }
    }
    Ok(())
}

/// Verifies that every `command.container` reference in `recipe.pod.commands` resolves to a declared container.
fn validate_command_targets(recipe: &Recipe) -> Result<(), RecipeError> {
    for command in recipe.pod.commands.values() {
        let Err(mut error) = recipe.resolve_container_index(&command.container) else {
            continue;
        };
        let line = if command.container_line > 0 {
            command.container_line
        } else if command.line > 0 {
            command.line
        } else {
            recipe.pod.line
        };
        error.line = (line > 0).then_some(line);
        if command.container_line > 0 {
            error = error.with_arg_index(1);
        }
        return Err(error);
    }
    Ok(())
}

/// Validates a single [`PodCommand`] entry inside `pod.commands`, requiring non-empty `container` and `execute`.
fn validate_pod_command(
    key: &str,
    command: &PodCommand,
    pod_line: usize,
) -> Result<(), RecipeError> {
    let line = if command.line == 0 {
        pod_line
    } else {
        command.line
    };
    validate_pod_command_fields(key, command, line)?;
    tokenizer::validate_execute_syntax(&command.execute, key, line)
}

/// Validates all non-tokenized fields (`key`/`name`, `container`, `execute`, `description`, and `user`) of a [`PodCommand`].
fn validate_pod_command_fields(
    key: &str,
    command: &PodCommand,
    line: usize,
) -> Result<(), RecipeError> {
    if !string::is_valid_identifier(key) || key != command.name {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            key,
        ));
    }
    if command.container.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            key,
        ));
    }
    if !string::is_valid_text(&command.container) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            &command.container,
        ));
    }
    if command.execute.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            key,
        ));
    }
    if !string::is_valid_text(&command.execute) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            &command.execute,
        ));
    }
    if !command.description.is_empty() && !string::is_valid_text(&command.description) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            &command.description,
        ));
    }
    if let Some(user) = &command.user
        && !string::is_valid_token(user)
    {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            user,
        ));
    }
    Ok(())
}

/// Validates all [`PodCommand`] entries in `pod.commands`.
fn validate_pod_commands(
    commands: &BTreeMap<String, PodCommand>,
    pod_line: usize,
) -> Result<(), RecipeError> {
    for (key, command) in commands {
        validate_pod_command(key, command, pod_line)?;
    }
    Ok(())
}

/// Validates pod fields (`id`, `name`, `description`, `registry`, `commands`, `publish`, `options`, and `path`).
fn validate_pod_fields(pod: &mut Pod, config: &Config, file_name: &str) -> Result<(), RecipeError> {
    if !string::is_valid_pod_or_container_name(&pod.id) {
        if string::contains_control_or_bidi(&pod.id) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidPodId,
                pod.line,
                &pod.id,
            ));
        }
        let normalized_id = string::normalize_name(&pod.id);
        if !string::is_valid_pod_or_container_name(&normalized_id) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidPodId,
                pod.line,
                &pod.id,
            ));
        }
        pod.id = normalized_id;
    }

    validate_pod_name(pod, file_name)?;

    if !pod.description.is_empty() && !string::is_valid_text(&pod.description) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidDescription,
            pod.line,
            &pod.description,
        ));
    }
    if pod.registry.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::MissingPodRegistry,
            pod.line,
            file_name,
        ));
    }
    if !container_validation::is_valid_registry_value(&pod.registry) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidRegistry,
            pod.line,
            &pod.registry,
        ));
    }

    validate_pod_commands(&pod.commands, pod.line)?;
    pod_validation::validate_pod_publish(&pod.publish, pod.line)?;
    pod_validation::validate_pod_options(&pod.options, pod.line)?;
    resolve_pod_path(pod, config, file_name)
}

/// Validates and trims `pod.name`, distinguishing missing names from whitespace/control-character names.
fn validate_pod_name(pod: &mut Pod, file_name: &str) -> Result<(), RecipeError> {
    if pod.name.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::MissingPodName,
            pod.line,
            file_name,
        ));
    }
    if !string::is_valid_text(&pod.name) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidPodName,
            pod.line,
            &pod.name,
        ));
    }
    let trimmed_name = pod.name.trim();
    if pod.name.len() != trimmed_name.len() {
        pod.name = trimmed_name.to_owned();
    }
    Ok(())
}
