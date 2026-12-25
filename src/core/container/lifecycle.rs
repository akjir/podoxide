// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Podman container lifecycle orchestration (`create`, `start`, `stop`, `remove`, `up`, `down`, `restart`, `reload`).

use std::io::Write;

use crate::core::pod::Pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{self, CreateContainer};
use super::{Container, validation, volume};

/// Injectable runtime existence checks for container reload execution.
struct ReloadChecks<C, P> {
    container_exists: C,
    pod_exists: P,
}

/// Creates `container` in Podman (`podman create`), creating `pod` first if it does not exist, and writes command output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if validation, volume resolution, stream writing, or Podman execution fails.
pub fn create<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    create_with_pod_check(
        container,
        pod,
        simulate,
        |pod_name| !simulate && podman::pod_exists(pod_name),
        stdout,
        stderr,
    )
}

/// Stops and removes `container` in Podman (`stop` + `remove`), writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if container validation, stream writing, or Podman execution fails.
pub fn down<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validation::validate_container_name(container)?;
    down_validated(container, simulate, stdout, stderr)
}

/// Stops, removes, recreates, and starts `container` inside `pod` (`down` + `up`), writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if validation, stream writing, or Podman execution fails.
pub fn reload<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    container.validate_create(pod)?;
    reload_validated_with_image(container, pod, None, simulate, stdout, stderr)
}

/// Removes `container` in Podman (`podman rm`), writing command output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn remove<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validation::validate_container_name(container)?;
    remove_validated(container, simulate, stdout, stderr)
}

/// Stops and starts `container` in Podman (`stop` + `start`), writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if container validation, stream writing, or Podman execution fails.
pub fn restart<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validation::validate_container_name(container)?;
    let stop_outcome = stop_validated(container, simulate, stdout, stderr)?;
    let start_outcome = start_validated(container, simulate, stdout, stderr)?;
    Ok(stop_outcome.combine(start_outcome))
}

/// Starts `container` in Podman (`podman start`), writing command output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn start<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validation::validate_container_name(container)?;
    start_validated(container, simulate, stdout, stderr)
}

/// Stops `container` in Podman (`podman stop`), writing command output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if stream writing or Podman execution fails.
pub fn stop<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validation::validate_container_name(container)?;
    stop_validated(container, simulate, stdout, stderr)
}

/// Creates and starts `container` inside `pod` (`create` + `start`), writing output to `stdout` and `stderr`.
///
/// # Errors
///
/// Returns [`PodError`] if validation, stream writing, or Podman execution fails.
pub fn up<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    up_with_pod_check(
        container,
        pod,
        simulate,
        |pod_name| !simulate && podman::pod_exists(pod_name),
        stdout,
        stderr,
    )
}

/// Executes `podman create` for an already validated `container` and `pod` without creating `pod`.
pub(crate) fn create_validated<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let image = validation::resolve_image_reference(container, pod);
    create_validated_with_image(container, pod, &image, simulate, stdout, stderr)
}

/// Executes `podman create` for an already validated `container`, `pod`, and pre-resolved `image` without re-allocating the image string.
pub(crate) fn create_validated_with_image<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    image: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let label = validation::container_label(&container.name);
    let volumes = volume::format_validated_volume_mounts(
        &container.volumes,
        &pod.path,
        container.line,
        label,
    )?;
    let prefix = format!("Create container '{}': ", container.name);
    podman::create_container(
        &CreateContainer {
            commands: &container.commands,
            container_name: &container.name,
            image,
            options: &container.options,
            pod_name: &pod.id,
            restart: &container.restart,
            volumes: &volumes,
        },
        &prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Executes `podman rm` for an already validated `container`.
pub(crate) fn remove_validated<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let prefix = format!("Remove container '{}': ", container.name);
    podman::remove_container(&container.name, &prefix, simulate, stdout, stderr)
}

/// Executes `podman start` for an already validated `container`.
pub(crate) fn start_validated<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let prefix = format!("Start container '{}': ", container.name);
    podman::start_container(&container.name, &prefix, simulate, stdout, stderr)
}

/// Executes `podman stop` for an already validated `container`.
pub(crate) fn stop_validated<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let prefix = format!("Stop container '{}': ", container.name);
    podman::stop_container(&container.name, &prefix, simulate, stdout, stderr)
}

/// Validates `container` and `pod`, ensures `pod` exists via `pod_exists`, and executes `podman create`.
pub(super) fn create_with_pod_check<W, E, F>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    pod_exists: F,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    F: FnOnce(&str) -> bool,
{
    container.validate_create(pod)?;
    create_validated_with_pod_check(container, pod, None, simulate, pod_exists, stdout, stderr)
}

/// Reloads an already validated `container` inside `pod` (`down` + `up`), reusing `resolved_image` when supplied.
pub(super) fn reload_validated_with_image<W: Write, E: Write>(
    container: &Container,
    pod: &Pod,
    resolved_image: Option<&str>,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    reload_validated_with_checks(
        container,
        pod,
        resolved_image,
        simulate,
        ReloadChecks {
            container_exists: |container_name: &str| {
                simulate || podman::container_exists(container_name)
            },
            pod_exists: |pod_name: &str| !simulate && podman::pod_exists(pod_name),
        },
        stdout,
        stderr,
    )
}

/// Reloads `container` using injectable container and pod existence checks, skipping absent teardown and aborting before `up` on teardown failure.
#[cfg(test)]
pub(super) fn reload_with_checks<W, E, C, P>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    container_exists: C,
    pod_exists: P,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    C: FnOnce(&str) -> bool,
    P: FnOnce(&str) -> bool,
{
    container.validate_create(pod)?;
    reload_validated_with_checks(
        container,
        pod,
        None,
        simulate,
        ReloadChecks {
            container_exists,
            pod_exists,
        },
        stdout,
        stderr,
    )
}

/// Ensures `pod` exists via `pod_exists` and executes `podman create` assuming `container.validate_create(pod)` already succeeded.
fn create_validated_with_pod_check<W, E, F>(
    container: &Container,
    pod: &Pod,
    resolved_image: Option<&str>,
    simulate: bool,
    pod_exists: F,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    F: FnOnce(&str) -> bool,
{
    let pod_outcome = pod.ensure_created_validated(simulate, pod_exists, stdout, stderr)?;
    if pod_outcome == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    match resolved_image {
        Some(image) => create_validated_with_image(container, pod, image, simulate, stdout, stderr),
        None => create_validated(container, pod, simulate, stdout, stderr),
    }
}

/// Stops and removes an already validated `container`.
fn down_validated<W: Write, E: Write>(
    container: &Container,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let stop_outcome = stop_validated(container, simulate, stdout, stderr)?;
    let remove_outcome = remove_validated(container, simulate, stdout, stderr)?;
    Ok(stop_outcome.combine(remove_outcome))
}

/// Reloads an already validated `container` using injectable existence checks, skipping absent teardown and aborting before `up` on teardown failure.
fn reload_validated_with_checks<W, E, C, P>(
    container: &Container,
    pod: &Pod,
    resolved_image: Option<&str>,
    simulate: bool,
    checks: ReloadChecks<C, P>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    C: FnOnce(&str) -> bool,
    P: FnOnce(&str) -> bool,
{
    if (checks.container_exists)(&container.name) {
        let down_outcome = down_validated(container, simulate, stdout, stderr)?;
        if down_outcome == ExecOutcome::Failed {
            return Ok(ExecOutcome::Failed);
        }
    }
    let create_outcome = create_validated_with_pod_check(
        container,
        pod,
        resolved_image,
        simulate,
        checks.pod_exists,
        stdout,
        stderr,
    )?;
    if create_outcome == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    start_validated(container, simulate, stdout, stderr)
}

/// Creates (ensuring `pod` exists via `pod_exists`) and starts `container`, short-circuiting `start` if creation fails.
fn up_with_pod_check<W, E, F>(
    container: &Container,
    pod: &Pod,
    simulate: bool,
    pod_exists: F,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    W: Write,
    E: Write,
    F: FnOnce(&str) -> bool,
{
    container.validate_create(pod)?;
    let create_outcome = create_validated_with_pod_check(
        container, pod, None, simulate, pod_exists, stdout, stderr,
    )?;
    if create_outcome == ExecOutcome::Failed {
        return Ok(ExecOutcome::Failed);
    }
    start_validated(container, simulate, stdout, stderr)
}
