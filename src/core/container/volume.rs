// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Container volume mount validation and host path formatting helpers.

use std::path::Path;

use crate::error::{RecipeError, RecipeErrorKind};
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::path;
use super::VolumeMount;

/// Borrowed host-path segments resolved for a volume mount without intermediate heap allocations.
pub(super) enum HostVolumeParts<'a> {
    Absolute(&'a str),
    None,
    Relative {
        clean_host: &'a str,
        clean_pod: &'a str,
        needs_dot_prefix: bool,
    },
}

impl HostVolumeParts<'_> {
    /// Appends the resolved host path into `output`, returning `true` when a host path was written.
    pub(super) fn append_to(&self, output: &mut String) -> bool {
        match *self {
            Self::Absolute(host_dir) => {
                output.push_str(host_dir);
                true
            }
            Self::None => false,
            Self::Relative {
                clean_host,
                clean_pod,
                needs_dot_prefix,
            } => {
                if needs_dot_prefix {
                    output.push_str("./");
                }
                output.push_str(clean_pod);
                if !clean_host.is_empty() {
                    output.push('/');
                    output.push_str(clean_host);
                }
                true
            }
        }
    }

    /// Computes the exact byte length written by [`Self::append_to`].
    #[must_use]
    const fn encoded_len(&self) -> usize {
        match *self {
            Self::Absolute(host_dir) => host_dir.len(),
            Self::None => 0,
            Self::Relative {
                clean_host,
                clean_pod,
                needs_dot_prefix,
            } => {
                let prefix_len: usize = if needs_dot_prefix { 2 } else { 0 };
                let suffix_len: usize = if clean_host.is_empty() {
                    0
                } else {
                    1 + clean_host.len()
                };
                prefix_len
                    .saturating_add(clean_pod.len())
                    .saturating_add(suffix_len)
            }
        }
    }
}

/// Evaluates whether `volume` has a valid absolute `container_dir` and safe `host_dir` and `options`.
#[must_use]
pub fn is_valid_volume_mount(volume: &VolumeMount) -> bool {
    if !volume.container_dir.starts_with('/')
        || !path::is_valid_directory_path(&volume.container_dir)
    {
        return false;
    }
    if volume.host_dir.is_empty() {
        return volume.options.is_empty();
    }
    path::is_valid_directory_path(&volume.host_dir)
        && (volume.options.is_empty() || path::is_valid_volume_options(&volume.options))
}

/// Formats pre-validated `volumes` against `pod_path` into Podman `--volume` strings, validating `pod_path` at most once.
pub(super) fn format_validated_volume_mounts(
    volumes: &[VolumeMount],
    pod_path: &Path,
    line: usize,
    label: &str,
) -> Result<Vec<String>, RecipeError> {
    let capacity = collection::bounded_capacity(volumes.len(), MAX_COLLECTION_PREALLOC);
    let mut mounts = Vec::with_capacity(capacity);
    let mut validated_pod_dir: Option<&str> = None;
    for volume in volumes {
        let host_parts = resolve_host_volume_parts_cached(
            &volume.host_dir,
            pod_path,
            &mut validated_pod_dir,
            line,
            label,
        )?;
        mounts.push(format_volume_mount_parts(volume, host_parts));
    }
    Ok(mounts)
}

/// Formats `volume` against `pod_path` into a Podman `--volume` specification string in a single allocation.
#[cfg(test)]
pub(super) fn format_volume_mount(
    volume: &VolumeMount,
    pod_path: &Path,
    line: usize,
    label: &str,
) -> Result<String, RecipeError> {
    if !is_valid_volume_mount(volume) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidVolume,
            line,
            label,
        ));
    }
    let host_parts = resolve_host_volume_parts(&volume.host_dir, pod_path, line, label)?;
    Ok(format_volume_mount_parts(volume, host_parts))
}

/// Evaluates whether `volumes` contains any mount with a relative host directory or volume name.
#[must_use]
pub(super) fn has_relative_host_volume(volumes: &[VolumeMount]) -> bool {
    volumes
        .iter()
        .any(|volume| !volume.host_dir.is_empty() && !volume.host_dir.starts_with('/'))
}

/// Resolves `host_dir` against `pod_path` into borrowed [`HostVolumeParts`].
#[cfg(test)]
pub(super) fn resolve_host_volume_parts<'a>(
    host_dir: &'a str,
    pod_path: &'a Path,
    line: usize,
    label: &str,
) -> Result<HostVolumeParts<'a>, RecipeError> {
    let mut validated_pod_dir = None;
    resolve_host_volume_parts_cached(host_dir, pod_path, &mut validated_pod_dir, line, label)
}

/// Formats `volume` and its resolved [`HostVolumeParts`] into a Podman `--volume` string in a single allocation.
#[must_use]
fn format_volume_mount_parts(volume: &VolumeMount, host_parts: HostVolumeParts<'_>) -> String {
    let host_len = host_parts.encoded_len();
    let capacity = host_len
        .saturating_add(volume.container_dir.len())
        .saturating_add(volume.options.len())
        .saturating_add(2);
    let mut formatted = String::with_capacity(capacity);
    if host_parts.append_to(&mut formatted) {
        formatted.push(':');
    }
    formatted.push_str(&volume.container_dir);
    if !volume.options.is_empty() {
        formatted.push(':');
        formatted.push_str(&volume.options);
    }
    formatted
}

/// Resolves `host_dir` against `pod_path` into borrowed [`HostVolumeParts`], caching validated `pod_dir` across mounts.
fn resolve_host_volume_parts_cached<'a>(
    host_dir: &'a str,
    pod_path: &'a Path,
    validated_pod_dir: &mut Option<&'a str>,
    line: usize,
    label: &str,
) -> Result<HostVolumeParts<'a>, RecipeError> {
    if host_dir.is_empty() {
        return Ok(HostVolumeParts::None);
    }
    if host_dir.starts_with('/') {
        return Ok(HostVolumeParts::Absolute(host_dir));
    }
    let pod_dir = if let Some(cached) = *validated_pod_dir {
        cached
    } else {
        let Some(dir) = pod_path
            .to_str()
            .filter(|dir| path::is_valid_directory_path(dir))
        else {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidVolume,
                line,
                label,
            ));
        };
        *validated_pod_dir = Some(dir);
        dir
    };
    let mut rest = host_dir.trim_end_matches('/');
    while let Some(stripped) = rest.strip_prefix("./") {
        rest = stripped.trim_start_matches('/');
    }
    let clean_host = if rest == "." { "" } else { rest };
    let trimmed_pod = pod_dir.trim_end_matches('/');
    let clean_pod = if trimmed_pod.is_empty() {
        pod_dir
    } else {
        trimmed_pod
    };
    let needs_dot_prefix =
        !clean_pod.starts_with('/') && clean_pod != "." && !clean_pod.starts_with("./");
    Ok(HostVolumeParts::Relative {
        clean_host,
        clean_pod,
        needs_dot_prefix,
    })
}
