// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods command list <recipe>`.

use std::fmt::Write as _;
use std::io::Write;

use crate::core::context::Context;
use crate::core::modes::targets;
use crate::core::pod::PodCommand;
use crate::core::recipe::{self, Recipe};
use crate::error::PodError;
use crate::io::log;
use crate::utilities::collection::{self, MAX_COLLECTION_PREALLOC};
use crate::utilities::format;

/// Initial byte capacity reserved for formatting a single command list line.
const INITIAL_COMMAND_LINE_CAPACITY: usize = 64;

/// Collects, sorts, and displays all valid maintenance commands defined in a target recipe.
///
/// # Workflow
///
/// 1. Extract `<recipe>` (`context.parameters[0]`).
/// 2. Verify that `<recipe>` is registered in `context.config.recipes.groups`.
/// 3. Read and validate only the single targeted recipe file (`<recipes.path>/<recipe>.pod`).
///    Do not read any other `.pod` files in the directory.
/// 4. If `recipe.pod.commands` is empty, print `"There are no commands defined in recipe '<recipe>'."`
///    and return `Ok(())`.
/// 5. Collect all valid command blocks, sort them alphabetically by command name, and emit a
///    warning (`log::write_warning`) for any command missing a `description` directive.
/// 6. Print the 1-based numbered command list (`"  <idx>) <name>: <description>"`).
///
/// # Errors
///
/// Returns [`PodError`] if `<recipe>` is missing, not registered in `pods.conf`, or if loading
/// and validating `<recipe>.pod` fails.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<(), PodError> {
    let target = targets::require_registered_recipe_name(context)?;
    let recipe = Recipe::inspect(&context.config, target)?;
    list_commands(&recipe, target, stdout, stderr);
    Ok(())
}

/// Formats a single 1-based indexed command entry into `buffer` for `pods command list`.
fn format_command_entry_into(
    buffer: &mut String,
    command: &PodCommand,
    index: usize,
    total: usize,
) {
    buffer.clear();
    let prefix = format::format_index_prefix(index, total);
    let description = command.description.trim();
    if description.is_empty() {
        let _ = write!(buffer, "  {prefix} {}", command.name);
    } else {
        let _ = write!(buffer, "  {prefix} {}: {description}", command.name);
    }
}

/// Collects all valid [`PodCommand`] definitions from `recipe.pod.commands` in alphabetical order,
/// emitting a warning to `stderr` for each valid command missing a description.
#[must_use]
fn get_valid_commands<'a, E: Write>(recipe: &'a Recipe, stderr: &mut E) -> Vec<&'a PodCommand> {
    if recipe.pod.commands.is_empty() {
        return Vec::new();
    }
    let capacity = collection::bounded_capacity(recipe.pod.commands.len(), MAX_COLLECTION_PREALLOC);
    let mut valid_commands = Vec::with_capacity(capacity);
    for (name, command) in &recipe.pod.commands {
        if !recipe::is_valid_pod_command(name, command) {
            continue;
        }
        if command.description.trim().is_empty() {
            log::write_warning(stderr, &format!("Command '{name}' has no description."));
        }
        valid_commands.push(command);
    }
    valid_commands
}

/// Formats and writes the command list for an already loaded `recipe` to `stdout` and `stderr`.
fn list_commands<W: Write, E: Write>(
    recipe: &Recipe,
    target: &str,
    stdout: &mut W,
    stderr: &mut E,
) {
    if recipe.pod.commands.is_empty() {
        log::write_print(
            stdout,
            &format!("There are no commands defined in recipe '{target}'."),
        );
        return;
    }
    let valid_commands = get_valid_commands(recipe, stderr);
    if valid_commands.is_empty() {
        log::write_print(
            stdout,
            &format!("There is no valid command in recipe '{target}'."),
        );
        return;
    }
    log::write_print(stdout, &format!("Commands for recipe '{target}':"));
    let total = valid_commands.len();
    let mut line_buffer = String::with_capacity(INITIAL_COMMAND_LINE_CAPACITY);
    for (zero_based, command) in valid_commands.iter().enumerate() {
        format_command_entry_into(&mut line_buffer, command, zero_based + 1, total);
        log::write_print(stdout, &line_buffer);
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use crate::core::config::Config;
    use crate::core::context::Context;
    use crate::core::pod::PodCommand;
    use crate::core::recipe::{self, Recipe};
    use crate::error::{CliErrorKind, ConfigErrorKind, PodError, RecipeErrorKind};
    use crate::io::system::fs;
    use crate::io::system::test_support::TestTempDir;
    use super::{get_valid_commands, handle, list_commands};

    const COMMANDS_RECIPE_PSL: &str = "\
pod cmd_pod {
    name \"Command Pod\"
    description \"A pod with commands.\"
    path /pods/cmd_pod
    registry docker.io

    command add_index {
        description \"Adds missing database indices.\"
        container *db
        user 33
        execute \"script.sh add-missing-indices\"
    }
    command run_absolute {
        container absolute_db
        execute \"script.sh run-absolute\"
    }
    command run_int_user {
        container absolute_db
        user 1000
        execute \"script.sh run-int-user\"
    }
    command run_int_container {
        container 1
        execute \"script.sh run-int-container\"
    }
    command run_int_container_2 {
        container 2
        execute \"script.sh run-int-container-2\"
    }
}
container {
    image alpine
    restart never
}
container *db {
    image postgres
    restart never
}
container absolute_db {
    image mariadb
    restart never
}
";

    #[test]
    fn get_valid_commands_filters_invalid_entries_and_emits_warnings() {
        let mut recipe = Recipe::new();
        let mut stderr = Vec::new();
        assert!(get_valid_commands(&recipe, &mut stderr).is_empty());
        assert!(stderr.is_empty());

        let mut valid_with_description = PodCommand::new();
        valid_with_description.name = String::from("add_index");
        valid_with_description.description = String::from("Adds missing database indices.");
        valid_with_description.container = String::from("*db");
        valid_with_description.execute = String::from("script.sh");
        recipe
            .pod
            .commands
            .insert(String::from("add_index"), valid_with_description);

        let mut valid_without_description = PodCommand::new();
        valid_without_description.name = String::from("run_absolute");
        valid_without_description.container = String::from("absolute_db");
        valid_without_description.execute = String::from("script.sh");
        recipe
            .pod
            .commands
            .insert(String::from("run_absolute"), valid_without_description);

        let mut empty_command = PodCommand::new();
        empty_command.name = String::from("empty_command");
        recipe
            .pod
            .commands
            .insert(String::from("empty_command"), empty_command);

        let mut mismatched_command = PodCommand::new();
        mismatched_command.name = String::from("other_name");
        mismatched_command.execute = String::from("script.sh");
        recipe
            .pod
            .commands
            .insert(String::from("mismatch"), mismatched_command);

        assert!(!recipe::is_valid_pod_command("1bad", &PodCommand::new()));

        for bad_execute in [
            "--privileged sh",
            "'--privileged' sh",
            "sh -c 'unclosed",
            "'' arg",
            "'my script.sh' arg",
        ] {
            let mut malformed = PodCommand::new();
            malformed.name = String::from("malformed");
            malformed.container = String::from("*db");
            malformed.execute = String::from(bad_execute);
            assert!(
                !recipe::is_valid_pod_command("malformed", &malformed),
                "expected malformed execute {bad_execute:?} to be rejected"
            );
        }

        let commands = get_valid_commands(&recipe, &mut stderr);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].name, "add_index");
        assert_eq!(commands[1].name, "run_absolute");
        let warnings = String::from_utf8(stderr).unwrap();
        assert!(warnings.contains("WARNING: Command 'run_absolute' has no description."));
        assert!(!warnings.contains("add_index"));
    }

    #[test]
    fn list_commands_handles_empty_invalid_and_padded_lists() {
        let empty_recipe = Recipe::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        list_commands(&empty_recipe, "recipe_011", &mut stdout, &mut stderr);
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "There are no commands defined in recipe 'recipe_011'.\n"
        );
        assert!(stderr.is_empty());

        let mut invalid_recipe = Recipe::new();
        invalid_recipe
            .pod
            .commands
            .insert(String::from("invalid_cmd"), PodCommand::new());
        let mut stdout = Vec::new();
        list_commands(&invalid_recipe, "test_recipe", &mut stdout, &mut stderr);
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "There is no valid command in recipe 'test_recipe'.\n"
        );

        let mut ten_recipe = Recipe::new();
        for index in 1..=10 {
            let name = format!("cmd_{index:02}");
            let mut command = PodCommand::new();
            command.name = name.clone();
            command.container = String::from("*db");
            command.execute = String::from("true");
            if index == 1 {
                command.description = String::from("First command.");
            }
            ten_recipe.pod.commands.insert(name, command);
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        list_commands(&ten_recipe, "ten_recipe", &mut stdout, &mut stderr);
        let stdout_text = String::from_utf8(stdout).unwrap();
        assert!(stdout_text.contains("Commands for recipe 'ten_recipe':\n"));
        assert!(stdout_text.contains("   1) cmd_01: First command.\n"));
        assert!(stdout_text.contains("   9) cmd_09\n"));
        assert!(stdout_text.contains("  10) cmd_10\n"));
    }

    #[test]
    fn list_with_outputs_sorted_commands_and_warnings() {
        let directory = TestTempDir::new("cmd_list_sorted");
        let recipe_path = directory.join("recipe_006_commands.pod");
        fs::write_file(&recipe_path, COMMANDS_RECIPE_PSL).unwrap();

        let mut config = Config::new();
        config.recipes.path = directory.to_path_buf();
        config.recipes.groups.insert(
            String::from("all"),
            vec![String::from("recipe_006_commands")],
        );

        let mut context = Context::new();
        context.config = config;
        context.parameters = vec![String::from("recipe_006_commands")];

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        handle(&context, &mut stdout, &mut stderr).unwrap();

        let stdout_text = String::from_utf8(stdout).unwrap();
        let stderr_text = String::from_utf8(stderr).unwrap();

        assert!(stderr_text.contains("WARNING: Command 'run_absolute' has no description.\n"));
        assert!(stderr_text.contains("WARNING: Command 'run_int_container' has no description.\n"));
        assert!(
            stderr_text.contains("WARNING: Command 'run_int_container_2' has no description.\n")
        );
        assert!(stderr_text.contains("WARNING: Command 'run_int_user' has no description.\n"));
        assert!(!stderr_text.contains("add_index"));

        let expected_list = "\
Commands for recipe 'recipe_006_commands':
  1) add_index: Adds missing database indices.
  2) run_absolute
  3) run_int_container
  4) run_int_container_2
  5) run_int_user
";
        assert_eq!(stdout_text, expected_list);

        // Incomplete command recipe fails handle at the command block's own line.
        fs::write_file(
            &directory.join("incomplete_cmd.pod"),
            "pod cmd_pod {\n    name \"Command Pod\"\n    path /pods/cmd_pod\n    registry docker.io\n    command missing_execute {\n        container *db\n    }\n}\ncontainer *db {\n    image postgres\n}\n",
        )
        .unwrap();
        context.config.recipes.groups.insert(
            String::from("incomplete"),
            vec![String::from("incomplete_cmd")],
        );
        context.parameters = vec![String::from("incomplete_cmd")];
        let incomplete_error = handle(&context, &mut Vec::new(), &mut Vec::new()).unwrap_err();
        assert!(matches!(
            incomplete_error,
            PodError::Recipe(recipe_error)
                if recipe_error.kind == RecipeErrorKind::InvalidCommand
                    && recipe_error.line == Some(5)
        ));
    }

    #[test]
    fn list_with_rejects_missing_and_unregistered_targets() {
        let mut context = Context::new();
        context.config =
            Config::from_str("recipes {\n    groups {\n        all recipe\n    }\n}").unwrap();

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let empty_error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match empty_error {
            PodError::Cli(cli_error) => assert_eq!(cli_error.kind, CliErrorKind::MissingTarget),
            other => panic!("expected PodError::Cli(MissingTarget), got {other:?}"),
        }

        context.parameters = vec![String::from("unknown")];
        let unknown_error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        match unknown_error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::RecipeNotFound);
            }
            other => panic!("expected PodError::Config(RecipeNotFound), got {other:?}"),
        }

        context.parameters = vec![String::from("../escape")];
        let invalid_target = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        assert!(matches!(
            invalid_target,
            PodError::Cli(cli_error) if cli_error.kind == CliErrorKind::InvalidTarget
        ));

        context.parameters = vec![String::from("recipe"), String::from("extra")];
        let extra_error = handle(&context, &mut stdout, &mut stderr).unwrap_err();
        assert!(matches!(
            extra_error,
            PodError::Cli(cli_error) if cli_error.kind == CliErrorKind::TooManyArguments
        ));
    }
}
