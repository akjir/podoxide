// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods up <target...>`.

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Creates and starts target pods and containers in deterministic top-to-bottom declaration
/// order (`1..N`) (`create` + `start`), or creates and starts explicitly targeted containers.
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: create the Podman pod and create and start its containers in
///    top-to-bottom declaration order (`1..N`).
/// 3. For container targets: ensure the parent pod exists (creating it if missing) and create
///    and start only the targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` creation/startup command fails.
pub fn handle(context: &Context) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, pod::up, container::up)
}
