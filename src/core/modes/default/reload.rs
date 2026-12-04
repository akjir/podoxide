// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods reload <target...>`.

use crate::core::container;
use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Tears down and rebuilds target pods and containers from their `.pod` recipes (`down` + `up`),
/// or reloads explicitly targeted containers.
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: execute `pod::down` followed by `pod::up`.
/// 3. For container targets: execute `container::down` followed by `container::up` (creating the
///    parent pod if missing) without tearing down an existing parent pod.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or a `podman` teardown/creation command fails.
pub fn handle(context: &Context) -> Result<ExecOutcome, PodError> {
    targets::execute_lifecycle_action(context, pod::reload, container::reload)
}
