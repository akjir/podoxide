// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods remove <target...>`.

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Removes target containers in reverse bottom-to-top order (`N..1`) and removes the parent
/// pod without stopping them first, or removes explicitly targeted containers.
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: remove containers in reverse bottom-to-top order (`N..1`) and
///    remove the parent pod.
/// 3. For container targets: remove only the targeted containers without removing the parent pod.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` removal command fails.
pub fn handle(context: &Context) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, pod::remove, |item, _pod, simulate| {
        container::remove(item, simulate)
    })
}
