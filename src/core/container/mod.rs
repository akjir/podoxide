// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Container domain models (`container` blocks and `volume` mounts in `.pod` recipes) and Podman container lifecycle execution.

mod lifecycle;
mod update;
pub(crate) mod validation;
mod volume;

use crate::core::pod::Pod;
use crate::error::RecipeError;
pub use self::lifecycle::{create, down, reload, remove, restart, start, stop, up};
pub(crate) use self::lifecycle::{
    create_validated, create_validated_with_image, remove_validated, start_validated,
    stop_validated,
};
pub(crate) use self::update::{
    detect_stale_container_image, pull_resolved_with_cache, pull_with_cache, update_with_cache,
};
pub use self::validation::resolve_container_name_value;
pub use self::volume::is_valid_volume_mount;

/// Container specification and runtime arguments from a `container` block in a `.pod` recipe.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Container {
    pub commands: Vec<String>,
    pub image: String,
    pub image_line: usize,
    pub line: usize,
    pub name: String,
    pub options: Vec<String>,
    pub registry: String,
    pub restart: String,
    pub volumes: Vec<VolumeMount>,
}

impl Container {
    /// Creates a new [`Container`] with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves and normalizes the container name using `pod_id` and its 1-based `index`.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] when the configured container name is invalid.
    pub fn ensure_name(&mut self, pod_id: &str, index: usize) -> Result<(), RecipeError> {
        self.name = resolve_container_name_value(&self.name, pod_id, index, self.line)?;
        Ok(())
    }

    /// Validates that container fields (`name`, `image`, `registry`, `restart`, `options`, `commands`, and `volumes`) are well-formed.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] when `image` is missing or any container field is invalid.
    pub fn validate(&self) -> Result<(), RecipeError> {
        validation::validate_container(self)
    }

    /// Validates that this container and its parent `pod` satisfy all preconditions for `podman create`.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] when the container name, pod ID, pod publish/option entries, pod registry, container fields, or relative volume base directory are invalid.
    pub fn validate_create(&self, pod: &Pod) -> Result<(), RecipeError> {
        validation::validate_container_create(self, pod)
    }
}

/// Host-to-container volume mount specification from a `volume` directive inside a `container` block.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VolumeMount {
    pub container_dir: String,
    pub host_dir: String,
    pub options: String,
}

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod validation_tests;
#[cfg(test)]
mod volume_tests;
