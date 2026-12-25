// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Lifecycle action handlers (`create`, `down`, `reload`, `remove`, `restart`, `start`, `stop`, `up`) for default mode.

use std::io::Write;

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::recipe;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Creates target pods and their containers in top-to-bottom declaration order (`1..N`) without starting them, or creates explicitly targeted containers (`<recipe>/<container>`).
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` creation command fails.
pub(super) fn create<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, recipe::create, container::create, stdout, stderr)
}

/// Stops target containers in reverse bottom-to-top order (`N..1`) and removes the containers and parent pod (`stop` + `remove`), or stops and removes explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` stop/remove command fails.
pub(super) fn down<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(
        context,
        recipe::down,
        |container, _, simulate, stdout, stderr| {
            container::down(container, simulate, stdout, stderr)
        },
        stdout,
        stderr,
    )
}

/// Tears down and rebuilds target pods and containers from their `.pod` recipes (`down` + `up`), or reloads explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` teardown/creation command fails.
pub(super) fn reload<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, recipe::reload, container::reload, stdout, stderr)
}

/// Removes target containers in reverse bottom-to-top order (`N..1`) and removes the parent pod without stopping them first, or removes explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` removal command fails.
pub(super) fn remove<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(
        context,
        recipe::remove,
        |container, _, simulate, stdout, stderr| {
            container::remove(container, simulate, stdout, stderr)
        },
        stdout,
        stderr,
    )
}

/// Stops and starts existing target pods and containers (`stop` + `start`) without removing or recreating them, or restarts explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` stop/start command fails.
pub(super) fn restart<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(
        context,
        recipe::restart,
        |container, _, simulate, stdout, stderr| {
            container::restart(container, simulate, stdout, stderr)
        },
        stdout,
        stderr,
    )
}

/// Starts existing stopped target pods by starting their containers in top-to-bottom declaration order (`1..N`) without recreating them, or starts explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` start command fails.
pub(super) fn start<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(
        context,
        recipe::start,
        |container, _, simulate, stdout, stderr| {
            container::start(container, simulate, stdout, stderr)
        },
        stdout,
        stderr,
    )
}

/// Stops running target containers in reverse bottom-to-top order (`N..1`) and stops the parent pod without removing them, or stops explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` stop command fails.
pub(super) fn stop<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(
        context,
        recipe::stop,
        |container, _, simulate, stdout, stderr| {
            container::stop(container, simulate, stdout, stderr)
        },
        stdout,
        stderr,
    )
}

/// Creates and starts target pods and containers in deterministic top-to-bottom declaration order (`1..N`) (`create` + `start`), or creates and starts explicitly targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` creation/startup command fails.
pub(super) fn up<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, recipe::up, container::up, stdout, stderr)
}
