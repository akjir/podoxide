// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods command exec <recipe> <command|index>`.

use std::io::Write;

use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod::PodCommand;
use crate::core::recipe::{self, Recipe};
use crate::error::{CliError, CliErrorKind, PodError, RecipeError, RecipeErrorKind};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{self, ExecContainer};
use crate::utilities::string;

/// Resolves and executes a predefined maintenance command declared in a recipe's `pod` block.
///
/// # Workflow
///
/// 1. Extract `<recipe>` (`context.parameters[0]`) and `<command|index>` (`context.parameters[1]`).
/// 2. Verify that `<recipe>` is registered in `context.config.recipes.groups`.
/// 3. Read and validate only the single targeted recipe file (`<recipes.path>/<recipe>.pod`).
///    Do not read any other `.pod` files in the directory.
/// 4. Resolve the target `command <name>` block from `recipe.pod.commands`:
///    - If `<command|index>` parses as a 1-based positive integer, collect and sort valid
///      commands alphabetically (suppressing missing-description warnings) and select the
///      command at that 1-based index.
///    - Otherwise, look up the command block by its exact identifier `<command>`.
/// 5. Validate that the resolved command block defines valid `container`, `execute`, and
///    optional `user` fields.
/// 6. Resolve `command.container` (`<index>`, `*<relative>`, `<relative>`, or `<full_name>`)
///    against the recipe's container list.
/// 7. Build and execute (or simulate) `podman exec -it [-u <user>] <container_name> <execute>`.
///
/// # Errors
///
/// Returns [`PodError`] if `<recipe>` or `<command|index>` is missing, the recipe is not
/// registered, reading or validating the `.pod` file fails, the command or target container
/// cannot be resolved, or `podman exec` fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    if let Some(extra) = context.parameters.get(2) {
        return Err(PodError::from(CliError::with_argument(
            CliErrorKind::TooManyArguments,
            extra,
        )));
    }
    let (Some(target), Some(command_spec)) =
        (context.parameters.first(), context.parameters.get(1))
    else {
        return Err(PodError::from(CliError::new(CliErrorKind::MissingTarget)));
    };
    if !string::is_valid_target_segment(target) {
        return Err(PodError::from(CliError::with_argument(
            CliErrorKind::InvalidTarget,
            target,
        )));
    }
    let recipe = targets::load_registered_recipe(context, target)?;
    exec_command(
        &recipe,
        command_spec,
        context.is_simulated(),
        stdout,
        stderr,
    )
}

/// Resolves, validates, and executes `command_spec` against an already loaded `recipe`.
///
/// # Errors
///
/// Returns [`PodError`] if `command_spec` cannot be resolved, the command definition is
/// incomplete or invalid, the target container does not exist, or `podman exec` fails.
fn exec_command<W: Write, E: Write>(
    recipe: &Recipe,
    command_spec: &str,
    simulate: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    let (key, command) = resolve_command(recipe, command_spec)?;
    let execute_tokens = recipe::validate_pod_command_tokens(key, command, command.line)?;
    let container_name =
        recipe
            .resolve_container_name(&command.container)
            .map_err(|mut error| {
                let line = if command.container_line > 0 {
                    command.container_line
                } else if command.line > 0 {
                    command.line
                } else {
                    recipe.pod.line
                };
                error.line = (line > 0).then_some(line);
                error
            })?;
    let prefix = format!(
        "Execute command '{}' in container '{container_name}': ",
        command.execute
    );
    podman::exec_container(
        &ExecContainer {
            command: &execute_tokens,
            container_name: &container_name,
            interactive: true,
            user: command.user.as_deref(),
        },
        &prefix,
        simulate,
        stdout,
        stderr,
    )
}

/// Resolves `command_spec` by 1-based numeric index or exact command name from `recipe.pod.commands`.
///
/// # Errors
///
/// Returns [`PodError`] with [`RecipeErrorKind::InvalidCommand`] (without blaming a recipe line)
/// when no command matches `command_spec`.
fn resolve_command<'a>(
    recipe: &'a Recipe,
    command_spec: &str,
) -> Result<(&'a str, &'a PodCommand), PodError> {
    if let Some(index) =
        string::parse_ascii_u32(command_spec).and_then(|value| usize::try_from(value).ok())
    {
        return index
            .checked_sub(1)
            .and_then(|zero_based| {
                recipe
                    .pod
                    .commands
                    .iter()
                    .filter(|(key, command)| recipe::is_valid_pod_command(key, command))
                    .nth(zero_based)
            })
            .map(|(key, command)| (key.as_str(), command))
            .ok_or_else(|| {
                PodError::from(RecipeError::without_line(
                    RecipeErrorKind::InvalidCommand,
                    command_spec,
                ))
            });
    }
    recipe
        .pod
        .commands
        .get_key_value(command_spec)
        .map(|(key, command)| (key.as_str(), command))
        .ok_or_else(|| {
            PodError::from(RecipeError::without_line(
                RecipeErrorKind::InvalidCommand,
                command_spec,
            ))
        })
}

#[cfg(test)]
#[path = "exec_tests.rs"]
mod tests;
