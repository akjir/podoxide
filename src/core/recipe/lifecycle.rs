// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Recipe-level Podman lifecycle orchestration (`create`, `start`, `stop`, `remove`, `up`, `down`, `restart`, `reload`).

use std::borrow::Cow;
use std::io::Write;

use crate::core::container::{self, validation as container_validation};
use crate::core::pod::validation as pod_validation;
use crate::core::update::ContainerPullRecord;
use crate::error::{PodError, RecipeError};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman;
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use super::Recipe;

/// Creates `recipe.pod` and all `recipe.containers` in `1..N` order, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn create<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_create(recipe)?;
    create_validated(recipe, None, simulate, stdout, stderr)
}

/// Stops and removes `recipe.containers` (in reverse `N..1` order) and `recipe.pod`, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn down<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_containers(recipe)?;
    let stop_outcome = stop_validated(recipe, simulate, stdout, stderr)?;
    let remove_outcome = remove_validated(recipe, simulate, stdout, stderr)?;
    Ok(stop_outcome.combine(remove_outcome))
}

/// Stops and removes `recipe.containers` and `recipe.pod`, then recreates `recipe.pod` and creates and starts `recipe.containers`, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn reload<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_create(recipe)?;
    reload_validated_with_images(recipe, None, simulate, stdout, stderr)
}

/// Removes `recipe.containers` in reverse `N..1` order followed by `recipe.pod`, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn remove<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_containers(recipe)?;
    remove_validated(recipe, simulate, stdout, stderr)
}

/// Stops `recipe.containers` and `recipe.pod` and starts `recipe.containers` in place, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn restart<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_containers(recipe)?;
    let stop_outcome = stop_validated(recipe, simulate, stdout, stderr)?;
    let start_outcome = start_validated(recipe, simulate, stdout, stderr)?;
    Ok(stop_outcome.combine(start_outcome))
}

/// Starts all `recipe.containers` in `1..N` order, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if pod validation, stream writing, or Podman execution fails.
pub fn start<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_containers(recipe)?;
    start_validated(recipe, simulate, stdout, stderr)
}

/// Stops `recipe.containers` in reverse `N..1` order followed by `recipe.pod`, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn stop<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_containers(recipe)?;
    stop_validated(recipe, simulate, stdout, stderr)
}

/// Creates `recipe.pod` and all `recipe.containers` and starts `recipe.containers` in `1..N` order, writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn up<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_recipe_create(recipe)?;
    up_validated(recipe, None, simulate, stdout, stderr)
}

/// Reloads an already validated `recipe`, reusing pre-resolved image references from `pull_records` when supplied.
pub(super) fn reload_validated_with_images<W: Write, E: Write>(
    recipe: &Recipe,
    pull_records: Option<&[ContainerPullRecord]>,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    reload_validated_with_checks(
        recipe,
        pull_records,
        simulate,
        |container_name| simulate || podman::container_exists(container_name),
        |pod_name| simulate || podman::pod_exists(pod_name),
        stdout,
        stderr,
    )
}

/// Reloads `recipe` using injectable container and pod existence checks, skipping absent resources during teardown and aborting before `up` if tearing down an existing resource fails.
#[cfg(test)]
pub(super) fn reload_with_checks<W, E, C, P>(
    recipe: &Recipe,
    simulate: bool,
    container_exists: C,
    pod_exists: P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    C: FnMut(&str) -> bool,
    P: FnMut(&str) -> bool,
{
    validate_recipe_create(recipe)?;
    reload_validated_with_checks(
        recipe,
        None,
        simulate,
        container_exists,
        pod_exists,
        stdout,
        stderr,
    )
}

/// Validates `recipe.pod` once and each container once before executing pod creation lifecycles without allocating image strings.
pub(super) fn validate_recipe_create(recipe: &Recipe) -> Result<(), RecipeError> {
    recipe.pod.validate_create()?;
    container_validation::validate_optional_registry(&recipe.pod.registry, recipe.pod.line)?;
    for item in &recipe.containers {
        container_validation::validate_container_create_for_validated_pod(item, &recipe.pod)?;
    }
    Ok(())
}

/// Validates `recipe.pod` and every container once for creation lifecycles and returns each container's resolved image reference.
pub(super) fn validate_recipe_create_images(
    recipe: &Recipe,
) -> Result<Vec<Cow<'_, str>>, RecipeError> {
    recipe.pod.validate_create()?;
    container_validation::validate_optional_registry(&recipe.pod.registry, recipe.pod.line)?;
    let capacity = collection::bounded_capacity(recipe.containers.len(), MAX_COLLECTION_PREALLOC);
    let mut images = Vec::with_capacity(capacity);
    for item in &recipe.containers {
        container_validation::validate_container_create_for_validated_pod(item, &recipe.pod)?;
        images.push(container_validation::resolve_image_reference(
            item,
            &recipe.pod,
        ));
    }
    Ok(images)
}

/// Creates `recipe.pod` and all `recipe.containers` assuming [`validate_recipe_create`] already succeeded, reusing pre-resolved images when supplied.
fn create_validated<W: Write, E: Write>(
    recipe: &Recipe,
    pull_records: Option<&[ContainerPullRecord]>,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = recipe.pod.create_validated(simulate, stdout, stderr)?;
    if outcome == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    for (index, item) in recipe.containers.iter().enumerate() {
        let step = match pull_records.and_then(|records| records.get(index)) {
            Some(record) => container::create_validated_with_image(
                item,
                &recipe.pod,
                &record.image,
                simulate,
                stdout,
                stderr,
            )?,
            None => container::create_validated(item, &recipe.pod, simulate, stdout, stderr)?,
        };
        outcome = outcome.combine(step);
    }
    Ok(outcome)
}

/// Reloads an already validated `recipe` using injectable container and pod existence checks.
fn reload_validated_with_checks<W, E, C, P>(
    recipe: &Recipe,
    pull_records: Option<&[ContainerPullRecord]>,
    simulate: bool,
    mut container_exists: C,
    mut pod_exists: P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    C: FnMut(&str) -> bool,
    P: FnMut(&str) -> bool,
{
    let existing_containers: Vec<bool> = recipe
        .containers
        .iter()
        .map(|item| container_exists(&item.name))
        .collect();
    let existing_pod = pod_exists(&recipe.pod.id);
    let stop_outcome = stop_existing_resources(
        recipe,
        &existing_containers,
        existing_pod,
        simulate,
        stdout,
        stderr,
    )?;
    let remove_outcome = remove_existing_resources(
        recipe,
        &existing_containers,
        existing_pod,
        simulate,
        stdout,
        stderr,
    )?;
    if stop_outcome.combine(remove_outcome) == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    up_validated(recipe, pull_records, simulate, stdout, stderr)
}

/// Removes existing containers in reverse `N..1` order followed by `recipe.pod` when present.
fn remove_existing_resources<W: Write, E: Write>(
    recipe: &Recipe,
    existing_containers: &[bool],
    existing_pod: bool,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = ExecOutcome::Succeeded;
    for (item, &exists) in recipe.containers.iter().zip(existing_containers).rev() {
        if exists {
            let step = container::remove_validated(item, simulate, stdout, stderr)?;
            outcome = outcome.combine(step);
        }
    }
    if existing_pod {
        let pod_step = recipe.pod.remove_validated(simulate, stdout, stderr)?;
        outcome = outcome.combine(pod_step);
    }
    Ok(outcome)
}

/// Removes all `recipe.containers` and `recipe.pod` assuming container and pod IDs are validated.
fn remove_validated<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = ExecOutcome::Succeeded;
    for item in recipe.containers.iter().rev() {
        let step = container::remove_validated(item, simulate, stdout, stderr)?;
        outcome = outcome.combine(step);
    }
    let pod_outcome = recipe.pod.remove_validated(simulate, stdout, stderr)?;
    Ok(outcome.combine(pod_outcome))
}

/// Starts all `recipe.containers` assuming container names are validated.
fn start_validated<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = ExecOutcome::Succeeded;
    for item in &recipe.containers {
        let step = container::start_validated(item, simulate, stdout, stderr)?;
        outcome = outcome.combine(step);
    }
    Ok(outcome)
}

/// Stops existing containers in reverse `N..1` order followed by `recipe.pod` when present.
fn stop_existing_resources<W: Write, E: Write>(
    recipe: &Recipe,
    existing_containers: &[bool],
    existing_pod: bool,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = ExecOutcome::Succeeded;
    for (item, &exists) in recipe.containers.iter().zip(existing_containers).rev() {
        if exists {
            let step = container::stop_validated(item, simulate, stdout, stderr)?;
            outcome = outcome.combine(step);
        }
    }
    if existing_pod {
        let pod_step = recipe.pod.stop_validated(simulate, stdout, stderr)?;
        outcome = outcome.combine(pod_step);
    }
    Ok(outcome)
}

/// Stops all `recipe.containers` and `recipe.pod` assuming container and pod IDs are validated.
fn stop_validated<W: Write, E: Write>(
    recipe: &Recipe,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let mut outcome = ExecOutcome::Succeeded;
    for item in recipe.containers.iter().rev() {
        let step = container::stop_validated(item, simulate, stdout, stderr)?;
        outcome = outcome.combine(step);
    }
    let pod_outcome = recipe.pod.stop_validated(simulate, stdout, stderr)?;
    Ok(outcome.combine(pod_outcome))
}

/// Creates and starts all resources in `recipe` assuming [`validate_recipe_create`] already succeeded.
fn up_validated<W: Write, E: Write>(
    recipe: &Recipe,
    pull_records: Option<&[ContainerPullRecord]>,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let create_outcome = create_validated(recipe, pull_records, simulate, stdout, stderr)?;
    if create_outcome == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    let start_outcome = start_validated(recipe, simulate, stdout, stderr)?;
    Ok(create_outcome.combine(start_outcome))
}

/// Validates `recipe.pod.id` and all container names in `recipe.containers` before executing container lifecycle commands.
fn validate_recipe_containers(recipe: &Recipe) -> Result<(), RecipeError> {
    pod_validation::validate_pod_id(&recipe.pod)?;
    for item in &recipe.containers {
        container_validation::validate_container_name(item)?;
    }
    Ok(())
}
