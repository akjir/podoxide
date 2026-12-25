// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Central Podman CLI API for pod, container, log, and image execution and inspection.

mod lifecycle;
mod query;
mod runtime;

use std::io::{self, Write};

use crate::error::PodError;
use crate::io::exec::command::{self, ExecOptions, ExecOutcome};
pub use self::lifecycle::{
    CreateContainer, CreatePod, create_container, create_pod, prune_images, remove_container,
    remove_pod, start_container, stop_container, stop_pod,
};
pub use self::query::{
    ContainerState, FIELD_DELIMITER, RECORD_DELIMITER, check_version, container_exists,
    container_state, pod_exists, query_container_image_id, query_image_id, query_images,
    query_in_use_images, query_ps_status,
};
pub use self::runtime::{
    ExecContainer, PodLogs, PullOutcome, PullResult, SHELL_FALLBACK_COMMAND, exec_container,
    logs_pod, pull_image_with_id,
};

/// Podman CLI binary name.
const PODMAN_BIN: &str = "podman";

/// Returns `Ok(())` when `condition` holds, or an [`io::ErrorKind::InvalidInput`] [`PodError`] with `message`.
fn ensure_valid(condition: bool, message: &'static str) -> Result<(), PodError> {
    if condition {
        return Ok(());
    }
    Err(PodError::from(io::Error::new(
        io::ErrorKind::InvalidInput,
        message,
    )))
}

/// Executes `podman` with `arguments` and returns bounded captured standard output when exit status is `0`.
#[must_use]
fn run_podman_capture(arguments: &[&str]) -> Option<String> {
    command::exec_capture(PODMAN_BIN, arguments)
}

/// Executes `podman` with `arguments` and returns captured standard output bounded to `max_bytes` when exit status is `0`.
#[must_use]
fn run_podman_capture_bounded(arguments: &[&str], max_bytes: usize) -> Option<String> {
    command::exec_capture_bounded(PODMAN_BIN, arguments, max_bytes)
}

/// Executes `podman` with `arguments` using `options`, routing output to `stdout` and `stderr`.
fn run_podman_with<S, W, E>(
    arguments: &[S],
    options: &ExecOptions<'_>,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError>
where
    S: AsRef<str>,
    W: Write,
    E: Write,
{
    command::exec_with(PODMAN_BIN, arguments, options, stdout, stderr)
}
