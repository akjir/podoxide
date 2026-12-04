// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods restart <target...>`.

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Stops and starts existing target pods and containers (`stop` + `start`) without removing
/// or recreating them, or restarts explicitly targeted containers.
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: stop containers in reverse order (`N..1`), stop the pod, and start
///    containers in top-to-bottom order (`1..N`).
/// 3. For container targets: stop and start only the targeted containers without stopping the
///    parent pod.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` stop/start command fails.
pub fn handle(context: &Context) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, pod::restart, |item, _pod, simulate| {
        container::restart(item, simulate)
    })
}
