// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods recipe [show] <recipe>`.

use std::io::Write;

use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::recipe::Recipe;
use crate::error::PodError;
use crate::io::log;

/// Reads a single `.pod` recipe file and outputs its raw contents prefixed with 1-based line
/// numbers.
///
/// # Workflow
///
/// 1. Extract `<recipe>` (`context.parameters[0]`) and verify that `<recipe>` belongs to at
///    least one group in `context.config.recipes.groups`.
/// 2. Construct `<recipes.path>/<recipe>.pod` and read only the raw text lines of that single
///    file. Do not parse or validate the file into a PSL AST, and do not read any other
///    `.pod` files.
/// 3. Print each line prefixed with its 1-based line number via [`log::write_numbered_lines`].
///
/// # Errors
///
/// Returns [`PodError`] if `<recipe>` is not registered in `pods.conf` or if reading the
/// `.pod` file from disk fails.
pub fn handle<W: Write>(context: &Context, stdout: &mut W) -> Result<(), PodError> {
    let recipe_name = targets::require_registered_recipe_name(context)?;
    let recipe_path = targets::build_recipe_path(&context.config.recipes.path, recipe_name)?;
    let content = Recipe::read_file(&recipe_path)?;
    log::write_numbered_lines(stdout, &content);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs as std_fs;

    use crate::core::context::Context;
    use crate::error::{CliErrorKind, ConfigErrorKind, PodError, RecipeErrorKind};
    use crate::io::system::fs;
    use crate::io::system::test_support::TestTempDir;
    use super::handle;

    #[test]
    fn show_with_outputs_numbered_lines_without_parsing_psl() {
        let temp_dir = TestTempDir::new("recipe_show_lines");
        // Write raw non-PSL content to prove show_with never parses the .pod file into an AST.
        fs::write_file(
            &temp_dir.join("recipe_002_no_pod.pod"),
            "return {\n    name = \"nopod\",\n}\n",
        )
        .unwrap();

        let mut context = Context::new();
        context.config.recipes.path = temp_dir.to_path_buf();
        context.config.recipes.groups.insert(
            String::from("all"),
            vec![
                String::from("recipe_002_no_pod"),
                String::from("recipe_000_unknown"),
            ],
        );
        context.parameters = vec![String::from("recipe_002_no_pod")];

        let mut stdout = Vec::new();
        handle(&context, &mut stdout).unwrap();
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "  1: return {\n  2:     name = \"nopod\",\n  3: }\n"
        );
    }

    #[test]
    fn show_with_rejects_missing_target_unregistered_recipe_and_missing_or_non_regular_file() {
        let temp_dir = TestTempDir::new("recipe_show_errors");
        let dir_as_recipe = temp_dir.join("dir_recipe.pod");
        std_fs::create_dir_all(&dir_as_recipe).unwrap();

        let mut context = Context::new();
        context.config.recipes.path = temp_dir.to_path_buf();
        context.config.recipes.groups.insert(
            String::from("all"),
            vec![
                String::from("recipe_000_unknown"),
                String::from("dir_recipe"),
            ],
        );

        let mut stdout = Vec::new();
        let missing_target = handle(&context, &mut stdout).unwrap_err();
        match missing_target {
            PodError::Cli(cli_error) => assert_eq!(cli_error.kind, CliErrorKind::MissingTarget),
            other => panic!("expected PodError::Cli(MissingTarget), got {other:?}"),
        }

        context.parameters = vec![String::from("unknown")];
        let unregistered = handle(&context, &mut stdout).unwrap_err();
        match unregistered {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::RecipeNotFound);
            }
            other => panic!("expected PodError::Config(RecipeNotFound), got {other:?}"),
        }

        context.parameters = vec![String::from("recipe_000_unknown")];
        let missing_file = handle(&context, &mut stdout).unwrap_err();
        match missing_file {
            PodError::Recipe(recipe_error) => {
                assert_eq!(recipe_error.kind, RecipeErrorKind::NotFound);
            }
            other => panic!("expected PodError::Recipe(NotFound), got {other:?}"),
        }

        context.parameters = vec![String::from("dir_recipe")];
        let non_regular = handle(&context, &mut stdout).unwrap_err();
        assert!(matches!(non_regular, PodError::Io(_)));
    }
}
