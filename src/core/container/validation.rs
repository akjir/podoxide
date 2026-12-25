// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Container field validation, image/registry token validation, and container name resolution.

use std::borrow::Cow;
use std::net::Ipv6Addr;

use crate::core::pod::Pod;
use crate::error::{RecipeError, RecipeErrorKind};
use crate::utilities::option::{self, OptionTarget};
use crate::utilities::{path, string};
use super::{Container, VolumeMount, volume};

/// Resolves a raw container name (`""`, `"*suffix"`, or `"name"`) against `pod_id` and 1-based `index`.
///
/// # Errors
///
/// Returns [`RecipeError`] with [`RecipeErrorKind::InvalidContainerName`] when `raw_name` is malformed.
pub fn resolve_container_name_value(
    raw_name: &str,
    pod_id: &str,
    index: usize,
    line: usize,
) -> Result<String, RecipeError> {
    if raw_name.is_empty() {
        if index == 0 || !string::is_valid_pod_or_container_name(pod_id) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidContainerName,
                line,
                raw_name,
            ));
        }
        return Ok(format!("{pod_id}-{index}"));
    }
    if string::contains_control_or_bidi(raw_name) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidContainerName,
            line,
            raw_name,
        ));
    }
    let normalized = string::normalize_name(raw_name);
    if let Some(suffix) = normalized.strip_prefix('*') {
        if !string::is_valid_pod_or_container_name(pod_id)
            || !string::is_valid_container_suffix(suffix)
        {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidContainerName,
                line,
                raw_name,
            ));
        }
        return Ok(format!("{pod_id}-{suffix}"));
    }
    if !string::is_valid_pod_or_container_name(&normalized) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidContainerName,
            line,
            raw_name,
        ));
    }
    Ok(normalized)
}

/// Evaluates whether `value` is a valid container image reference (`[host[:port]/]repo[:tag][@digest]`).
#[must_use]
pub(crate) fn is_valid_image_value(value: &str) -> bool {
    if !string::is_valid_token(value) || value.contains("://") {
        return false;
    }
    let without_digest = match value.split_once('@') {
        Some((name_part, digest)) => {
            if !is_valid_image_digest(digest) {
                return false;
            }
            name_part
        }
        None => value,
    };
    if without_digest.is_empty() {
        return false;
    }
    let (prefix_path, final_segment) = match without_digest.rsplit_once('/') {
        Some((prefix, last)) => (Some(prefix), last),
        None => (None, without_digest),
    };
    if let Some(prefix) = prefix_path
        && !is_valid_image_prefix(prefix)
    {
        return false;
    }
    is_valid_image_leaf(final_segment)
}

/// Evaluates whether `value` is a valid registry hostname (`host[:port][/namespace...]`) without schemes or traversal segments.
#[must_use]
pub(crate) fn is_valid_registry_value(value: &str) -> bool {
    if !string::is_valid_token(value) || value.contains("://") {
        return false;
    }
    let (host_segment, namespace) = match value.split_once('/') {
        Some((host, path_suffix)) => (host, Some(path_suffix)),
        None => (value, None),
    };
    if !is_valid_registry_host(host_segment) {
        return false;
    }
    match namespace {
        Some(path_suffix) => path_suffix.split('/').all(is_valid_repo_segment),
        None => true,
    }
}

/// Resolves the fully qualified `<registry>/<image>` reference for `container` inside `pod`.
#[must_use]
pub(crate) fn resolve_image_reference<'a>(container: &'a Container, pod: &'a Pod) -> Cow<'a, str> {
    let registry = effective_registry(container, pod);
    if registry.is_empty() {
        return Cow::Borrowed(container.image.as_str());
    }
    Cow::Owned(format!("{registry}/{}", container.image))
}

/// Validates that all fields of `container` are well-formed.
pub(crate) fn validate_container(container: &Container) -> Result<(), RecipeError> {
    if !container.name.is_empty() && !string::is_valid_pod_or_container_name(&container.name) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidContainerName,
            container.line,
            &container.name,
        ));
    }
    validate_container_fields(container)
}

/// Validates that `container` and `pod` satisfy all preconditions for `podman create` without allocating on success.
pub(crate) fn validate_container_create(
    container: &Container,
    pod: &Pod,
) -> Result<(), RecipeError> {
    validate_container_name(container)?;
    pod.validate_create()?;
    validate_optional_registry(&pod.registry, pod.line)?;
    validate_container_create_fields(container, pod)
}

/// Validates `container` and relative volume base paths assuming `pod.validate_create()` and `pod.registry` already succeeded.
pub(crate) fn validate_container_create_for_validated_pod(
    container: &Container,
    pod: &Pod,
) -> Result<(), RecipeError> {
    validate_container_name(container)?;
    validate_container_create_fields(container, pod)
}

/// Validates `container` and `pod` for `podman create` once and returns the resolved `<registry>/<image>` reference.
pub(crate) fn validate_container_create_with_image<'a>(
    container: &'a Container,
    pod: &'a Pod,
) -> Result<Cow<'a, str>, RecipeError> {
    validate_container_create(container, pod)?;
    Ok(resolve_image_reference(container, pod))
}

/// Validates that `container.name` is a valid non-empty Podman container name.
pub(crate) fn validate_container_name(container: &Container) -> Result<(), RecipeError> {
    if !string::is_valid_pod_or_container_name(&container.name) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidContainerName,
            container.line,
            container_label(&container.name),
        ));
    }
    Ok(())
}

/// Validates `container` and `pod.registry` once for `podman pull` and returns the resolved `<registry>/<image>` reference.
pub(crate) fn validate_container_pull<'a>(
    container: &'a Container,
    pod: &'a Pod,
) -> Result<Cow<'a, str>, RecipeError> {
    validate_container_name(container)?;
    validate_container_fields(container)?;
    validate_optional_registry(&pod.registry, pod.line)?;
    validate_resolved_image(container, pod)?;
    Ok(resolve_image_reference(container, pod))
}

/// Validates `container` for `podman pull` assuming `pod.registry` already succeeded and returns the resolved `<registry>/<image>` reference.
pub(crate) fn validate_container_pull_for_validated_pod<'a>(
    container: &'a Container,
    pod: &'a Pod,
) -> Result<Cow<'a, str>, RecipeError> {
    validate_container_name(container)?;
    validate_container_fields(container)?;
    validate_resolved_image(container, pod)?;
    Ok(resolve_image_reference(container, pod))
}

/// Validates that `value` (when non-empty) is a valid registry hostname without schemes or trailing `/`.
pub(crate) fn validate_optional_registry(value: &str, line: usize) -> Result<(), RecipeError> {
    if !value.is_empty() && !is_valid_registry_value(value) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidRegistry,
            line,
            value,
        ));
    }
    Ok(())
}

/// Validates that the effective registry and `container.image` combine into a valid OCI image reference without heap allocation on success.
pub(crate) fn validate_resolved_image(container: &Container, pod: &Pod) -> Result<(), RecipeError> {
    let registry = effective_registry(container, pod);
    if is_compatible_registry_and_image(registry, &container.image) {
        return Ok(());
    }
    let resolved = resolve_image_reference(container, pod);
    let line = if container.image_line > 0 {
        container.image_line
    } else {
        container.line
    };
    let mut error = RecipeError::at_line_or_none(RecipeErrorKind::InvalidImage, line, &resolved);
    if container.image_line > 0 {
        error = error.with_arg_index(1);
    }
    Err(error)
}

/// Returns `name` when non-empty, or `"container"` as a fallback error token.
#[inline]
#[must_use]
pub(super) const fn container_label(name: &str) -> &str {
    if name.is_empty() { "container" } else { name }
}

/// Returns the active registry string (`container.registry` when set, otherwise `pod.registry`).
#[inline]
#[must_use]
fn effective_registry<'a>(container: &'a Container, pod: &'a Pod) -> &'a str {
    if container.registry.is_empty() {
        pod.registry.as_str()
    } else {
        container.registry.as_str()
    }
}

/// Evaluates in zero allocations whether an already-validated `registry` and `image` combine into a valid OCI image reference.
#[must_use]
fn is_compatible_registry_and_image(registry: &str, image: &str) -> bool {
    if registry.is_empty() {
        return true;
    }
    let without_digest = image
        .split_once('@')
        .map_or(image, |(name_part, _)| name_part);
    match without_digest.split_once('/') {
        Some((first_segment, _)) => !first_segment.contains([':', '[', ']']),
        None => true,
    }
}

/// Evaluates whether `algorithm` is a non-empty digest algorithm identifier (such as `sha256`).
#[must_use]
fn is_valid_digest_algorithm(algorithm: &str) -> bool {
    let Some((&first, rest)) = algorithm.as_bytes().split_first() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && rest
            .iter()
            .copied()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'_' | b'-'))
}

/// Evaluates whether `encoded` is a non-empty digest payload without delimiter characters.
#[must_use]
fn is_valid_digest_encoded(encoded: &str) -> bool {
    !encoded.is_empty()
        && encoded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'=' | b'_' | b'-'))
}

/// Evaluates whether `digest` is a non-empty `<algorithm>:<encoded>` OCI image digest.
#[must_use]
fn is_valid_image_digest(digest: &str) -> bool {
    let Some((algorithm, encoded)) = digest.split_once(':') else {
        return false;
    };
    is_valid_digest_algorithm(algorithm) && is_valid_digest_encoded(encoded)
}

/// Evaluates whether the terminal `<name>[:<tag>]` image segment has a valid name and non-empty tag.
#[must_use]
fn is_valid_image_leaf(segment: &str) -> bool {
    match segment.split_once(':') {
        Some((name, tag)) => is_valid_repo_segment(name) && is_valid_image_tag(tag),
        None => is_valid_repo_segment(segment),
    }
}

/// Evaluates whether the leading `/` path segments before an image leaf are non-empty and safe.
#[must_use]
fn is_valid_image_prefix(prefix: &str) -> bool {
    let mut segments = prefix.split('/');
    let Some(first) = segments.next() else {
        return false;
    };
    let first_valid = if first.contains([':', '[', ']']) {
        is_valid_registry_host(first)
    } else {
        is_valid_repo_segment(first)
    };
    first_valid && segments.all(is_valid_repo_segment)
}

/// Evaluates whether `tag` is a non-empty container image tag without separator characters.
#[must_use]
fn is_valid_image_tag(tag: &str) -> bool {
    !tag.is_empty() && tag != "." && tag != ".." && !tag.contains([':', '/', '@'])
}

/// Evaluates whether `after_open_bracket` forms `<ipv6>][:<port>]` with a valid IPv6 literal and optional `1..=65535` port.
#[must_use]
fn is_valid_ipv6_registry_host(after_open_bracket: &str) -> bool {
    let Some((address, remainder)) = after_open_bracket.split_once(']') else {
        return false;
    };
    if address.parse::<Ipv6Addr>().is_err() {
        return false;
    }
    if remainder.is_empty() {
        return true;
    }
    remainder
        .strip_prefix(':')
        .and_then(string::parse_valid_port)
        .is_some()
}

/// Evaluates whether `host_segment` is a non-empty registry host or bracketed IPv6 literal with an optional valid `:port` (`1..=65535`).
#[must_use]
fn is_valid_registry_host(host_segment: &str) -> bool {
    if let Some(rest) = host_segment.strip_prefix('[') {
        return is_valid_ipv6_registry_host(rest);
    }
    if host_segment.contains(['[', ']']) {
        return false;
    }
    match host_segment.split_once(':') {
        Some((host, port)) => {
            is_valid_repo_segment(host)
                && !host.starts_with('-')
                && string::parse_valid_port(port).is_some()
        }
        None => is_valid_repo_segment(host_segment) && !host_segment.starts_with('-'),
    }
}

/// Evaluates whether `segment` is a non-empty image repository or registry namespace path segment without `.`, `..`, `:`, `@`, or brackets.
#[must_use]
fn is_valid_repo_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.contains([':', '@', '[', ']'])
}

/// Validates non-name fields, resolved image reference, and relative volume host directory assuming `container.name`, `pod.validate_create()`, and `pod.registry` already succeeded.
fn validate_container_create_fields(container: &Container, pod: &Pod) -> Result<(), RecipeError> {
    validate_container_fields(container)?;
    validate_resolved_image(container, pod)?;
    if volume::has_relative_host_volume(&container.volumes) && !path::is_valid_directory(&pod.path)
    {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidVolume,
            container.line,
            container_label(&container.name),
        ));
    }
    Ok(())
}

/// Validates `container` fields other than `name` (`image`, `registry`, `restart`, `options`, `commands`, `volumes`).
fn validate_container_fields(container: &Container) -> Result<(), RecipeError> {
    let label = container_label(&container.name);
    validate_container_image(&container.image, container.line, label)?;
    validate_optional_registry(&container.registry, container.line)?;
    validate_optional_token(
        &container.restart,
        RecipeErrorKind::InvalidRestartPolicy,
        container.line,
    )?;
    validate_option_entries(&container.options, container.line)?;
    validate_text_entries(
        &container.commands,
        RecipeErrorKind::InvalidCommand,
        container.line,
    )?;
    validate_volume_mounts(&container.volumes, container.line, label)
}

/// Validates that `image` is non-empty and satisfies [`is_valid_image_value`].
fn validate_container_image(image: &str, line: usize, label: &str) -> Result<(), RecipeError> {
    if image.is_empty() {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::MissingContainerImage,
            line,
            label,
        ));
    }
    if !is_valid_image_value(image) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidImage,
            line,
            image,
        ));
    }
    Ok(())
}

/// Validates that `options` forms a structurally valid container option sequence without Podoxide-managed flag overrides.
fn validate_option_entries(options: &[String], line: usize) -> Result<(), RecipeError> {
    if let Some(invalid_index) = option::find_invalid_option_index(options, OptionTarget::Container)
        && let Some(option) = options.get(invalid_index)
    {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidOption,
            line,
            option,
        ));
    }
    Ok(())
}

/// Validates that `value` (when non-empty) is a single token without leading hyphens, whitespace, or control characters.
fn validate_optional_token(
    value: &str,
    kind: RecipeErrorKind,
    line: usize,
) -> Result<(), RecipeError> {
    if !value.is_empty() && !string::is_valid_token(value) {
        return Err(RecipeError::at_line_or_none(kind, line, value));
    }
    Ok(())
}

/// Validates that every entry in `entries` satisfies [`string::is_valid_text`].
fn validate_text_entries(
    entries: &[String],
    kind: RecipeErrorKind,
    line: usize,
) -> Result<(), RecipeError> {
    for entry in entries {
        if !string::is_valid_text(entry) {
            return Err(RecipeError::at_line_or_none(kind, line, entry));
        }
    }
    Ok(())
}

/// Validates that every volume mount in `volumes` satisfies [`volume::is_valid_volume_mount`].
fn validate_volume_mounts(
    volumes: &[VolumeMount],
    line: usize,
    label: &str,
) -> Result<(), RecipeError> {
    for mount in volumes {
        if !volume::is_valid_volume_mount(mount) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidVolume,
                line,
                label,
            ));
        }
    }
    Ok(())
}
