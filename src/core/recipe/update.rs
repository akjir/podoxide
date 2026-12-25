// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Recipe-level image pulling, shared pull caching, stale-container detection, and conditional pod reload.

use std::borrow::Cow;
use std::io::Write;

use crate::core::container::{self, validation as container_validation};
use crate::core::pod::validation as pod_validation;
use crate::core::update::{
    self, ContainerPullRecord, IndentedWriter, POD_INDENT, PodUpdateResult, PullCache, PullRunner,
    UpdateAction, UpdateRunners,
};
use crate::error::{PodError, RecipeError};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{PullOutcome, PullResult};
use crate::io::log;
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use super::{Recipe, lifecycle};

/// Pulls the latest images for all `recipe.containers` in `1..N` order using `cache` and `pull_image` without reloading the pod.
pub(crate) fn pull_with_cache<W, E, P>(
    recipe: &Recipe,
    simulate: bool,
    cache: &mut PullCache,
    pull_image: &mut P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PodUpdateResult, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
{
    let images = validate_recipe_pull(recipe)?;
    let containers =
        pull_containers_with_cache(recipe, images, simulate, cache, pull_image, stdout, stderr)?;
    let action = derive_pull_action(&containers, simulate, false);
    Ok(PodUpdateResult {
        action,
        containers,
        pod_id: recipe.pod.id.clone(),
        pod_name: recipe.pod.name.clone(),
    })
}

/// Pulls the latest images for `recipe.containers` via `runners`, detects stale container image IDs, and reloads the pod when needed.
pub(crate) fn update_with_cache<W, E, P, C, I>(
    recipe: &Recipe,
    simulate: bool,
    runners: &mut UpdateRunners<'_, P, C, I>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PodUpdateResult, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
    C: FnMut(&str) -> Option<String>,
    I: FnMut(&str) -> Option<String>,
{
    let images = lifecycle::validate_recipe_create_images(recipe)?;
    let mut containers = pull_containers_with_cache(
        recipe,
        images,
        simulate,
        runners.cache,
        runners.pull_image,
        stdout,
        stderr,
    )?;
    let has_failed_pull = containers
        .iter()
        .any(|record| record.outcome == PullOutcome::Failed);
    if !has_failed_pull {
        mark_stale_containers(&mut containers, runners, stdout);
    }
    let action = apply_pod_update_action(recipe, &containers, simulate, stdout, stderr)?;
    Ok(PodUpdateResult {
        action,
        containers,
        pod_id: recipe.pod.id.clone(),
        pod_name: recipe.pod.name.clone(),
    })
}

/// Executes the post-pull pod lifecycle action (indented reload, up-to-date message, or failure notice).
fn apply_pod_update_action<W: Write, E: Write>(
    recipe: &Recipe,
    containers: &[ContainerPullRecord],
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<UpdateAction, PodError> {
    match derive_pull_action(containers, simulate, true) {
        UpdateAction::Failed => {
            log_pod_update_failed(recipe, stdout);
            Ok(UpdateAction::Failed)
        }
        UpdateAction::Reloaded | UpdateAction::Updated => {
            reload_updated_pod(recipe, containers, simulate, stdout, stderr)
        }
        UpdateAction::Simulated => {
            let mut indented = IndentedWriter::new(stdout, POD_INDENT);
            let _ = lifecycle::reload_validated_with_images(
                recipe,
                Some(containers),
                true,
                &mut indented,
                stderr,
            )?;
            Ok(UpdateAction::Simulated)
        }
        UpdateAction::UpToDate => {
            log::write_print(
                stdout,
                &format!(
                    "{POD_INDENT}Pod '{}' ('{}') is up to date.",
                    recipe.pod.name, recipe.pod.id
                ),
            );
            Ok(UpdateAction::UpToDate)
        }
    }
}

/// Derives the pod-level [`UpdateAction`] from per-container pull outcomes and `simulate` mode.
#[must_use]
fn derive_pull_action(
    containers: &[ContainerPullRecord],
    simulate: bool,
    for_reload: bool,
) -> UpdateAction {
    if containers.is_empty() {
        return if simulate {
            UpdateAction::Simulated
        } else {
            UpdateAction::UpToDate
        };
    }
    let mut any_failed = false;
    let mut any_updated = false;
    for record in containers {
        match record.outcome {
            PullOutcome::Failed => any_failed = true,
            PullOutcome::Simulated => return UpdateAction::Simulated,
            PullOutcome::UpToDate => {}
            PullOutcome::Updated => any_updated = true,
        }
    }
    if any_failed {
        return UpdateAction::Failed;
    }
    if any_updated {
        return if for_reload {
            UpdateAction::Reloaded
        } else {
            UpdateAction::Updated
        };
    }
    UpdateAction::UpToDate
}

/// Emits the indented pod update failure notice for `recipe` to `stdout`.
fn log_pod_update_failed<W: Write>(recipe: &Recipe, stdout: &mut W) {
    log::write_print(
        stdout,
        &format!(
            "{POD_INDENT}Pod '{}' ('{}') update failed.",
            recipe.pod.name, recipe.pod.id
        ),
    );
}

/// Upgrades up-to-date container records whose running container uses an older image ID than the target image.
fn mark_stale_containers<W, P, C, I>(
    containers: &mut [ContainerPullRecord],
    runners: &mut UpdateRunners<'_, P, C, I>,
    stdout: &mut W,
) where
    W: Write,
    C: FnMut(&str) -> Option<String>,
    I: FnMut(&str) -> Option<String>,
{
    for record in containers {
        let previous_outcome = record.outcome;
        record.outcome = container::detect_stale_container_image(
            &record.container_name,
            &record.image,
            record.outcome,
            runners.cache,
            runners.query_container_image,
            runners.query_image,
        );
        if previous_outcome == PullOutcome::UpToDate && record.outcome == PullOutcome::Updated {
            update::log_stale_container_notice(stdout, POD_INDENT, &record.container_name);
        }
    }
}

/// Prints the pod header and pulls pre-validated `images` for `recipe.containers` in `1..N` order using `cache` and `pull_image`.
fn pull_containers_with_cache<W, E, P>(
    recipe: &Recipe,
    images: Vec<Cow<'_, str>>,
    simulate: bool,
    cache: &mut PullCache,
    pull_image: &mut P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<Vec<ContainerPullRecord>, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
{
    log::write_print(
        stdout,
        &format!("Update pod '{}' ('{}') ...", recipe.pod.name, recipe.pod.id),
    );
    let capacity = collection::bounded_capacity(recipe.containers.len(), MAX_COLLECTION_PREALLOC);
    let mut records = Vec::with_capacity(capacity);
    let mut runner = PullRunner { cache, pull_image };
    for (item, image_reference) in recipe.containers.iter().zip(images) {
        let record = container::pull_resolved_with_cache(
            &item.name,
            image_reference,
            POD_INDENT,
            simulate,
            &mut runner,
            stdout,
            stderr,
        )?;
        records.push(record);
    }
    Ok(records)
}

/// Reloads an already validated `recipe` under indented output after image updates, logging failure when teardown or recreation fails.
fn reload_updated_pod<W: Write, E: Write>(
    recipe: &Recipe,
    containers: &[ContainerPullRecord],
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<UpdateAction, PodError> {
    let mut indented = IndentedWriter::new(stdout, POD_INDENT);
    let reload_outcome = lifecycle::reload_validated_with_images(
        recipe,
        Some(containers),
        simulate,
        &mut indented,
        stderr,
    )?;
    if reload_outcome == ExecOutcome::Failed {
        log_pod_update_failed(recipe, stdout);
        return Ok(UpdateAction::Failed);
    }
    Ok(UpdateAction::Reloaded)
}

/// Validates `recipe.pod.id`, `recipe.pod.registry`, and all `recipe.containers` before pulling container images, returning each container's resolved image reference.
fn validate_recipe_pull(recipe: &Recipe) -> Result<Vec<Cow<'_, str>>, RecipeError> {
    pod_validation::validate_pod_id(&recipe.pod)?;
    container_validation::validate_optional_registry(&recipe.pod.registry, recipe.pod.line)?;
    let capacity = collection::bounded_capacity(recipe.containers.len(), MAX_COLLECTION_PREALLOC);
    let mut images = Vec::with_capacity(capacity);
    for item in &recipe.containers {
        images.push(
            container_validation::validate_container_pull_for_validated_pod(item, &recipe.pod)?,
        );
    }
    Ok(images)
}
