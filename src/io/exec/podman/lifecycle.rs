// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Podman CLI lifecycle operations for creating, starting, stopping, removing, and pruning resources.

use std::borrow::Cow;
use std::io::Write;

use crate::error::PodError;
use crate::io::exec::command::{ExecMode, ExecOptions, ExecOutcome, InterruptPolicy};
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::option::{self, OptionTarget};
use crate::utilities::{path, string};

/// Base argument count (`create`, `--name`, `<name>`, `--pod`, `<pod>`, `--restart`, `<policy>`, `<image>`) for `podman create`.
const BASE_CONTAINER_CREATE_ARG_COUNT: usize = 8;
/// Base argument count (`pod`, `create`, `--name`, `<pod>`) for `podman pod create`.
const BASE_POD_CREATE_ARG_COUNT: usize = 4;
/// Arguments for pruning all unused images (`podman image prune -f -a`).
const PRUNE_ALL_ARGS: [&str; 4] = ["image", "prune", "-f", "-a"];
/// Arguments for pruning dangling images (`podman image prune -f`).
const PRUNE_DANGLING_ARGS: [&str; 3] = ["image", "prune", "-f"];

/// Parameters for creating a container via [`create_container`] (`podman create`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateContainer<'a> {
    pub commands: &'a [String],
    pub container_name: &'a str,
    pub image: &'a str,
    pub options: &'a [String],
    pub pod_name: &'a str,
    pub restart: &'a str,
    pub volumes: &'a [String],
}

/// Parameters for creating a pod via [`create_pod`] (`podman pod create`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreatePod<'a> {
    pub options: &'a [String],
    pub pod_name: &'a str,
    pub publish: &'a [String],
}

/// Executes `podman create --name <container_name> --pod <pod_name> [--restart <restart>] [--volume <mount>...] [options...] <image> [commands...]` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `request` contains invalid fields or spawning `podman create` fails.
pub fn create_container<W: Write, E: Write>(
    request: &CreateContainer<'_>,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_create_container(request)?;
    let arguments = build_container_create_args(request);
    super::run_podman_with(
        &arguments,
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode: ExecMode::Captured,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Executes `podman pod create --name <pod_name> [--publish <entry>...] [options...]` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `request` contains invalid fields or spawning `podman pod create` fails.
pub fn create_pod<W: Write, E: Write>(
    request: &CreatePod<'_>,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    validate_create_pod(request)?;
    let arguments = build_pod_create_args(request);
    super::run_podman_with(
        &arguments,
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode: ExecMode::Captured,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Executes `podman image prune -f` (or `podman image prune -f -a` when `all` is `true`) and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if spawning `podman image prune` fails.
pub fn prune_images<W: Write, E: Write>(
    all: bool,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let arguments: &[&str] = if all {
        &PRUNE_ALL_ARGS
    } else {
        &PRUNE_DANGLING_ARGS
    };
    super::run_podman_with(
        arguments,
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode: ExecMode::Captured,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Executes `podman rm <container_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `container_name` is invalid or spawning `podman rm` fails.
pub fn remove_container<W: Write, E: Write>(
    container_name: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    run_named_podman_command(
        &["rm", container_name],
        container_name,
        "invalid container name",
        prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Executes `podman pod rm <pod_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `pod_name` is invalid or spawning `podman pod rm` fails.
pub fn remove_pod<W: Write, E: Write>(
    pod_name: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    run_named_podman_command(
        &["pod", "rm", pod_name],
        pod_name,
        "invalid pod name",
        prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Executes `podman start <container_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `container_name` is invalid or spawning `podman start` fails.
pub fn start_container<W: Write, E: Write>(
    container_name: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    run_named_podman_command(
        &["start", container_name],
        container_name,
        "invalid container name",
        prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Executes `podman stop <container_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `container_name` is invalid or spawning `podman stop` fails.
pub fn stop_container<W: Write, E: Write>(
    container_name: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    run_named_podman_command(
        &["stop", container_name],
        container_name,
        "invalid container name",
        prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Executes `podman pod stop <pod_name>` and returns its [`ExecOutcome`].
///
/// # Errors
///
/// Returns [`PodError`] if `pod_name` is invalid or spawning `podman pod stop` fails.
pub fn stop_pod<W: Write, E: Write>(
    pod_name: &str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    run_named_podman_command(
        &["pod", "stop", pod_name],
        pod_name,
        "invalid pod name",
        prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Appends repeated `flag <value>` pairs from `values` into `arguments` without allocating.
fn append_repeated_flag<'a>(
    arguments: &mut Vec<Cow<'a, str>>,
    flag: &'static str,
    values: &'a [String],
) {
    for value in values {
        arguments.push(Cow::Borrowed(flag));
        arguments.push(Cow::Borrowed(value.as_str()));
    }
}

/// Builds the `podman create` argument vector from `request` borrowing static flags and request slices.
#[must_use]
fn build_container_create_args<'a>(request: &CreateContainer<'a>) -> Vec<Cow<'a, str>> {
    let capacity = collection::bounded_capacity(
        BASE_CONTAINER_CREATE_ARG_COUNT
            .saturating_add(request.volumes.len().saturating_mul(2))
            .saturating_add(request.options.len().saturating_mul(2))
            .saturating_add(request.commands.len()),
        MAX_COLLECTION_PREALLOC,
    );
    let mut arguments = Vec::with_capacity(capacity);
    arguments.push(Cow::Borrowed("create"));
    arguments.push(Cow::Borrowed("--name"));
    arguments.push(Cow::Borrowed(request.container_name));
    arguments.push(Cow::Borrowed("--pod"));
    arguments.push(Cow::Borrowed(request.pod_name));
    if !request.restart.is_empty() {
        arguments.push(Cow::Borrowed("--restart"));
        arguments.push(Cow::Borrowed(request.restart));
    }
    append_repeated_flag(&mut arguments, "--volume", request.volumes);
    option::append_option_tokens(&mut arguments, request.options);
    arguments.push(Cow::Borrowed(request.image));
    for command in request.commands {
        arguments.push(Cow::Borrowed(command.as_str()));
    }
    arguments
}

/// Builds the `podman pod create` argument vector from `request` borrowing static flags and request slices.
#[must_use]
fn build_pod_create_args<'a>(request: &CreatePod<'a>) -> Vec<Cow<'a, str>> {
    let capacity = collection::bounded_capacity(
        BASE_POD_CREATE_ARG_COUNT
            .saturating_add(request.publish.len().saturating_mul(2))
            .saturating_add(request.options.len().saturating_mul(2)),
        MAX_COLLECTION_PREALLOC,
    );
    let mut arguments = Vec::with_capacity(capacity);
    arguments.push(Cow::Borrowed("pod"));
    arguments.push(Cow::Borrowed("create"));
    arguments.push(Cow::Borrowed("--name"));
    arguments.push(Cow::Borrowed(request.pod_name));
    append_repeated_flag(&mut arguments, "--publish", request.publish);
    option::append_option_tokens(&mut arguments, request.options);
    arguments
}

/// Evaluates whether `mount` is a valid `--volume` specification (`<container_dir>`, `<host_dir>:<container_dir>`, or `<host_dir>:<container_dir>:<options>`).
#[must_use]
fn is_valid_volume_spec(mount: &str) -> bool {
    let Some((host_dir, remainder)) = mount.split_once(':') else {
        return mount.starts_with('/') && path::is_valid_directory_path(mount);
    };
    if !path::is_valid_directory_path(host_dir) {
        return false;
    }
    let Some((container_dir, options)) = remainder.split_once(':') else {
        return remainder.starts_with('/') && path::is_valid_directory_path(remainder);
    };
    container_dir.starts_with('/')
        && path::is_valid_directory_path(container_dir)
        && path::is_valid_volume_options(options)
}

/// Validates `name` as a managed pod or container name and runs `arguments` via Podman in captured mode.
fn run_named_podman_command<W: Write, E: Write>(
    arguments: &[&str],
    name: &str,
    invalid_message: &'static str,
    prefix: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    super::ensure_valid(
        string::is_valid_pod_or_container_name(name),
        invalid_message,
    )?;
    super::run_podman_with(
        arguments,
        &ExecOptions {
            interrupt_policy: InterruptPolicy::WarnOnInterrupt,
            mode: ExecMode::Captured,
            prefix,
            simulate,
        },
        stdout,
        stderr,
    )
}

/// Validates all fields of `request` before building `podman create` arguments.
fn validate_create_container(request: &CreateContainer<'_>) -> Result<(), PodError> {
    super::ensure_valid(
        string::is_valid_pod_or_container_name(request.container_name),
        "invalid container name",
    )?;
    super::ensure_valid(
        string::is_valid_pod_or_container_name(request.pod_name),
        "invalid pod name",
    )?;
    super::ensure_valid(
        string::is_valid_token(request.image),
        "invalid container image",
    )?;
    super::ensure_valid(
        request.restart.is_empty() || string::is_valid_token(request.restart),
        "invalid restart policy",
    )?;
    super::ensure_valid(
        request
            .volumes
            .iter()
            .all(|mount| is_valid_volume_spec(mount)),
        "invalid volume mount",
    )?;
    super::ensure_valid(
        option::find_invalid_option_index(request.options, OptionTarget::Container).is_none(),
        "invalid container option",
    )?;
    super::ensure_valid(
        request
            .commands
            .iter()
            .all(|command| string::is_valid_text(command)),
        "invalid container command",
    )
}

/// Validates all fields of `request` before building `podman pod create` arguments.
fn validate_create_pod(request: &CreatePod<'_>) -> Result<(), PodError> {
    super::ensure_valid(
        string::is_valid_pod_or_container_name(request.pod_name),
        "invalid pod name",
    )?;
    super::ensure_valid(
        request
            .publish
            .iter()
            .all(|entry| string::is_valid_token(entry)),
        "invalid publish entry",
    )?;
    super::ensure_valid(
        option::find_invalid_option_index(request.options, OptionTarget::Pod).is_none(),
        "invalid pod option",
    )
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
