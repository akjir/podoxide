// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Container cached `podman pull` and stale-container update detection.

use std::borrow::Cow;
use std::io::Write;

use crate::core::pod::Pod;
use crate::core::update::{
    self, ContainerPullRecord, ContainerUpdateResult, PullCache, PullRunner, UpdateAction,
    UpdateRunners,
};
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{PullOutcome, PullResult};
use crate::io::log;
use super::{Container, lifecycle, validation};

/// Upgrades [`PullOutcome::UpToDate`] to [`PullOutcome::Updated`] when `container_name` runs an older image ID than `image_reference`.
#[must_use]
pub(crate) fn detect_stale_container_image<C, I>(
    container_name: &str,
    image_reference: &str,
    outcome: PullOutcome,
    cache: &mut PullCache,
    query_container_image: &mut C,
    query_image: &mut I,
) -> PullOutcome
where
    C: FnMut(&str) -> Option<String>,
    I: FnMut(&str) -> Option<String>,
{
    if outcome != PullOutcome::UpToDate {
        return outcome;
    }
    let Some(container_image_id) = query_container_image(container_name) else {
        return PullOutcome::UpToDate;
    };
    let Some(target_image_id) = cache.image_id(image_reference, query_image) else {
        return PullOutcome::UpToDate;
    };
    if container_image_id != target_image_id {
        return PullOutcome::Updated;
    }
    PullOutcome::UpToDate
}

/// Pulls an already validated `image_reference` for `container_name` using `runner` to avoid duplicate pulls per unique image reference.
pub(crate) fn pull_resolved_with_cache<W, E, P>(
    container_name: &str,
    image_reference: Cow<'_, str>,
    indent: &str,
    simulate: bool,
    runner: &mut PullRunner<'_, P>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ContainerPullRecord, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
{
    let mut prefix = update::format_pull_prefix(container_name, &image_reference, indent, simulate);
    let outcome = if let Some(cached_outcome) = runner.cache.get_outcome(&image_reference) {
        prefix.push_str(cached_outcome.spinner_suffix());
        log::write_print(stdout, &prefix);
        cached_outcome
    } else {
        let fresh = (runner.pull_image)(&image_reference, &prefix, simulate, stdout, stderr)?;
        runner.cache.record_pull(&image_reference, &fresh);
        fresh.outcome
    };
    Ok(ContainerPullRecord {
        container_name: container_name.to_owned(),
        image: image_reference.into_owned(),
        outcome,
    })
}

/// Pulls the latest image for `container` using `runner` to avoid duplicate pulls per unique image reference.
pub(crate) fn pull_with_cache<W, E, P>(
    container: &Container,
    pod: &Pod,
    indent: &str,
    simulate: bool,
    runner: &mut PullRunner<'_, P>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ContainerPullRecord, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
{
    let image_reference = validation::validate_container_pull(container, pod)?;
    pull_resolved_with_cache(
        &container.name,
        image_reference,
        indent,
        simulate,
        runner,
        stdout,
        stderr,
    )
}

/// Pulls the latest image for `container` via `runners`, detects stale container image IDs, and reloads when updated.
pub(crate) fn update_with_cache<W, E, P, C, I>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    runners: &mut UpdateRunners<'_, P, C, I>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ContainerUpdateResult, PodError>
where
    W: Write,
    E: Write,
    P: FnMut(&str, &str, bool, &mut W, &mut E) -> Result<PullResult, PodError>,
    C: FnMut(&str) -> Option<String>,
    I: FnMut(&str) -> Option<String>,
{
    let image_reference = validation::validate_container_create_with_image(container, pod)?;
    let mut pull_runner = PullRunner {
        cache: runners.cache,
        pull_image: runners.pull_image,
    };
    let mut record = pull_resolved_with_cache(
        &container.name,
        image_reference,
        "",
        simulate,
        &mut pull_runner,
        stdout,
        stderr,
    )?;
    let previous_outcome = record.outcome;
    record.outcome = detect_stale_container_image(
        &container.name,
        &record.image,
        record.outcome,
        runners.cache,
        runners.query_container_image,
        runners.query_image,
    );
    if previous_outcome == PullOutcome::UpToDate && record.outcome == PullOutcome::Updated {
        update::log_stale_container_notice(stdout, "", &container.name);
    }
    let action = apply_update_action(
        container,
        pod,
        &record.image,
        record.outcome,
        simulate,
        stdout,
        stderr,
    )?;
    Ok(ContainerUpdateResult { action, record })
}

/// Applies the post-pull lifecycle action (`reload`, up-to-date message, or failure notice) for an already validated `container`.
fn apply_update_action<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    resolved_image: &str,
    outcome: PullOutcome,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<UpdateAction, PodError> {
    match outcome {
        PullOutcome::Failed => {
            log_container_update_failed(&container.name, stdout);
            Ok(UpdateAction::Failed)
        }
        PullOutcome::Simulated => {
            let _ = lifecycle::reload_validated_with_image(
                container,
                pod,
                Some(resolved_image),
                true,
                stdout,
                stderr,
            )?;
            Ok(UpdateAction::Simulated)
        }
        PullOutcome::UpToDate => {
            log::write_print(
                stdout,
                &format!("Container '{}' is up to date.", container.name),
            );
            Ok(UpdateAction::UpToDate)
        }
        PullOutcome::Updated => {
            reload_updated_container(container, pod, resolved_image, simulate, stdout, stderr)
        }
    }
}

/// Emits the container update failure notice for `container_name` to `stdout`.
fn log_container_update_failed<W: Write>(container_name: &str, stdout: &mut W) {
    log::write_print(
        stdout,
        &format!("Container '{container_name}' update failed."),
    );
}

/// Reloads an already validated `container` after an image update, logging failure when teardown or recreation fails.
fn reload_updated_container<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    resolved_image: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<UpdateAction, PodError> {
    let reload_outcome = lifecycle::reload_validated_with_image(
        container,
        pod,
        Some(resolved_image),
        simulate,
        stdout,
        stderr,
    )?;
    if reload_outcome == ExecOutcome::Failed {
        log_container_update_failed(&container.name, stdout);
        return Ok(UpdateAction::Failed);
    }
    Ok(UpdateAction::Reloaded)
}
