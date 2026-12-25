// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Container target resolution (`1..=N`, `*suffix`, exact name, or suffixed name) against a [`Recipe`].

use std::borrow::Cow;

use crate::core::container::{self, Container};
use crate::error::{RecipeError, RecipeErrorKind};
use crate::utilities::string;
use super::Recipe;

/// Matched 0-based container index and resolved container name.
pub(super) struct ResolvedContainer<'a> {
    pub(super) index: usize,
    pub(super) name: Cow<'a, str>,
}

/// Resolves `container_spec` (`1..=N`, `*suffix`, or name) against `recipe.containers`, returning the 0-based index and its resolved name.
pub(super) fn resolve_container_entry<'a>(
    recipe: &'a Recipe,
    container_spec: &str,
) -> Result<ResolvedContainer<'a>, RecipeError> {
    if !recipe.has_pod || !string::is_valid_pod_or_container_name(&recipe.pod.id) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::ContainerNotFound,
            recipe.pod.line,
            container_spec,
        ));
    }
    if !string::is_valid_text(container_spec) {
        return Err(RecipeError::without_line(
            RecipeErrorKind::ContainerNotFound,
            container_spec,
        ));
    }
    let trimmed_spec = container_spec.trim();
    if !trimmed_spec.starts_with('0')
        && let Some(index) =
            string::parse_ascii_u32(trimmed_spec).and_then(|value| usize::try_from(value).ok())
        && let Some(found) = resolve_by_index(recipe, index)?
    {
        return Ok(found);
    }
    let normalized = string::normalize_name(trimmed_spec);
    if let Some(suffix) = normalized.strip_prefix('*') {
        return resolve_by_suffix(recipe, suffix, container_spec);
    }
    if !string::is_valid_container_suffix(&normalized) {
        return Err(RecipeError::without_line(
            RecipeErrorKind::ContainerNotFound,
            container_spec,
        ));
    }
    if let Some(found) = find_container_by_exact_or_suffix(
        &recipe.containers,
        &recipe.pod.id,
        Some(&normalized),
        &normalized,
    ) {
        return Ok(found);
    }
    Err(RecipeError::without_line(
        RecipeErrorKind::ContainerNotFound,
        container_spec,
    ))
}

/// Searches `containers` in a single pass for an optional exact match on `exact` or a fallback match on `<pod_id>-<suffix>`.
#[must_use]
fn find_container_by_exact_or_suffix<'a>(
    containers: &'a [Container],
    pod_id: &str,
    exact: Option<&str>,
    suffix: &str,
) -> Option<ResolvedContainer<'a>> {
    let mut fallback = None;
    for (index, container) in containers.iter().enumerate() {
        let Ok(resolved) = resolve_stored_container_name(container, pod_id, index + 1) else {
            continue;
        };
        if exact.is_some_and(|expected| resolved.as_ref() == expected) {
            return Some(ResolvedContainer {
                index,
                name: resolved,
            });
        }
        if fallback.is_none()
            && resolved
                .strip_prefix(pod_id)
                .and_then(|rest| rest.strip_prefix('-'))
                == Some(suffix)
        {
            fallback = Some(ResolvedContainer {
                index,
                name: resolved,
            });
        }
    }
    fallback
}

/// Resolves a 1-based numeric container index (`1..=N`) against `recipe.containers`, returning `Ok(None)` when out of range.
fn resolve_by_index<'a>(
    recipe: &'a Recipe,
    index: usize,
) -> Result<Option<ResolvedContainer<'a>>, RecipeError> {
    let Some(zero_based) = index.checked_sub(1) else {
        return Ok(None);
    };
    let Some(container) = recipe.containers.get(zero_based) else {
        return Ok(None);
    };
    let resolved = resolve_stored_container_name(container, &recipe.pod.id, index)?;
    Ok(Some(ResolvedContainer {
        index: zero_based,
        name: resolved,
    }))
}

/// Resolves a `*suffix` container target after verifying that `suffix` is a valid non-empty suffix.
fn resolve_by_suffix<'a>(
    recipe: &'a Recipe,
    suffix: &str,
    raw_spec: &str,
) -> Result<ResolvedContainer<'a>, RecipeError> {
    if !string::is_valid_container_suffix(suffix) {
        return Err(RecipeError::without_line(
            RecipeErrorKind::ContainerNotFound,
            raw_spec,
        ));
    }
    if let Some(found) =
        find_container_by_exact_or_suffix(&recipe.containers, &recipe.pod.id, None, suffix)
    {
        return Ok(found);
    }
    Err(RecipeError::without_line(
        RecipeErrorKind::ContainerNotFound,
        raw_spec,
    ))
}

/// Returns the resolved container name without heap allocation when `container.name` is already valid.
fn resolve_stored_container_name<'a>(
    container: &'a Container,
    pod_id: &str,
    index: usize,
) -> Result<Cow<'a, str>, RecipeError> {
    if !container.name.is_empty() && string::is_valid_pod_or_container_name(&container.name) {
        return Ok(Cow::Borrowed(container.name.as_str()));
    }
    container::resolve_container_name_value(&container.name, pod_id, index, container.line)
        .map(Cow::Owned)
}
