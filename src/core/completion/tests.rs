// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for offline shell completion in [`super`].

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;

use crate::core::cli::MAX_CLI_ARGS;
use crate::io::system::test_support::TestTempDir;
use super::sources::{complete_config_files_with_roots, unquote_shell_word};
use super::{CompletionOutput, filter_and_sort, run_complete};

fn complete(cword: usize, words: &[&str]) -> (String, Vec<String>) {
    let mut raw_args = Vec::with_capacity(words.len() + 2);
    raw_args.push(OsString::from(cword.to_string()));
    raw_args.push(OsString::from("--"));
    for word in words {
        raw_args.push(OsString::from(word));
    }
    let mut output = Vec::new();
    run_complete(&raw_args, &mut output);
    if output.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut parts = output.split(|&byte| byte == 0);
    let header = String::from_utf8(parts.next().unwrap_or_default().to_vec()).unwrap();
    let items: Vec<String> = parts
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8(part.to_vec()).unwrap())
        .collect();
    (header, items)
}

#[test]
fn complete_config_files_rejects_traversal_leading_dash_and_double_slash_tilde() {
    let temp_dir = TestTempDir::new("completion_config_files");
    let work_dir = temp_dir.join("work");
    let fake_home = temp_dir.join("home");
    fs::create_dir_all(fake_home.join("etc")).unwrap();
    fs::create_dir_all(&work_dir).unwrap();
    fs::write(fake_home.join("home.conf"), "recipes {}\n").unwrap();
    fs::write(fake_home.join("etc/real.conf"), "recipes {}\n").unwrap();
    fs::write(work_dir.join("local.conf"), "recipes {}\n").unwrap();

    for blocked in ["../", "~/../../etc/", "-bad", "+bad", "~//", "~//etc/"] {
        let result = complete_config_files_with_roots(blocked, "", &work_dir, Some(&fake_home));
        assert!(
            result.candidates.is_empty(),
            "expected blocked config path prefix {blocked:?} to produce no candidates, got {:?}",
            result.candidates
        );
    }

    let valid_home = complete_config_files_with_roots("~/", "", &work_dir, Some(&fake_home));
    assert!(valid_home.candidates.contains(&String::from("~/home.conf")));
    assert!(valid_home.candidates.contains(&String::from("~/etc")));
}

#[test]
fn filter_and_sort_ignores_empty_items_and_sorts_deduplicated() {
    let output: CompletionOutput = filter_and_sort(
        "",
        vec![
            String::new(),
            String::from("foo"),
            String::new(),
            String::from("bar"),
            String::from("foo"),
        ],
    );
    assert_eq!(output.candidates, vec!["bar", "foo"]);
    assert!(!output.filenames);
    assert!(!output.nospace);
}

#[test]
fn run_complete_enforces_cli_flag_arity_duplicate_and_mutual_exclusion_parity() {
    // Unknown flags, boolean=value flags, empty value flags, and flag-swallowing values abort completion.
    for aborted_case in [
        (2, &["pods", "--unknown", ""][..]),
        (3, &["pods", "--force=true", "up", ""][..]),
        (5, &["pods", "logs", "--tail", "--force", "show", ""][..]),
        (3, &["pods", "--config=", "up", ""][..]),
        (4, &["pods", "--config", "", "up", ""][..]),
        (4, &["pods", "--config", "''", "up", ""][..]),
        // Invalid value-flag arguments must abort completion just like CLI parsing
        (3, &["pods", "--config=../etc/passwd", "up", ""][..]),
        (3, &["pods", "--config=.conf", "up", ""][..]),
        (3, &["pods", "--config=+bad", "up", ""][..]),
        (3, &["pods", "--config=--force", "up", ""][..]),
        (5, &["pods", "--config", "=", "--force", "up", ""][..]),
        (3, &["pods", "--config=~//etc/passwd", "up", ""][..]),
        (4, &["pods", "logs", "--tail=abc", "show", ""][..]),
        (
            6,
            &["pods", "logs", "--tail", "=", "--force", "show", ""][..],
        ),
        (4, &["pods", "logs", "--since=-f", "show", ""][..]),
        (4, &["pods", "logs", "--until=-f", "show", ""][..]),
        // Invalid positional target syntax must abort completion
        (3, &["pods", "up", "@", ""][..]),
        (3, &["pods", "up", "@", "-"][..]),
        (3, &["pods", "up", "@all/db", ""][..]),
        (3, &["pods", "up", "..", "-"][..]),
        (3, &["pods", "connect", "@backend", "-"][..]),
        (3, &["pods", "logs", "@backend", "-"][..]),
        (4, &["pods", "recipe", "show", "app/db", "-"][..]),
        (3, &["pods", "command", "@all", "-"][..]),
        // Pre-mode cross-flag mutual exclusions
        (3, &["pods", "--full", "--tail=10", "-"][..]),
        (3, &["pods", "--full", "--force", "-"][..]),
        (3, &["pods", "--all", "--tail=10", "-"][..]),
        (4, &["pods", "--full", "--tail=10", "--config", ""][..]),
        // Excess arity and mixed targets
        (3, &["pods", "version", "extra", "-"][..]),
        (4, &["pods", "init", "create", "extra", "-"][..]),
        (4, &["pods", "image", "prune", "extra", "-"][..]),
        (5, &["pods", "recipe", "show", "recipe", "extra", "-"][..]),
        (4, &["pods", "up", "recipe", "recipe/db", "-"][..]),
    ] {
        let (_, items) = complete(aborted_case.0, aborted_case.1);
        assert!(
            items.is_empty(),
            "expected empty completion for invalid invocation {:?}, got {items:?}",
            aborted_case.1
        );
    }

    // Already-seen flags must not be suggested again.
    let (_, status_after_all_full) = complete(4, &["pods", "status", "--all", "--full", "-"]);
    assert_eq!(
        status_after_all_full,
        vec!["--config", "--debug", "--simulate"]
    );

    let (_, up_after_common) = complete(
        5,
        &[
            "pods",
            "up",
            "--debug",
            "--simulate",
            "--config=staging",
            "-",
        ],
    );
    assert!(up_after_common.is_empty());

    let (_, logs_after_some) = complete(
        6,
        &[
            "pods",
            "logs",
            "show",
            "recipe",
            "--timestamps",
            "--tail=10",
            "-",
        ],
    );
    assert_eq!(
        logs_after_some,
        vec!["--config", "--debug", "--simulate", "--since", "--until"]
    );
}

#[test]
fn run_complete_enforces_protocol_utf8_and_max_cli_args_bounds() {
    // Missing separator, cword=0, out-of-range cword, and invalid UTF-8 produce empty output silently.
    for invalid_args in [
        vec![],
        vec![OsString::from("1")],
        vec![
            OsString::from("1"),
            OsString::from("bad"),
            OsString::from("pods"),
            OsString::from(""),
        ],
        vec![
            OsString::from("0"),
            OsString::from("--"),
            OsString::from("pods"),
        ],
        vec![
            OsString::from("5"),
            OsString::from("--"),
            OsString::from("pods"),
            OsString::from(""),
        ],
        vec![
            OsString::from("1"),
            OsString::from("--"),
            OsString::from("pods"),
            OsString::from_vec(vec![0xFF, 0xFE]),
        ],
    ] {
        let mut output = Vec::new();
        run_complete(&invalid_args, &mut output);
        assert!(
            output.is_empty(),
            "expected silent empty output for invalid args {invalid_args:?}"
        );
    }

    let mut overflow = Vec::with_capacity(MAX_CLI_ARGS + 3);
    overflow.push(OsString::from("1"));
    overflow.push(OsString::from("--"));
    for _ in 0..=MAX_CLI_ARGS {
        overflow.push(OsString::from("x"));
    }
    let mut overflow_out = Vec::new();
    run_complete(&overflow, &mut overflow_out);
    assert!(overflow_out.is_empty());
}

#[test]
fn run_complete_suggests_sorted_modes_actions_and_scoped_flags() {
    let (header, top_level) = complete(1, &["pods", ""]);
    assert_eq!(header, "");
    assert!(top_level.contains(&String::from("command")));
    assert!(top_level.contains(&String::from("version")));
    let mut sorted = top_level.clone();
    sorted.sort();
    assert_eq!(top_level, sorted);

    let (_, init_flags) = complete(3, &["pods", "init", "create", "-"]);
    assert_eq!(init_flags, vec!["--debug", "--simulate"]);

    let (_, init_help_flags) = complete(3, &["pods", "init", "help", "-"]);
    assert_eq!(init_help_flags, vec!["--debug"]);

    let (_, status_with_target_flags) = complete(3, &["pods", "status", "recipe", "-"]);
    assert_eq!(
        status_with_target_flags,
        vec!["--config", "--debug", "--full", "--simulate"]
    );

    let (_, prune_after_preview) = complete(4, &["pods", "image", "prune", "--preview", "-"]);
    assert_eq!(
        prune_after_preview,
        vec!["--all", "--config", "--debug", "--simulate"]
    );

    let (_, rejected) = complete(3, &["pods", "typo", ""]);
    assert!(rejected.is_empty());
}

#[test]
fn unquote_shell_word_handles_single_double_and_backslash_escaping() {
    assert_eq!(unquote_shell_word("~/cfgs/home.conf"), "~/cfgs/home.conf");
    assert_eq!(unquote_shell_word("'~/cfgs/home.conf'"), "~/cfgs/home.conf");
    assert_eq!(
        unquote_shell_word("\"a\\\"b\\\\c\\$d\\`e\\x\""),
        "a\"b\\c$d`e\\x"
    );
    assert_eq!(unquote_shell_word("my\\ config.conf"), "my config.conf");
}
