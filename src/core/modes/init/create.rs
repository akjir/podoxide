// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods init` (template creation).

use std::io::{self, Write};
use std::path::Path;

use crate::core::config::DEFAULT_CONFIG_PATH;
use crate::core::context::Context;
use crate::error::PodError;
use crate::io::log;
use crate::io::system::fs::{self, TargetEntryKind};
use crate::utilities::path;

const CONFIG_TEMPLATE: &str = include_str!("../../../../pods.conf");
const DEFAULT_RECIPE_PATH: &str = "./recipe.pod";
const RECIPE_TEMPLATE: &str = include_str!("../../../../recipe.pod");

/// Outcome of creating or checking a single template file during `pods init`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TemplateWriteOutcome {
    /// Target regular file already existed and was preserved.
    AlreadyExists,
    /// Target file was newly created (or simulated as created).
    Created,
}

/// Initializes the current working directory by writing (or simulating writing) the root
/// `recipe.pod` and `pods.conf` templates to disk.
///
/// # Workflow
///
/// 1. Do not read `pods.conf` or any existing `.pod` files from disk; use the embedded
///    compile-time template strings (`recipe.pod` and `pods.conf`) and ignore
///    `context.config.path`.
/// 2. Check whether `./recipe.pod` or `./pods.conf` already exists as a directory or symlink;
///    abort with an error before writing if either target cannot be created as a file.
/// 3. Log `"Simulate mode is active."` via [`log::write_info`] when `context.flags.simulate`
///    is `true`.
/// 4. Resolve the absolute workspace directory path and log
///    `"Initializing workspace '<workspace>'."` via [`log::write_info`].
/// 5. Write `./recipe.pod` (unless `context.flags.simulate` is `true`) and log
///    `"Created 'recipe.pod'."` via [`log::write_info`], or log
///    `"File 'recipe.pod' already exists."` via [`log::write_warning`] without overwriting if
///    the file already exists.
/// 6. Write `./pods.conf` (unless `context.flags.simulate` is `true`) and log
///    `"Created 'pods.conf'."` via [`log::write_info`], or log
///    `"File 'pods.conf' already exists."` via [`log::write_warning`] without overwriting if
///    the file already exists.
///
/// # Errors
///
/// Returns [`PodError`] if either target path is an existing directory, symlink, or invalid
/// path, or if writing either template file fails.
pub fn handle<E: Write>(context: &Context, stderr: &mut E) -> Result<(), PodError> {
    let recipe_path = Path::new(DEFAULT_RECIPE_PATH);
    let config_path = Path::new(DEFAULT_CONFIG_PATH);
    create_files(recipe_path, config_path, context.flags.simulate(), stderr)
}

/// Validates that `recipe_path` and `config_path` are creatable files, logs workspace initialization, and writes (or simulates writing) or skips both embedded templates.
fn create_files<W: Write>(
    recipe_path: &Path,
    config_path: &Path,
    simulate: bool,
    stderr_writer: &mut W,
) -> Result<(), PodError> {
    let workspace_dir = path::parent_or_cur_dir(recipe_path);
    ensure_target_creatable(recipe_path, workspace_dir)?;
    ensure_target_creatable(config_path, workspace_dir)?;
    ensure_distinct_targets(recipe_path, config_path)?;
    let workspace_absolute_path = fs::get_absolute_path(workspace_dir);
    let recipe_outcome =
        write_template_file(recipe_path, workspace_dir, RECIPE_TEMPLATE, simulate)?;
    let config_outcome =
        match write_template_file(config_path, workspace_dir, CONFIG_TEMPLATE, simulate) {
            Ok(outcome) => outcome,
            Err(error) => {
                if !simulate && recipe_outcome == TemplateWriteOutcome::Created {
                    fs::remove_file_if_exists(recipe_path);
                }
                return Err(error);
            }
        };
    if simulate {
        log::write_info(stderr_writer, "Simulate mode is active.");
    }
    log::write_info(
        stderr_writer,
        &format!(
            "Initializing workspace '{}'.",
            workspace_absolute_path.display()
        ),
    );
    log_template_outcome(recipe_path, workspace_dir, recipe_outcome, stderr_writer);
    log_template_outcome(config_path, workspace_dir, config_outcome, stderr_writer);
    Ok(())
}

/// Builds an `AlreadyExists` error indicating that a directory already exists at `path`.
fn directory_exists_error(path: &Path, workspace_dir: &Path) -> PodError {
    let display_path = path::relative_display_path(path, workspace_dir);
    PodError::from(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "cannot create file '{}': a directory with the same name already exists",
            display_path.display()
        ),
    ))
}

/// Verifies that `recipe_path` and `config_path` do not resolve to the same filesystem location.
fn ensure_distinct_targets(recipe_path: &Path, config_path: &Path) -> Result<(), PodError> {
    if fs::get_absolute_path(recipe_path) == fs::get_absolute_path(config_path) {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "target paths '{}' and '{}' must not point to the same file",
                recipe_path.display(),
                config_path.display()
            ),
        )));
    }
    Ok(())
}

/// Verifies that `path` is a safe target path and not an existing directory, symlink, or special file.
fn ensure_target_creatable(path: &Path, workspace_dir: &Path) -> Result<(), PodError> {
    if !path::is_valid_target_path(path) {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid target path '{}'", path.display()),
        )));
    }
    match fs::classify_target_entry(path)? {
        TargetEntryKind::Directory => Err(directory_exists_error(path, workspace_dir)),
        TargetEntryKind::Missing | TargetEntryKind::RegularFile => Ok(()),
        TargetEntryKind::SymlinkOrSpecial => Err(invalid_symlink_or_special_error(path)),
    }
}

/// Builds an `InvalidInput` error indicating that `path` is a symlink or special file.
fn invalid_symlink_or_special_error(path: &Path) -> PodError {
    PodError::from(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "target path '{}' must be a regular file and not a symlink",
            path.display()
        ),
    ))
}

/// Emits the initialization info or existing-file warning for `path` to `stderr_writer`.
fn log_template_outcome<W: Write>(
    path: &Path,
    workspace_dir: &Path,
    outcome: TemplateWriteOutcome,
    stderr_writer: &mut W,
) {
    let display_path = path::relative_display_path(path, workspace_dir);
    match outcome {
        TemplateWriteOutcome::AlreadyExists => {
            log::write_warning(
                stderr_writer,
                &format!("File '{}' already exists.", display_path.display()),
            );
        }
        TemplateWriteOutcome::Created => {
            log::write_info(
                stderr_writer,
                &format!("Created '{}'.", display_path.display()),
            );
        }
    }
}

/// Writes `content` atomically to `path` unless `simulate` is `true`, returning whether the file was newly created or already existed.
fn write_template_file(
    path: &Path,
    workspace_dir: &Path,
    content: &str,
    simulate: bool,
) -> Result<TemplateWriteOutcome, PodError> {
    if simulate {
        return match fs::classify_target_entry(path)? {
            TargetEntryKind::Directory => Err(directory_exists_error(path, workspace_dir)),
            TargetEntryKind::Missing => Ok(TemplateWriteOutcome::Created),
            TargetEntryKind::RegularFile => Ok(TemplateWriteOutcome::AlreadyExists),
            TargetEntryKind::SymlinkOrSpecial => Err(invalid_symlink_or_special_error(path)),
        };
    }
    let Err(error) = fs::write_file_exclusive(path, content) else {
        return Ok(TemplateWriteOutcome::Created);
    };
    if !matches!(&error, PodError::Io(io_error) if io_error.kind() == io::ErrorKind::AlreadyExists)
    {
        return Err(error);
    }
    match fs::classify_target_entry(path)? {
        TargetEntryKind::Directory => Err(directory_exists_error(path, workspace_dir)),
        TargetEntryKind::Missing => {
            fs::write_file_exclusive(path, content)?;
            Ok(TemplateWriteOutcome::Created)
        }
        TargetEntryKind::RegularFile => Ok(TemplateWriteOutcome::AlreadyExists),
        TargetEntryKind::SymlinkOrSpecial => Err(invalid_symlink_or_special_error(path)),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs as std_fs;
    use std::io;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::{self as unix_fs, PermissionsExt};
    use std::path::{Path, PathBuf};

    use crate::core::config::{Config, DEFAULT_CONFIG_PATH};
    use crate::core::context::Context;
    use crate::error::PodError;
    use crate::io::psl;
    use crate::io::system::fs;
    use crate::io::system::test_support::TestTempDir;
    use super::{
        CONFIG_TEMPLATE, DEFAULT_RECIPE_PATH, RECIPE_TEMPLATE, create_files,
        ensure_target_creatable, handle,
    };

    #[test]
    fn create_files_simulates_without_writing_files() {
        let temp_dir = TestTempDir::new("init_simulate");
        let recipe_path = temp_dir.join("recipe.pod");
        let config_path = temp_dir.join("pods.conf");
        let mut stderr = Vec::new();

        create_files(&recipe_path, &config_path, true, &mut stderr).unwrap();

        let log_output = String::from_utf8(stderr).unwrap();
        let workspace_abs = fs::get_absolute_path(&temp_dir);
        assert_eq!(
            log_output
                .matches("INFO: Simulate mode is active.\n")
                .count(),
            1
        );
        assert!(log_output.contains(&format!(
            "INFO: Initializing workspace '{}'.\n",
            workspace_abs.display()
        )));
        assert!(log_output.contains("INFO: Created 'recipe.pod'.\n"));
        assert!(log_output.contains("INFO: Created 'pods.conf'.\n"));
        assert!(!recipe_path.is_file());
        assert!(!config_path.is_file());

        // Existing file still triggers warning in simulate mode without writing missing file
        fs::write_file(&recipe_path, "existing recipe").unwrap();
        let mut stderr_existing = Vec::new();
        create_files(&recipe_path, &config_path, true, &mut stderr_existing).unwrap();
        let output_existing = String::from_utf8(stderr_existing).unwrap();
        assert!(output_existing.contains("INFO: Simulate mode is active.\n"));
        assert!(output_existing.contains("WARNING: File 'recipe.pod' already exists.\n"));
        assert!(output_existing.contains("INFO: Created 'pods.conf'.\n"));
        assert!(!config_path.is_file());
    }

    #[test]
    fn create_files_warns_on_existing_files_and_rejects_directories() {
        let temp_dir = TestTempDir::new("init_existing");
        let recipe_path = temp_dir.join("recipe.pod");
        let config_path = temp_dir.join("pods.conf");

        // 1. Existing recipe.pod file: warns and still creates pods.conf
        fs::write_file(&recipe_path, "existing recipe").unwrap();
        let mut stderr = Vec::new();
        create_files(&recipe_path, &config_path, false, &mut stderr).unwrap();
        let output_first = String::from_utf8(stderr).unwrap();
        assert!(output_first.contains("WARNING: File 'recipe.pod' already exists.\n"));
        assert!(output_first.contains("INFO: Created 'pods.conf'.\n"));
        assert_eq!(fs::read_file(&recipe_path).unwrap(), "existing recipe");
        assert_eq!(fs::read_file(&config_path).unwrap(), CONFIG_TEMPLATE);
        std_fs::remove_file(&recipe_path).unwrap();
        std_fs::remove_file(&config_path).unwrap();

        // 2. Existing pods.conf file: creates recipe.pod and warns for pods.conf
        fs::write_file(&config_path, "existing config").unwrap();
        let mut stderr = Vec::new();
        create_files(&recipe_path, &config_path, false, &mut stderr).unwrap();
        let output_second = String::from_utf8(stderr).unwrap();
        assert!(output_second.contains("INFO: Created 'recipe.pod'.\n"));
        assert!(output_second.contains("WARNING: File 'pods.conf' already exists.\n"));
        assert_eq!(fs::read_file(&recipe_path).unwrap(), RECIPE_TEMPLATE);
        assert_eq!(fs::read_file(&config_path).unwrap(), "existing config");

        // 3. Both files already exist: warns for both and preserves contents
        let mut stderr = Vec::new();
        create_files(&recipe_path, &config_path, false, &mut stderr).unwrap();
        let output_both = String::from_utf8(stderr).unwrap();
        assert!(output_both.contains("WARNING: File 'recipe.pod' already exists.\n"));
        assert!(output_both.contains("WARNING: File 'pods.conf' already exists.\n"));
        assert_eq!(fs::read_file(&recipe_path).unwrap(), RECIPE_TEMPLATE);
        assert_eq!(fs::read_file(&config_path).unwrap(), "existing config");
        std_fs::remove_file(&recipe_path).unwrap();
        std_fs::remove_file(&config_path).unwrap();

        // 4. Existing recipe.pod directory/folder: returns error without creating pods.conf
        std_fs::create_dir_all(&recipe_path).unwrap();
        let mut stderr = Vec::new();
        let recipe_dir_err =
            create_files(&recipe_path, &config_path, false, &mut stderr).unwrap_err();
        match &recipe_dir_err {
            PodError::Io(error) => assert_eq!(error.kind(), io::ErrorKind::AlreadyExists),
            other => panic!("expected PodError::Io(AlreadyExists), got {other:?}"),
        }
        assert!(recipe_dir_err.to_string().contains(
            "cannot create file 'recipe.pod': a directory with the same name already exists"
        ));
        assert!(!config_path.is_file());
        assert!(stderr.is_empty());
        std_fs::remove_dir_all(&recipe_path).unwrap();

        // 5. Existing pods.conf directory/folder: returns error without creating recipe.pod
        std_fs::create_dir_all(&config_path).unwrap();
        let config_dir_err =
            create_files(&recipe_path, &config_path, false, &mut stderr).unwrap_err();
        match &config_dir_err {
            PodError::Io(error) => assert_eq!(error.kind(), io::ErrorKind::AlreadyExists),
            other => panic!("expected PodError::Io(AlreadyExists), got {other:?}"),
        }
        assert!(config_dir_err.to_string().contains(
            "cannot create file 'pods.conf': a directory with the same name already exists"
        ));
        assert!(!recipe_path.is_file());
        assert!(stderr.is_empty());
    }

    #[test]
    fn create_files_writes_valid_root_templates_and_logs_info() {
        let temp_dir = TestTempDir::new("init_templates");
        let recipe_path = temp_dir.join("recipe.pod");
        let config_path = temp_dir.join("pods.conf");
        let mut stderr = Vec::new();

        create_files(&recipe_path, &config_path, false, &mut stderr).unwrap();

        let log_output = String::from_utf8(stderr).unwrap();
        let workspace_abs = fs::get_absolute_path(&temp_dir);
        assert!(!log_output.contains("INFO: Simulate mode is active.\n"));
        assert!(log_output.contains(&format!(
            "INFO: Initializing workspace '{}'.\n",
            workspace_abs.display()
        )));
        assert!(log_output.contains("INFO: Created 'recipe.pod'.\n"));
        assert!(log_output.contains("INFO: Created 'pods.conf'.\n"));

        let written_recipe = fs::read_file(&recipe_path).unwrap();
        let written_config = fs::read_file(&config_path).unwrap();
        let root_recipe = fs::read_file(Path::new(DEFAULT_RECIPE_PATH)).unwrap();
        let root_config = fs::read_file(Path::new(DEFAULT_CONFIG_PATH)).unwrap();

        assert_eq!(written_recipe, RECIPE_TEMPLATE);
        assert_eq!(written_recipe, root_recipe);
        assert_eq!(written_config, CONFIG_TEMPLATE);
        assert_eq!(written_config, root_config);

        let loaded_config = Config::load(&config_path).unwrap();
        assert_eq!(loaded_config.editor, "vim");
        assert!(loaded_config.simulate);
        assert_eq!(
            loaded_config.recipes.groups.get("all"),
            Some(&vec![String::from("recipe")])
        );

        let parsed_recipe = psl::parse_psl(&written_recipe).unwrap();
        assert_eq!(parsed_recipe.blocks.len(), 3);
        assert_eq!(parsed_recipe.blocks[0].name, "pod");
        assert_eq!(parsed_recipe.blocks[1].name, "container");
        assert_eq!(parsed_recipe.blocks[2].name, "container");
    }

    #[test]
    fn handle_and_path_edge_cases_and_symlink_protection() {
        let mut context = Context::new();
        context.flags.set_simulate(true);
        context.config.path = PathBuf::from("/nonexistent_ignored_dir/custom.conf");
        assert!(handle(&context, &mut Vec::new()).is_ok());

        assert!(ensure_target_creatable(Path::new(""), Path::new(".")).is_err());
        assert!(ensure_target_creatable(Path::new("../pods.conf"), Path::new(".")).is_err());
        assert!(ensure_target_creatable(Path::new("/tmp/../pods.conf"), Path::new(".")).is_err());
        for malformed in [
            "./pods.conf/",
            "./-pods.conf",
            "./.conf",
            "./..conf",
            "./pods\n.conf",
            "./pods\u{202e}.conf",
        ] {
            assert!(
                ensure_target_creatable(Path::new(malformed), Path::new(".")).is_err(),
                "expected error for malformed path {malformed:?}"
            );
        }
        let non_utf8_path = PathBuf::from(OsString::from_vec(vec![b'.', b'/', 0xFF, b'.', b'c']));
        assert!(ensure_target_creatable(&non_utf8_path, Path::new(".")).is_err());

        let temp_dir = TestTempDir::new("init_symlinks");
        let existing_dir = temp_dir.join("real_dir");
        std_fs::create_dir_all(&existing_dir).unwrap();
        let symlink_to_dir = temp_dir.join("dir_link.pod");
        unix_fs::symlink(&existing_dir, &symlink_to_dir).unwrap();
        let symlink_dir_error = ensure_target_creatable(&symlink_to_dir, &temp_dir).unwrap_err();
        assert!(
            matches!(
                symlink_dir_error,
                PodError::Io(ref error) if error.kind() == io::ErrorKind::InvalidInput
            ),
            "symlink to directory must return InvalidInput, got: {symlink_dir_error:?}"
        );
        std_fs::remove_file(&symlink_to_dir).unwrap();

        let existing_file = temp_dir.join("real_file.pod");
        fs::write_file(&existing_file, "existing").unwrap();
        let symlink_to_file = temp_dir.join("file_link.pod");
        unix_fs::symlink(&existing_file, &symlink_to_file).unwrap();
        let symlink_file_error = ensure_target_creatable(&symlink_to_file, &temp_dir).unwrap_err();
        assert!(
            matches!(
                symlink_file_error,
                PodError::Io(ref error) if error.kind() == io::ErrorKind::InvalidInput
            ),
            "symlink to file must return InvalidInput, got: {symlink_file_error:?}"
        );
        std_fs::remove_file(&symlink_to_file).unwrap();

        let dangling_target = temp_dir.join("missing_target.pod");
        let dangling_recipe = temp_dir.join("recipe.pod");
        let config_path = temp_dir.join("pods.conf");
        unix_fs::symlink(&dangling_target, &dangling_recipe).unwrap();

        let mut stderr = Vec::new();
        assert!(create_files(&dangling_recipe, &config_path, false, &mut stderr).is_err());
        assert!(!dangling_target.is_file());
        assert!(!config_path.is_file());
        assert!(stderr.is_empty());
        std_fs::remove_file(&dangling_recipe).unwrap();

        // Dangling symlink on config_path must not leave recipe.pod orphaned
        let dangling_config_target = temp_dir.join("missing_target.conf");
        unix_fs::symlink(&dangling_config_target, &config_path).unwrap();
        assert!(create_files(&dangling_recipe, &config_path, false, &mut stderr).is_err());
        assert!(!dangling_recipe.is_file());
        assert!(!dangling_config_target.is_file());
        assert!(stderr.is_empty());
        std_fs::remove_file(&config_path).unwrap();

        // Missing parent directory on config_path must not leave recipe.pod orphaned
        let missing_parent_config = temp_dir.join("missing_dir").join("pods.conf");
        assert!(
            create_files(&dangling_recipe, &missing_parent_config, false, &mut stderr).is_err()
        );
        assert!(!dangling_recipe.is_file());
        assert!(stderr.is_empty());

        // Colliding target paths must be rejected before writing
        let dot_recipe = temp_dir.join("./recipe.pod");
        let same_err =
            create_files(&dangling_recipe, &dangling_recipe, false, &mut stderr).unwrap_err();
        assert!(
            same_err
                .to_string()
                .contains("must not point to the same file")
        );
        assert!(!same_err.to_string().contains('!'));
        assert!(create_files(&dangling_recipe, &dot_recipe, false, &mut stderr).is_err());
        assert!(!dangling_recipe.is_file());
        assert!(stderr.is_empty());

        // Write-only existing file must warn without overwriting
        fs::write_file(&config_path, "protected write-only").unwrap();
        std_fs::set_permissions(&config_path, std_fs::Permissions::from_mode(0o200)).unwrap();
        create_files(&dangling_recipe, &config_path, false, &mut stderr).unwrap();
        assert!(dangling_recipe.is_file());
        assert!(
            String::from_utf8(stderr)
                .unwrap()
                .contains("WARNING: File 'pods.conf' already exists.\n")
        );
        std_fs::set_permissions(&config_path, std_fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_file(&config_path).unwrap(), "protected write-only");

        // Rollback must delete newly created recipe.pod if config_path write fails in a read-only parent
        let rollback_dir = TestTempDir::new("init_rollback");
        let readonly_config_dir = rollback_dir.join("readonly_parent");
        std_fs::create_dir_all(&readonly_config_dir).unwrap();
        let new_recipe = rollback_dir.join("recipe.pod");
        let blocked_config = readonly_config_dir.join("pods.conf");
        std_fs::set_permissions(&readonly_config_dir, std_fs::Permissions::from_mode(0o500))
            .unwrap();
        let write_blocked = std_fs::File::create(&blocked_config).is_err();
        let mut rollback_stderr = Vec::new();
        let rollback_result =
            create_files(&new_recipe, &blocked_config, false, &mut rollback_stderr);
        std_fs::set_permissions(&readonly_config_dir, std_fs::Permissions::from_mode(0o700))
            .unwrap();
        if write_blocked {
            assert!(rollback_result.is_err());
            assert!(
                !new_recipe.is_file(),
                "newly created recipe.pod must be rolled back when pods.conf fails"
            );
            assert!(rollback_stderr.is_empty());
        }
    }
}
