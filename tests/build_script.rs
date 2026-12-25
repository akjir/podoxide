// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Integration tests for compile-time version and Git metadata generation in `build_metadata.rs`.

#![forbid(unsafe_code)]

#[path = "../build_metadata.rs"]
mod build_metadata;

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};

use self::build_metadata::WorktreeState;

static TEMP_DIR_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let sequence = TEMP_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "podoxide_build_test_{}_{label}_{sequence}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_git_ok(working_dir: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command
        .current_dir(working_dir)
        .args(arguments)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        command.env_remove(variable);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?} failed in {}: {}",
        working_dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn format_full_version_handles_git_partial_and_non_git_states() {
    assert_eq!(
        build_metadata::format_full_version(
            "0.1.0",
            Some("48"),
            Some("d5f2403"),
            WorktreeState::Clean
        ),
        "0.1.0+48.d5f2403"
    );
    assert_eq!(
        build_metadata::format_full_version(
            "0.1.0",
            Some("48"),
            Some("d5f2403"),
            WorktreeState::Dirty
        ),
        "0.1.0+48.d5f2403.dev"
    );
    assert_eq!(
        build_metadata::format_full_version("0.1.0", None, None, WorktreeState::Clean),
        "0.1.0"
    );
    assert_eq!(
        build_metadata::format_full_version("0.1.0", None, None, WorktreeState::Dirty),
        "0.1.0"
    );
    assert_eq!(
        build_metadata::format_full_version("0.1.0", Some("5"), None, WorktreeState::Clean),
        "0.1.0+5.unknown"
    );
    assert_eq!(
        build_metadata::format_full_version("0.1.0", None, Some("abc1234"), WorktreeState::Dirty),
        "0.1.0+0.abc1234.dev"
    );
}

#[test]
fn parsers_validate_git_outputs_and_reject_malformed_values() {
    assert_eq!(build_metadata::parse_git_commit_count("48\n"), Some("48"));
    assert_eq!(
        build_metadata::parse_git_commit_count("  0 \r\n"),
        Some("0")
    );
    assert_eq!(build_metadata::parse_git_commit_count(""), None);
    assert_eq!(build_metadata::parse_git_commit_count("-1"), None);
    assert_eq!(build_metadata::parse_git_commit_count("12a"), None);

    assert_eq!(
        build_metadata::parse_git_commit_hash("d5f2403\n"),
        Some("d5f2403")
    );
    assert_eq!(
        build_metadata::parse_git_commit_hash("ABCDEF0\r\n"),
        Some("ABCDEF0")
    );
    assert_eq!(build_metadata::parse_git_commit_hash(""), None);
    assert_eq!(build_metadata::parse_git_commit_hash("unknown"), None);
    assert_eq!(build_metadata::parse_git_commit_hash("abc\ndef"), None);

    assert_eq!(
        build_metadata::parse_git_path(".git/HEAD\n"),
        Some(".git/HEAD")
    );
    assert_eq!(
        build_metadata::parse_git_path("dir with space/.git/HEAD\r\n"),
        Some("dir with space/.git/HEAD")
    );
    assert_eq!(build_metadata::parse_git_path("\n"), None);
    assert_eq!(
        build_metadata::parse_git_path(".git/HEAD\ncargo::warning=bad\n"),
        None
    );
}

#[test]
fn write_version_metadata_emits_clean_directives_outside_git() {
    let temp_dir = TempDirGuard::new("non_git");
    fs::create_dir_all(temp_dir.path.join("src")).unwrap();
    fs::write(temp_dir.path.join("Cargo.toml"), "[package]\n").unwrap();

    let mut output = Vec::new();
    build_metadata::write_version_metadata(&temp_dir.path, "0.1.0", &mut output).unwrap();
    let directives = String::from_utf8(output).unwrap();

    assert_eq!(
        directives,
        "cargo::rustc-env=PODOXIDE_FULL_VERSION=0.1.0\ncargo::rerun-if-changed=build.rs\ncargo::rerun-if-changed=build_metadata.rs\n"
    );
}

#[test]
fn write_version_metadata_handles_unborn_repo_packed_refs_dirty_and_worktree() {
    let temp_dir = TempDirGuard::new("git_scenarios");
    let main_repo = temp_dir.path.join("main");
    let worktree = temp_dir.path.join("worktree");
    fs::create_dir_all(main_repo.join("src")).unwrap();

    run_git_ok(&main_repo, &["init", "-q"]);
    run_git_ok(&main_repo, &["config", "user.email", "test@example.com"]);
    run_git_ok(&main_repo, &["config", "user.name", "Test User"]);

    // Unborn repo (no commits yet) must emit clean version and only existing paths.
    let mut unborn_output = Vec::new();
    build_metadata::write_version_metadata(&main_repo, "0.1.0", &mut unborn_output).unwrap();
    let unborn_text = String::from_utf8(unborn_output).unwrap();
    assert!(unborn_text.contains("cargo::rustc-env=PODOXIDE_FULL_VERSION=0.1.0\n"));
    assert!(unborn_text.contains("cargo::rerun-if-changed=build_metadata.rs\n"));
    assert!(!unborn_text.contains("packed-refs"));
    assert!(!unborn_text.contains("cargo:rustc-env"));
    assert!(!unborn_text.contains("cargo:rerun-if-changed"));

    // Commit source and embedded template files and verify clean repo metadata before packed-refs exists.
    fs::write(main_repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(main_repo.join("build.rs"), "fn main() {}\n").unwrap();
    fs::write(main_repo.join("build_metadata.rs"), "// metadata\n").unwrap();
    fs::write(main_repo.join("pods.conf"), "general {}\n").unwrap();
    fs::write(main_repo.join("recipe.pod"), "pod demo {}\n").unwrap();
    fs::write(main_repo.join("src/lib.rs"), "pub fn demo() {}\n").unwrap();
    run_git_ok(
        &main_repo,
        &[
            "add",
            "Cargo.toml",
            "build.rs",
            "build_metadata.rs",
            "pods.conf",
            "recipe.pod",
            "src/lib.rs",
        ],
    );
    run_git_ok(&main_repo, &["commit", "-q", "-m", "initial commit"]);

    let mut clean_output = Vec::new();
    build_metadata::write_version_metadata(&main_repo, "0.1.0", &mut clean_output).unwrap();
    let clean_text = String::from_utf8(clean_output).unwrap();
    assert!(clean_text.contains("cargo::rustc-env=PODOXIDE_FULL_VERSION=0.1.0+1."));
    assert!(!clean_text.contains(".dev\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=build.rs\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=build_metadata.rs\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=.git/HEAD\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=.git/index\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=.git/refs\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=Cargo.toml\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=pods.conf\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=recipe.pod\n"));
    assert!(clean_text.contains("cargo::rerun-if-changed=src\n"));
    assert!(!clean_text.contains("packed-refs"));

    // Pack refs and add a worktree; verify worktree path resolution and packed-refs tracking.
    run_git_ok(&main_repo, &["pack-refs", "--all"]);
    run_git_ok(
        &main_repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            worktree.to_str().unwrap(),
        ],
    );

    let mut worktree_output = Vec::new();
    build_metadata::write_version_metadata(&worktree, "0.1.0", &mut worktree_output).unwrap();
    let worktree_text = String::from_utf8(worktree_output).unwrap();
    assert!(worktree_text.contains("cargo::rustc-env=PODOXIDE_FULL_VERSION=0.1.0+1."));
    assert!(worktree_text.contains("worktrees/worktree/HEAD\n"));
    assert!(worktree_text.contains("worktrees/worktree/index\n"));
    assert!(worktree_text.contains("packed-refs\n"));
    assert!(worktree_text.contains("cargo::rerun-if-changed=Cargo.toml\n"));
    assert!(worktree_text.contains("cargo::rerun-if-changed=pods.conf\n"));
    assert!(worktree_text.contains("cargo::rerun-if-changed=recipe.pod\n"));
    assert!(worktree_text.contains("cargo::rerun-if-changed=src\n"));
    for line in worktree_text.lines() {
        if let Some(path) = line.strip_prefix("cargo::rerun-if-changed=")
            && path != "build.rs"
            && path != "build_metadata.rs"
        {
            assert!(
                worktree.join(path).exists(),
                "emitted rerun path must exist on disk: {path}"
            );
        }
    }

    // Make an unstaged source edit in the worktree and verify .dev suffix.
    fs::write(
        worktree.join("src/lib.rs"),
        "pub fn demo() { let _ = 1; }\n",
    )
    .unwrap();
    let mut dirty_output = Vec::new();
    build_metadata::write_version_metadata(&worktree, "0.1.0", &mut dirty_output).unwrap();
    let dirty_text = String::from_utf8(dirty_output).unwrap();
    assert!(
        dirty_text.lines().next().unwrap().ends_with(".dev"),
        "expected .dev suffix after unstaged edit in worktree: {dirty_text:?}"
    );
    run_git_ok(&worktree, &["checkout", "--", "src/lib.rs"]);

    // Deleted tracked file must mark the worktree dirty.
    fs::remove_file(worktree.join("pods.conf")).unwrap();
    let mut deleted_output = Vec::new();
    build_metadata::write_version_metadata(&worktree, "0.1.0", &mut deleted_output).unwrap();
    let deleted_text = String::from_utf8(deleted_output).unwrap();
    assert!(
        deleted_text.lines().next().unwrap().ends_with(".dev"),
        "expected .dev suffix after deleting tracked file: {deleted_text:?}"
    );
    run_git_ok(&worktree, &["checkout", "--", "pods.conf"]);

    // Edits to build.rs or build_metadata.rs must mark the worktree dirty.
    for build_file in ["build.rs", "build_metadata.rs"] {
        fs::write(worktree.join(build_file), "// modified\n").unwrap();
        let mut build_dirty = Vec::new();
        build_metadata::write_version_metadata(&worktree, "0.1.0", &mut build_dirty).unwrap();
        let build_text = String::from_utf8(build_dirty).unwrap();
        assert!(
            build_text.lines().next().unwrap().ends_with(".dev"),
            "expected .dev suffix after editing {build_file}: {build_text:?}"
        );
        run_git_ok(&worktree, &["checkout", "--", build_file]);
    }

    // Untracked file under src/ must mark dirty even when status.showUntrackedFiles=no.
    run_git_ok(&worktree, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(worktree.join("src/extra.rs"), "// untracked\n").unwrap();
    let mut untracked_output = Vec::new();
    build_metadata::write_version_metadata(&worktree, "0.1.0", &mut untracked_output).unwrap();
    let untracked_text = String::from_utf8(untracked_output).unwrap();
    assert!(
        untracked_text.lines().next().unwrap().ends_with(".dev"),
        "expected .dev suffix for untracked file despite status.showUntrackedFiles=no: {untracked_text:?}"
    );
}

#[test]
fn write_version_metadata_rejects_control_newlines_in_package_version() {
    let temp_dir = TempDirGuard::new("bad_version");
    for bad_version in ["1.0.0\ncargo::warning=injected", "1.0.0\r", "1.0.0\0"] {
        let mut output = Vec::new();
        let error =
            build_metadata::write_version_metadata(&temp_dir.path, bad_version, &mut output)
                .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert!(output.is_empty());
    }
}
