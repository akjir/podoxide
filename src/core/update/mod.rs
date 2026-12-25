// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Update progress formatting, batch pull caching, indented output adaptation, and grouped summary reporting.

mod summary;
mod writer;

use std::collections::BTreeMap;
use std::io::Write;

use crate::io::exec::podman::{PullOutcome, PullResult};
use crate::io::log;
pub use self::summary::UpdateSummary;
pub use self::writer::IndentedWriter;

/// Two-space indentation prefix used for container pulls and reload output under a pod header.
pub const POD_INDENT: &str = "  ";
/// Maximum number of unique image references retained in a batch [`PullCache`].
pub(super) const MAX_PULL_CACHE_ENTRIES: usize = 1024;

/// Recorded image pull outcome for a single container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContainerPullRecord {
    pub container_name: String,
    pub image: String,
    pub outcome: PullOutcome,
}

/// Lifecycle outcome and image pull record produced by updating a targeted container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContainerUpdateResult {
    pub action: UpdateAction,
    pub record: ContainerPullRecord,
}

/// Aggregated lifecycle outcome and container pull records produced by updating or pulling a pod.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodUpdateResult {
    pub action: UpdateAction,
    pub containers: Vec<ContainerPullRecord>,
    pub pod_id: String,
    pub pod_name: String,
}

/// Whether a summary covers full lifecycle updates (`pods update`) or image pulls only (`pods image update`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SummaryKind {
    ImagePull,
    LifecycleUpdate,
}

/// Granularity of top-level targets accumulated in an [`UpdateSummary`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SummaryScope {
    Container,
    Pod,
}

/// Lifecycle outcome for a single updated pod or container target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateAction {
    Failed,
    Reloaded,
    Simulated,
    UpToDate,
    Updated,
}

/// Batch-scoped cache of live pull outcomes and local image IDs keyed by image reference.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PullCache {
    entries: BTreeMap<String, PullCacheEntry>,
}

impl PullCache {
    /// Creates an empty [`PullCache`].
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the cached live [`PullOutcome`] for `image_reference`, if already pulled in this batch.
    #[inline]
    #[must_use]
    pub(crate) fn get_outcome(&self, image_reference: &str) -> Option<PullOutcome> {
        self.entries
            .get(image_reference)
            .and_then(|entry| entry.outcome)
    }

    /// Queries or returns the cached local image ID for `image_reference` via `query_image`.
    pub(crate) fn image_id<F>(
        &mut self,
        image_reference: &str,
        query_image: &mut F,
    ) -> Option<String>
    where
        F: FnMut(&str) -> Option<String>,
    {
        if let Some(Some(cached)) = self
            .entries
            .get(image_reference)
            .map(|entry| &entry.image_id)
        {
            return cached.clone();
        }
        let queried = query_image(image_reference);
        if let Some(entry) = self.entries.get_mut(image_reference) {
            entry.image_id = Some(queried.clone());
        } else if self.entries.len() < MAX_PULL_CACHE_ENTRIES {
            self.entries.insert(
                image_reference.to_owned(),
                PullCacheEntry {
                    image_id: Some(queried.clone()),
                    outcome: None,
                },
            );
        }
        queried
    }

    /// Records a live [`PullResult`] (and its post-pull local image ID, when available) for `image_reference`, skipping [`PullOutcome::Simulated`].
    pub(crate) fn record_pull(&mut self, image_reference: &str, result: &PullResult) {
        if result.outcome == PullOutcome::Simulated {
            return;
        }
        if let Some(entry) = self.entries.get_mut(image_reference) {
            entry.outcome = Some(result.outcome);
            if let Some(image_id) = &result.image_id {
                entry.image_id = Some(Some(image_id.clone()));
            } else if result.outcome == PullOutcome::Updated {
                entry.image_id = None;
            }
            return;
        }
        if self.entries.len() < MAX_PULL_CACHE_ENTRIES {
            self.entries.insert(
                image_reference.to_owned(),
                PullCacheEntry {
                    image_id: result.image_id.as_ref().map(|id| Some(id.clone())),
                    outcome: Some(result.outcome),
                },
            );
        }
    }
}

/// Injectable batch pull cache and `podman pull` callback for image pull orchestration.
pub(crate) struct PullRunner<'a, P> {
    pub(crate) cache: &'a mut PullCache,
    pub(crate) pull_image: &'a mut P,
}

/// Injectable batch pull cache and Podman image-ID lookup callbacks for update orchestration.
pub(crate) struct UpdateRunners<'a, P, C, I> {
    pub(crate) cache: &'a mut PullCache,
    pub(crate) pull_image: &'a mut P,
    pub(crate) query_container_image: &'a mut C,
    pub(crate) query_image: &'a mut I,
}

/// Cached pull outcome and optional local image ID stored for a single image reference.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct PullCacheEntry {
    image_id: Option<Option<String>>,
    outcome: Option<PullOutcome>,
}

/// Formats the progress prefix for pulling `image_reference` for `container_name`.
#[must_use]
pub fn format_pull_prefix(
    container_name: &str,
    image_reference: &str,
    indent: &str,
    simulate: bool,
) -> String {
    if simulate {
        format!("{indent}Trying to pull {image_reference} ({container_name}): ")
    } else {
        format!("{indent}Trying to pull {image_reference} ({container_name})... ")
    }
}

/// Logs the stale-image reload notice for `container_name` using `indent`.
pub(crate) fn log_stale_container_notice<W: Write>(
    stdout: &mut W,
    indent: &str,
    container_name: &str,
) {
    log::write_print(
        stdout,
        &format!("{indent}Container '{container_name}' is running an older image; reloading."),
    );
}

#[cfg(test)]
mod tests;
