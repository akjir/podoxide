// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods create <target...>`.

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Creates target pods and their containers in top-to-bottom declaration order (`1..N`)
/// without starting them, or creates explicitly targeted containers (`<recipe>/<container>`).
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: create the Podman pod (`podman pod create ...`) and create each
///    container (`podman create ...`) in top-to-bottom declaration order (`1` to `N`).
/// 3. For container targets: ensure the parent pod exists (creating it if missing) and create
///    only the targeted containers.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` creation command fails.
pub fn handle(context: &Context) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, pod::create, container::create)
}
