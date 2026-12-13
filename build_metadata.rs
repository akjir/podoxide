// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Pure Git and Cargo build-script metadata formatting and rerun-directive helpers.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

/// Arguments for resolving all tracked Git metadata paths and the short `HEAD` hash in one `git rev-parse` invocation.
const GIT_HEAD_AND_PATH_ARGS: [&str; 11] = [
    "rev-parse",
    "--git-path",
    "HEAD",
    "--git-path",
    "index",
    "--git-path",
    "packed-refs",
    "--git-path",
    "refs",
    "--short",
    "HEAD",
];
/// Arguments for resolving all tracked Git metadata paths in one `git rev-parse` invocation.
const GIT_PATH_REV_PARSE_ARGS: [&str; 9] = [
    "rev-parse",
    "--git-path",
    "HEAD",
    "--git-path",
    "index",
    "--git-path",
    "packed-refs",
    "--git-path",
    "refs",
];
/// Number of Git metadata paths tracked for Cargo rerun directives.
const GIT_RERUN_TARGET_COUNT: usize = 4;
/// Repository source and embedded template paths tracked inside Git checkouts so unstaged edits refresh `.dev` metadata.
const WORKTREE_RERUN_TARGETS: [&str; 4] = ["Cargo.toml", "pods.conf", "recipe.pod", "src"];

/// Cleanliness state of the Git working tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorktreeState {
    /// Working tree has no uncommitted modifications or untracked files.
    Clean,
    /// Working tree has uncommitted modifications or untracked files.
    Dirty,
}

/// Formats the compile-time version string from package and Git metadata.
#[must_use]
pub(crate) fn format_full_version(
    package_version: &str,
    commit_count: Option<&str>,
    commit_hash: Option<&str>,
    worktree_state: WorktreeState,
) -> String {
    if commit_count.is_none() && commit_hash.is_none() {
        return package_version.to_owned();
    }
    let count = commit_count.unwrap_or("0");
    let hash = commit_hash.unwrap_or("unknown");
    let suffix = match worktree_state {
        WorktreeState::Clean => "",
        WorktreeState::Dirty => ".dev",
    };
    format!("{package_version}+{count}.{hash}{suffix}")
}

/// Validates and trims raw `git rev-list --count HEAD` output into an ASCII digit string.
#[must_use]
pub(crate) fn parse_git_commit_count(raw_output: &str) -> Option<&str> {
    let count = raw_output.trim();
    if count.is_empty() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(count)
}

/// Validates and trims raw `git rev-parse --short HEAD` output into an ASCII hexadecimal hash.
#[must_use]
pub(crate) fn parse_git_commit_hash(raw_output: &str) -> Option<&str> {
    let hash = raw_output.trim();
    if hash.is_empty() || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(hash)
}

/// Strips trailing line endings from `git rev-parse --git-path` output and rejects control newlines.
#[must_use]
pub(crate) fn parse_git_path(raw_output: &str) -> Option<&str> {
    let path = raw_output.trim_end_matches(['\r', '\n']);
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    Some(path)
}

/// Emits Edition 2024 `cargo::` version and rerun directives for `working_dir` to `writer`.
///
/// # Errors
///
/// Returns [`io::Error`] if writing Cargo build directives to `writer` fails.
pub(crate) fn write_version_metadata<W: Write>(
    working_dir: &Path,
    package_version: &str,
    writer: &mut W,
) -> io::Result<()> {
    let commit_count = query_git_commit_count(working_dir);
    let (commit_hash, git_paths) = if commit_count.is_some() {
        query_git_head_and_paths(working_dir)
    } else {
        (None, collect_git_rerun_paths(working_dir))
    };
    let worktree_state = if commit_count.is_some() || commit_hash.is_some() {
        detect_worktree_state(working_dir)
    } else {
        WorktreeState::Clean
    };

    let full_version = format_full_version(
        package_version,
        commit_count.as_deref(),
        commit_hash.as_deref(),
        worktree_state,
    );
    writeln!(
        writer,
        "cargo::rustc-env=PODOXIDE_FULL_VERSION={full_version}"
    )?;
    writeln!(writer, "cargo::rerun-if-changed=build.rs")?;
    writeln!(writer, "cargo::rerun-if-changed=build_metadata.rs")?;

    if git_paths.is_empty() {
        return Ok(());
    }
    for git_path in git_paths {
        writeln!(writer, "cargo::rerun-if-changed={git_path}")?;
    }
    for source_target in WORKTREE_RERUN_TARGETS {
        if working_dir.join(source_target).exists() {
            writeln!(writer, "cargo::rerun-if-changed={source_target}")?;
        }
    }
    Ok(())
}

/// Filters parsed `git rev-parse --git-path` output lines to paths that exist on disk under `working_dir`.
fn collect_existing_git_paths<'a, I>(working_dir: &Path, lines: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut paths = Vec::with_capacity(GIT_RERUN_TARGET_COUNT);
    for line in lines {
        let Some(resolved) = parse_git_path(line) else {
            continue;
        };
        if working_dir.join(resolved).exists() {
            paths.push(resolved.to_owned());
        }
    }
    paths
}

/// Resolves existing Git metadata paths relative to `working_dir` in a single `git rev-parse` call.
fn collect_git_rerun_paths(working_dir: &Path) -> Vec<String> {
    let Some(output) = run_git_stdout(working_dir, &GIT_PATH_REV_PARSE_ARGS) else {
        return Vec::new();
    };
    collect_existing_git_paths(working_dir, output.lines())
}

/// Returns whether the Git working tree at `working_dir` has uncommitted or untracked changes.
fn detect_worktree_state(working_dir: &Path) -> WorktreeState {
    let is_dirty = run_git_stdout(working_dir, &["status", "--porcelain"])
        .is_some_and(|output| !output.trim().is_empty());
    if is_dirty {
        WorktreeState::Dirty
    } else {
        WorktreeState::Clean
    }
}

/// Queries Git for the total commit count on `HEAD` in `working_dir`.
fn query_git_commit_count(working_dir: &Path) -> Option<String> {
    let output = run_git_stdout(working_dir, &["rev-list", "--count", "HEAD"])?;
    parse_git_commit_count(&output).map(str::to_owned)
}

/// Queries the existing Git metadata paths and short `HEAD` hash in a single `git rev-parse` call.
fn query_git_head_and_paths(working_dir: &Path) -> (Option<String>, Vec<String>) {
    let Some(output) = run_git_stdout(working_dir, &GIT_HEAD_AND_PATH_ARGS) else {
        return (None, collect_git_rerun_paths(working_dir));
    };
    let mut lines = output.lines();
    let paths =
        collect_existing_git_paths(working_dir, lines.by_ref().take(GIT_RERUN_TARGET_COUNT));
    let commit_hash = lines
        .next()
        .and_then(parse_git_commit_hash)
        .map(str::to_owned);
    (commit_hash, paths)
}

/// Executes `git` with `arguments` in `working_dir` and returns UTF-8 stdout on zero exit status.
fn run_git_stdout(working_dir: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(working_dir)
        .args(arguments)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}
