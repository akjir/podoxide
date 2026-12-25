// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Recipe model (`.pod`), PSL recipe loading, container name resolution, semantic validation, and pod/recipe lifecycle orchestration.

mod directives;
mod lifecycle;
mod parser;
mod resolve;
pub(crate) mod tokenizer;
mod update;
mod validation;

use std::path::Path;
use std::str::FromStr;

use crate::core::config::Config;
use crate::core::container::Container;
use crate::core::pod::Pod;
use crate::error::{PodError, RecipeError};
pub use self::lifecycle::{create, down, reload, remove, restart, start, stop, up};
pub(crate) use self::update::{pull_with_cache, update_with_cache};
pub(crate) use self::validation::{is_valid_pod_command, validate_pod_command_tokens};

/// File extension for PodScript Language recipe files.
pub const RECIPE_EXTENSION: &str = ".pod";

/// Declarative pod and container recipe loaded from a `.pod` file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Recipe {
    pub containers: Vec<Container>,
    pub has_pod: bool,
    pub pod: Pod,
}

impl Recipe {
    /// Creates a new [`Recipe`] with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads, parses, and semantically validates `<recipes.path>/<recipe_name>.pod` against `config`.
    ///
    /// # Errors
    ///
    /// Returns [`PodError`] when the recipe path is invalid, the file is missing, PSL parsing fails,
    /// or required pod and container fields are missing or invalid.
    pub fn inspect(config: &Config, recipe_name: &str) -> Result<Self, PodError> {
        let (mut recipe, content, display_path) = parser::load(&config.recipes.path, recipe_name)?;
        validation::validate_recipe_inner(&mut recipe, config, recipe_name)
            .map_err(|error| PodError::from(error.with_diagnostic(&content, &display_path)))?;
        Ok(recipe)
    }

    /// Reads the raw `.pod` file at `path`, mapping a missing file to [`RecipeErrorKind::NotFound`](crate::error::RecipeErrorKind::NotFound).
    ///
    /// # Errors
    ///
    /// Returns [`PodError`] with [`RecipeErrorKind::InvalidPath`](crate::error::RecipeErrorKind::InvalidPath) if `path` is not a valid `.pod`
    /// path, [`RecipeErrorKind::NotFound`](crate::error::RecipeErrorKind::NotFound) if `path` does not exist, or [`PodError::Io`] if reading
    /// the file fails.
    pub fn read_file(path: &Path) -> Result<String, PodError> {
        parser::validate_load_path(path)?;
        parser::read_validated_file(path)
    }

    /// Resolves a container reference (`1..=N`, `*suffix`, or name) to its 0-based index in `self.containers`.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] with [`RecipeErrorKind::ContainerNotFound`](crate::error::RecipeErrorKind::ContainerNotFound) when no container matches.
    pub fn resolve_container_index(&self, container_spec: &str) -> Result<usize, RecipeError> {
        resolve::resolve_container_entry(self, container_spec).map(|resolved| resolved.index)
    }

    /// Resolves a container reference (`1..=N`, `*suffix`, or name) against this recipe's containers.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] with [`RecipeErrorKind::ContainerNotFound`](crate::error::RecipeErrorKind::ContainerNotFound) when no container matches.
    pub fn resolve_container_name(&self, container_spec: &str) -> Result<String, RecipeError> {
        resolve::resolve_container_entry(self, container_spec)
            .map(|resolved| resolved.name.into_owned())
    }
}

impl FromStr for Recipe {
    type Err = PodError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        parser::parse_recipe_with_path(input, "<input>")
    }
}

#[cfg(test)]
mod directives_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod lifecycle_validation_tests;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
mod update_tests;
#[cfg(test)]
mod validation_tests;
