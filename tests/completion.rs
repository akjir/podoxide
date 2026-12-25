// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Integration tests for `.pods-completion.bash` and offline `pods __complete` in isolated Bash subshells.

#![forbid(unsafe_code)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use self::common::TestWorkspace;

const CUSTOM_CONFIG: &str = "\
# Custom staging configuration
recipes {
    path ./stacks

    groups {
        # Commented line should be ignored
        backend db api
        all     @backend # trailing comment
    }
}
";

const CUSTOM_RECIPE: &str = "\
pod api-stack {
    name     \"API Stack\"
    registry docker.io

    # command fake_commented {
    command reload_cfg {
        container *web
        execute   \"reload\"
    }
    command status_check {
        container 3
        execute   \"check\"
    }
}

# container *ignored {
container *web {
    image example/web:latest
}
container custom-worker {
    image example/worker:latest
}
container {
    image example/sidecar:latest
}
";

const HOME_CONFIG: &str = "\
recipes {
    path .
    groups {
        homegrp homeapp
    }
}
";

const QUOTED_PSL_CONFIG: &str = "\
recipes {
    path ./stacks

    groups {
        all \"api\" 'db'
    }
}
";

const QUOTED_PSL_RECIPE: &str = "\
pod \"Example Stack\" {
    name     \"Example Stack\"
    registry docker.io

    command migrate {
        container 1
        execute   \"run-migrations\"
    }
}

container \"*my db\" {
    image example/db:latest
}

container {
    image example/sidecar:latest
}
";

const SPACED_NAME_CONFIG: &str = "\
recipes {
    path .
    groups {
        custom svc
    }
}
";

const STAGING_CONFIG: &str = "\
recipes {
    path .
    groups {
        backend api db
        all     @backend
    }
}
";

const UNSAFE_CONF: &str = "\
recipes {
    path .
    groups {
        all $(touch pwned_conf) recipe
    }
}
";

struct FlagCase<'a> {
    cword: usize,
    expected: &'a [&'a str],
    forbidden: &'a [&'a str],
    words: &'a [&'a str],
}

fn assert_flag_case(workspace: &TestWorkspace, case: &FlagCase<'_>) {
    let replies = run_completion(workspace, case.words, case.cword);
    for flag in case.expected {
        assert!(
            replies.iter().any(|item| item == flag),
            "expected flag {flag} for {:?}, got {replies:?}",
            case.words
        );
    }
    for flag in case.forbidden {
        assert!(
            !replies.iter().any(|item| item == flag),
            "forbidden flag {flag} leaked for {:?}, got {replies:?}",
            case.words
        );
    }
}

fn assert_logs_subactions(workspace: &TestWorkspace, words: &[&str], cword: usize) {
    let replies = run_completion(workspace, words, cword);
    for action in ["follow", "show"] {
        assert!(
            replies.iter().any(|item| item == action),
            "expected logs sub-action {action} for {words:?}, got {replies:?}"
        );
    }
    assert!(
        !replies.iter().any(|item| item == "help"),
        "logs with log options must omit help for {words:?}, got {replies:?}"
    );
}

fn completion_script_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".pods-completion.bash")
}

fn run_bash(
    workspace: &TestWorkspace,
    script: &str,
    environment: &[(&str, &str)],
) -> (String, String) {
    let script_path = completion_script_path();
    let script_path_text = script_path.to_str().expect("UTF-8 completion script path");
    let mut full_environment = Vec::with_capacity(environment.len() + 1);
    full_environment.push(("COMPLETION_SCRIPT", script_path_text));
    full_environment.extend_from_slice(environment);
    let output = workspace.run_binary_with_env(
        Path::new("bash"),
        &["--noprofile", "--norc", "-c", script],
        b"",
        &full_environment,
    );
    assert!(
        output.success,
        "bash failed: stdout={:?} stderr={:?}",
        output.stdout, output.stderr
    );
    (output.stdout, output.stderr)
}

fn run_completion(workspace: &TestWorkspace, words: &[&str], cword: usize) -> Vec<String> {
    let mut script = String::from("set -u\nsource \"$COMPLETION_SCRIPT\"\nCOMP_WORDS=(");
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            script.push(' ');
        }
        script.push_str(&shell_quote(word));
    }
    script.push_str(")\n");
    script.push_str(&format!("COMP_CWORD={cword}\n"));
    script.push_str("_pods_completions\n");
    script.push_str("for item in \"${COMPREPLY[@]}\"; do printf '%s\\n' \"$item\"; done\n");

    let (stdout, stderr) = run_bash(workspace, &script, &[]);
    assert!(
        stderr.is_empty(),
        "completion produced unexpected stderr for {words:?}: {stderr}"
    );
    stdout.lines().map(String::from).collect()
}

fn shell_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for character in value.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

#[test]
fn completion_appends_slash_for_glued_config_directory_and_handles_three_word_equals() {
    let workspace = TestWorkspace::new("comp_glued_and_three_word");
    fs::write(workspace.dir().join("pods.conf"), STAGING_CONFIG).unwrap();
    fs::write(workspace.dir().join("staging.conf"), STAGING_CONFIG).unwrap();
    fs::write(workspace.dir().join("notes.txt"), "ignored\n").unwrap();
    fs::create_dir_all(workspace.dir().join("sub")).unwrap();
    fs::write(workspace.dir().join("sub/prod.conf"), STAGING_CONFIG).unwrap();
    fs::write(workspace.dir().join("sub/readme.txt"), "ignored\n").unwrap();

    assert_eq!(
        run_completion(&workspace, &["pods", "--config=sub"], 1),
        vec![String::from("--config=sub/")],
        "glued --config=<dir> must append trailing slash"
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "--config=sub/"], 1),
        vec![String::from("--config=sub/prod.conf")],
        "glued --config=<dir>/ must complete .conf files inside directory"
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "--config", "="], 2),
        vec![
            String::from("pods.conf"),
            String::from("staging.conf"),
            String::from("sub"),
        ],
        "real Bash 3-word `pods --config=<Tab>` must complete .conf files and directories without duplicating '='"
    );
}

#[test]
fn completion_blocks_config_prefix_command_injection_and_handles_special_filenames() {
    let workspace = TestWorkspace::new("comp_sec_rce");
    fs::write(workspace.dir().join("normal.conf"), HOME_CONFIG).unwrap();
    fs::write(workspace.dir().join("line1\nline2.conf"), HOME_CONFIG).unwrap();
    fs::create_dir_all(workspace.dir().join("dir [1]")).unwrap();
    fs::write(workspace.dir().join("dir [1]/nested.conf"), HOME_CONFIG).unwrap();

    let marker_a = workspace.dir().join("rce_a");
    let marker_b = workspace.dir().join("rce_b");
    let marker_c = workspace.dir().join("rce_c");
    let marker_d = workspace.dir().join("rce_d");

    let payloads = [
        vec![
            String::from("pods"),
            String::from("--config"),
            format!("'${{HOME:+$(touch {})}}/'", marker_a.display()),
        ],
        vec![
            String::from("pods"),
            format!("--config=${{a[`touch {}`]}}/", marker_b.display()),
        ],
        vec![
            String::from("pods"),
            String::from("--config"),
            String::from("="),
            format!("$(touch {})/", marker_c.display()),
        ],
        vec![
            String::from("pods"),
            String::from("--config"),
            format!("`touch {}`/", marker_d.display()),
        ],
    ];

    for words in &payloads {
        let joined: Vec<String> = words.iter().map(|word| shell_quote(word)).collect();
        let cword = words.len() - 1;
        let script = format!(
            "set -eu\nsource \"$COMPLETION_SCRIPT\"\nCOMP_WORDS=({})\nCOMP_CWORD={cword}\n_pods_completions\nprintf '%s\\0' \"${{COMPREPLY[@]}}\"\n",
            joined.join(" ")
        );
        let (_, stderr) = run_bash(&workspace, &script, &[]);
        assert!(
            stderr.is_empty(),
            "unexpected stderr for {words:?}: {stderr}"
        );
    }

    for marker in [&marker_a, &marker_b, &marker_c, &marker_d] {
        assert!(
            !marker.exists(),
            "command injection payload executed and created {}",
            marker.display()
        );
    }

    let nul_script = r#"
set -eu
source "$COMPLETION_SCRIPT"
COMP_WORDS=(pods --config "")
COMP_CWORD=2
_pods_completions
for item in "${COMPREPLY[@]}"; do printf '%s\0' "$item"; done
"#;
    let (stdout, stderr) = run_bash(&workspace, nul_script, &[]);
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    let entries: Vec<&str> = stdout
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .collect();
    assert!(
        entries.contains(&"line1\nline2.conf"),
        "newline filename must remain a single COMPREPLY entry, got {entries:?}"
    );
    assert!(
        entries.contains(&"dir [1]"),
        "bracket directory must appear intact, got {entries:?}"
    );

    let nested_script = r#"
set -eu
source "$COMPLETION_SCRIPT"
COMP_WORDS=(pods --config "dir [1]/")
COMP_CWORD=2
_pods_completions
for item in "${COMPREPLY[@]}"; do printf '%s\n' "$item"; done
"#;
    let (nested_output, nested_stderr) = run_bash(&workspace, nested_script, &[]);
    assert!(
        nested_stderr.is_empty(),
        "unexpected stderr: {nested_stderr}"
    );
    assert_eq!(nested_output, "dir [1]/nested.conf\n");
}

#[test]
fn completion_does_not_leak_shell_variables_and_isolates_shell_options() {
    let workspace = TestWorkspace::new("completion_no_leak");
    let init = workspace.run_pods(&["init"], b"");
    assert!(init.success, "pods init failed: {}", init.stderr);

    let leak_script = r#"
set -euo pipefail
source "$COMPLETION_SCRIPT"
i=999; word=keep_word; mode=keep_mode; action=keep_action
opts=keep_opts; cur=keep_cur; prev=keep_prev; LC_ALL=POSIX
cword=keep_cword; words=(keep_words); index=keep_index; pods_bin=keep_bin
comp_opts=keep_comp_opts; item=keep_item; words_attributes=keep_words_attributes
[[ "keep_rematch" =~ ^(keep_rematch)$ ]]
COMP_WORDS=(pods up "")
COMP_CWORD=2
_pods_completions
printf 'i=%s word=%s mode=%s action=%s opts=%s cur=%s prev=%s lc=%s cword=%s words=%s index=%s bin=%s comp_opts=%s item=%s words_attributes=%s rematch=%s\n' \
    "$i" "$word" "$mode" "$action" "$opts" "$cur" "$prev" "$LC_ALL" \
    "$cword" "${words[0]}" "$index" "$pods_bin" "$comp_opts" "$item" "$words_attributes" "${BASH_REMATCH[1]}"
"#;
    let (stdout, stderr) = run_bash(&workspace, leak_script, &[]);
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    assert_eq!(
        stdout,
        "i=999 word=keep_word mode=keep_mode action=keep_action opts=keep_opts cur=keep_cur prev=keep_prev lc=POSIX cword=keep_cword words=keep_words index=keep_index bin=keep_bin comp_opts=keep_comp_opts item=keep_item words_attributes=keep_words_attributes rematch=keep_rematch\n",
        "completion helper leaked shell variables or mutated BASH_REMATCH"
    );

    let hijack_marker = workspace.dir().join("function_hijacked");
    let hijack_marker_text = hijack_marker.to_str().expect("UTF-8 marker path");
    let strict_guard_script = r#"
set -euo pipefail
source "$COMPLETION_SCRIPT"

unset COMP_WORDS COMP_CWORD
_pods_completions
printf 'UNSET=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=()
COMP_CWORD=0
_pods_completions
printf 'EMPTY=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=(pods up)
COMP_CWORD=99
_pods_completions
printf 'OOB=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=(pods up)
COMP_CWORD=0
_pods_completions
printf 'ZERO=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=(pods up)
COMP_CWORD=abc
_pods_completions
printf 'NONNUM=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=(pods up)
COMP_CWORD=9223372036854775808
_pods_completions
printf 'OVERFLOW=%d\n' "${#COMPREPLY[@]}"

for bad_cword in 00 08 09 010; do
    COMP_WORDS=(pods up "" "" "" "" "" "" "" "" "")
    COMP_CWORD="$bad_cword"
    _pods_completions
    printf 'LEADZERO_%s=%d\n' "$bad_cword" "${#COMPREPLY[@]}"
done

shopt -u globasciiranges
COMP_WORDS=(pods up)
COMP_CWORD='١'
_pods_completions
printf 'NONASCII=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
COMP_CWORD=1
_pods_completions
printf 'UNSET_WORDS=%d\n' "${#COMPREPLY[@]}"

declare -a COMP_WORDS
COMP_CWORD=1
_pods_completions
printf 'DECL_EMPTY_WORDS=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
COMP_WORDS=pods
COMP_CWORD=1
_pods_completions
printf 'SCALAR_WORDS=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
declare -A COMP_WORDS=([0]=pods [1]=up)
COMP_CWORD=1
_pods_completions
printf 'ASSOC_WORDS=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
declare -a COMP_WORDS
COMP_WORDS[0]=pods
COMP_WORDS[2]=up
COMP_CWORD=1
_pods_completions
printf 'SPARSE_GAP=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
declare -a COMP_WORDS
COMP_WORDS[1]=pods
COMP_WORDS[2]=up
COMP_CWORD=1
_pods_completions
printf 'SPARSE_NONZERO=%d\n' "${#COMPREPLY[@]}"

pods() { touch "$HIJACK_MARKER"; }
function ./pods { touch "$HIJACK_MARKER"; }

COMP_WORDS=(pods up "")
COMP_CWORD=2
_pods_completions
printf 'SHADOW_PODS=%d\n' "${#COMPREPLY[@]}"

COMP_WORDS=(./pods up "")
COMP_CWORD=2
_pods_completions
printf 'SHADOW_REL=%d\n' "${#COMPREPLY[@]}"

PATH="/nonexistent"
COMP_WORDS=(pods up "")
COMP_CWORD=2
_pods_completions
printf 'MISSING_BIN=%d\n' "${#COMPREPLY[@]}"
"#;
    let (guard_output, guard_stderr) = run_bash(
        &workspace,
        strict_guard_script,
        &[("HIJACK_MARKER", hijack_marker_text)],
    );
    assert!(guard_stderr.is_empty(), "unexpected stderr: {guard_stderr}");
    assert!(!hijack_marker.exists(), "shell function hijack executed");
    assert!(guard_output.contains("UNSET=0\n"), "got {guard_output:?}");
    assert!(guard_output.contains("EMPTY=0\n"), "got {guard_output:?}");
    assert!(guard_output.contains("OOB=0\n"), "got {guard_output:?}");
    assert!(guard_output.contains("ZERO=0\n"), "got {guard_output:?}");
    assert!(guard_output.contains("NONNUM=0\n"), "got {guard_output:?}");
    assert!(
        guard_output.contains("OVERFLOW=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("LEADZERO_00=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("LEADZERO_08=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("LEADZERO_09=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("LEADZERO_010=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("NONASCII=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("UNSET_WORDS=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("DECL_EMPTY_WORDS=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("SCALAR_WORDS=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("ASSOC_WORDS=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("SPARSE_GAP=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("SPARSE_NONZERO=0\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("SHADOW_PODS=2\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("SHADOW_REL=2\n"),
        "got {guard_output:?}"
    );
    assert!(
        guard_output.contains("MISSING_BIN=0\n"),
        "got {guard_output:?}"
    );

    let environment_script = r#"
set -eu
shopt -s nocasematch
source "$COMPLETION_SCRIPT"
COMP_WORDS=(pods UP "")
COMP_CWORD=2
_pods_completions
printf 'UP_COUNT=%d\n' "${#COMPREPLY[@]}"
shopt -q nocasematch && printf 'RESTORED=on\n' || printf 'RESTORED=off\n'
unset COMP_WORDS
declare -A COMP_WORDS=([0]=pods [1]=up)
COMP_CWORD=1
_pods_completions
printf 'NOCASE_ASSOC=%d\n' "${#COMPREPLY[@]}"
unset COMP_WORDS
COMP_WORDS=(pods --config nonexistent up "")
COMP_CWORD=4
_pods_completions
printf 'MISSING_CFG=%d\n' "${#COMPREPLY[@]}"
COMP_WORDS=(pods up recipe/)
COMP_CWORD=2
_pods_completions
for item in "${COMPREPLY[@]}"; do printf 'CNT:%s\n' "$item"; done
COMP_WORDS=(pods cmd exec missing_rec "")
COMP_CWORD=4
_pods_completions
printf 'MISSING_REC=%d\n' "${#COMPREPLY[@]}"
"#;
    let (environment_output, environment_stderr) = run_bash(&workspace, environment_script, &[]);
    assert!(
        environment_stderr.is_empty(),
        "unexpected stderr: {environment_stderr}"
    );
    assert!(
        environment_output.contains("UP_COUNT=0\n"),
        "uppercase UP must not match under nocasematch, got {environment_output:?}"
    );
    assert!(
        environment_output.contains("RESTORED=on\n"),
        "nocasematch must remain intact, got {environment_output:?}"
    );
    assert!(
        environment_output.contains("NOCASE_ASSOC=0\n"),
        "associative COMP_WORDS must be rejected even under nocasematch, got {environment_output:?}"
    );
    assert!(environment_output.contains("MISSING_CFG=0\n"));
    assert!(
        environment_output.contains("CNT:recipe/app\n")
            && environment_output.contains("CNT:recipe/db\n")
    );
    assert!(environment_output.contains("MISSING_REC=0\n"));

    let inherit_marker = workspace.dir().join("localvar_inherit_rce");
    let inherit_marker_text = inherit_marker.to_str().expect("UTF-8 marker path");
    let item_marker = workspace.dir().join("localvar_inherit_item_rce");
    let hostile_directory_name = "a[$(touch localvar_inherit_item_rce)]";
    fs::create_dir(workspace.dir().join(hostile_directory_name)).unwrap();
    let inherit_script = r#"
set -euo pipefail
shopt -s localvar_inherit
source "$COMPLETION_SCRIPT"

declare -a a=(0)
declare -i cword=0 item=0
declare -A words=([k]=v)
declare -l words_attributes=x

COMP_WORDS=(pods --config a)
COMP_CWORD=2
_pods_completions
printf 'HOSTILE_DIR_COUNT=%d\n' "${#COMPREPLY[@]}"
printf 'HOSTILE_DIR_ENTRY=%s\n' "${COMPREPLY[0]}"

COMP_WORDS=(pods up)
COMP_CWORD='a[$(touch "$INHERIT_MARKER")]'
_pods_completions
printf 'HOSTILE_CWORD=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
declare -A COMP_WORDS=([0]=pods [1]=up)
COMP_CWORD=1
_pods_completions
printf 'LOWER_ASSOC=%d\n' "${#COMPREPLY[@]}"

unset COMP_WORDS
unset -v words_attributes
declare -u words_attributes=x
COMP_WORDS=(pods up)
COMP_CWORD=1
_pods_completions
printf 'UPPER_VALID=%s\n' "${COMPREPLY[*]}"

unset COMP_WORDS
[() { return 0; }
declare -A COMP_WORDS=([0]=pods [1]=up)
COMP_CWORD=1
_pods_completions
printf 'BRACKET_SHADOW_ASSOC=%d\n' "${#COMPREPLY[@]}"
"#;
    let (inherit_output, inherit_stderr) = run_bash(
        &workspace,
        inherit_script,
        &[("INHERIT_MARKER", inherit_marker_text)],
    );
    assert!(
        inherit_stderr.is_empty(),
        "unexpected stderr under localvar_inherit: {inherit_stderr}"
    );
    assert!(
        !inherit_marker.exists(),
        "localvar_inherit allowed COMP_CWORD arithmetic RCE during completion"
    );
    assert!(
        !item_marker.exists(),
        "localvar_inherit allowed item arithmetic RCE during completion"
    );
    assert!(
        inherit_output.contains("HOSTILE_DIR_COUNT=1\n"),
        "expected hostile dir completion without RCE, got {inherit_output:?}"
    );
    assert!(
        inherit_output.contains(&format!("HOSTILE_DIR_ENTRY={hostile_directory_name}\n")),
        "expected intact hostile directory reply, got {inherit_output:?}"
    );
    assert!(
        inherit_output.contains("HOSTILE_CWORD=0\n"),
        "expected hostile COMP_CWORD rejection, got {inherit_output:?}"
    );
    assert!(
        inherit_output.contains("LOWER_ASSOC=0\n"),
        "declare -l words_attributes must not bypass associative guard, got {inherit_output:?}"
    );
    assert!(
        inherit_output.contains("UPPER_VALID=up update\n"),
        "declare -u words_attributes must not break valid completion, got {inherit_output:?}"
    );
    assert!(
        inherit_output.contains("BRACKET_SHADOW_ASSOC=0\n"),
        "shadowing '[' builtin must not bypass associative guard, got {inherit_output:?}"
    );
}

#[test]
fn completion_expands_tilde_and_loads_quoted_or_escaped_config_paths() {
    let workspace = TestWorkspace::new("comp_tilde_quoted_cfg");
    assert!(workspace.run_pods(&["init"], b"").success);
    fs::write(workspace.dir().join("staging.conf"), STAGING_CONFIG).unwrap();
    fs::write(workspace.dir().join("my config.conf"), SPACED_NAME_CONFIG).unwrap();

    let fake_home = workspace.dir().join("fake_home");
    let home_subdirectory = fake_home.join("cfgs");
    fs::create_dir_all(&home_subdirectory).unwrap();
    fs::write(home_subdirectory.join("home.conf"), HOME_CONFIG).unwrap();
    fs::write(home_subdirectory.join("ignored.txt"), "ignore\n").unwrap();
    let home_path_text = fake_home.to_str().expect("UTF-8 fake home");

    let tilde_script = r#"
set -eu
source "$COMPLETION_SCRIPT"
COMP_WORDS=(pods --config "~/cfgs/")
COMP_CWORD=2
_pods_completions
for item in "${COMPREPLY[@]}"; do printf 'A:%s\n' "$item"; done
COMP_WORDS=(pods --config "~/cfgs/home.conf" up "")
COMP_CWORD=4
_pods_completions
for item in "${COMPREPLY[@]}"; do printf 'B:%s\n' "$item"; done
COMP_WORDS=(pods --config "'~/cfgs/home.conf'" up "")
COMP_CWORD=4
_pods_completions
for item in "${COMPREPLY[@]}"; do printf 'C:%s\n' "$item"; done
"#;
    let (tilde_output, tilde_stderr) =
        run_bash(&workspace, tilde_script, &[("HOME", home_path_text)]);
    assert!(tilde_stderr.is_empty(), "unexpected stderr: {tilde_stderr}");
    assert!(
        tilde_output.contains("A:~/cfgs/home.conf\n"),
        "expected ~/ completion preserving tilde prefix, got {tilde_output:?}"
    );
    assert!(
        !tilde_output.contains("ignored.txt"),
        "non-.conf file must be excluded under ~/: {tilde_output:?}"
    );
    assert!(
        tilde_output.contains("B:@homegrp\n") && tilde_output.contains("B:homeapp\n"),
        "expected dynamic targets loaded from ~/cfgs/home.conf, got {tilde_output:?}"
    );
    assert!(
        !tilde_output.contains("C:"),
        "quoted '~/cfgs/home.conf' must not tilde-expand, got {tilde_output:?}"
    );

    let default_targets = vec![String::from("@all"), String::from("recipe")];
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "\"pods.conf\"", "up", ""],
            5,
        ),
        default_targets
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "--config=\"pods.conf\"", "up", ""], 3),
        default_targets
    );

    let staging_targets = vec![
        String::from("@all"),
        String::from("@backend"),
        String::from("api"),
        String::from("db"),
    ];
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "'staging.conf'", "up", ""],
            5,
        ),
        staging_targets
    );
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config='staging.conf'", "up", ""],
            3,
        ),
        staging_targets
    );

    let spaced_targets = vec![String::from("@custom"), String::from("svc")];
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "my\\ config.conf", "up", ""],
            4,
        ),
        spaced_targets
    );
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "my\\ config.conf", "up", ""],
            5,
        ),
        spaced_targets
    );
    assert!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "\"../etc/passwd\"", "up", ""],
            5,
        )
        .is_empty(),
        "quoted path traversal must still be rejected"
    );
}

#[test]
fn completion_handles_bash_wordbreaks_config_filters_and_quoted_psl() {
    let workspace = TestWorkspace::new("completion_wordbreaks");
    assert!(workspace.run_pods(&["init"], b"").success);
    fs::write(workspace.dir().join("staging.conf"), STAGING_CONFIG).unwrap();
    fs::write(workspace.dir().join("notes.txt"), "ignored\n").unwrap();
    fs::create_dir_all(workspace.dir().join("configs")).unwrap();
    fs::write(workspace.dir().join("configs/prod.conf"), CUSTOM_CONFIG).unwrap();
    fs::write(workspace.dir().join("configs/readme.md"), "ignored\n").unwrap();

    let split_all = run_completion(&workspace, &["pods", "--config", "=", ""], 3);
    assert!(split_all.contains(&String::from("pods.conf")));
    assert!(split_all.contains(&String::from("staging.conf")));
    assert!(
        split_all
            .iter()
            .any(|item| item == "configs" || item == "configs/")
    );
    assert!(!split_all.contains(&String::from("notes.txt")));
    assert!(!split_all.contains(&String::from("logs")));

    assert_eq!(
        run_completion(&workspace, &["pods", "--config", "=", "st"], 3),
        vec![String::from("staging.conf")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "--config", "=", "configs/"], 3),
        vec![String::from("configs/prod.conf")]
    );
    let spaced = run_completion(&workspace, &["pods", "--config", ""], 2);
    assert!(spaced.contains(&String::from("pods.conf")));
    assert!(!spaced.contains(&String::from("notes.txt")));
    assert_eq!(
        run_completion(&workspace, &["pods", "--config=st"], 1),
        vec![String::from("--config=staging.conf")]
    );

    // Real Bash @-split group targets
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "@", "a"], 3),
        vec![String::from("@all")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "@"], 2),
        vec![String::from("@all")]
    );
    assert!(run_completion(&workspace, &["pods", "up", "@", "r"], 3).is_empty());
    assert_eq!(
        run_completion(
            &workspace,
            &[
                "pods", "--config", "=", "staging", "up", "@", "all", "@", "b"
            ],
            8,
        ),
        vec![String::from("@backend")]
    );
    assert!(
        run_completion(
            &workspace,
            &[
                "pods", "--config", "=", "staging", "up", "@", "all", "@", "a"
            ],
            8,
        )
        .is_empty()
    );
    assert!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "staging", "logs", "@", "a"],
            6,
        )
        .is_empty()
    );

    // Real Bash colon-split timestamps and --tail= scanning
    let logs_cases: &[(&[&str], usize)] = &[
        (&["pods", "logs", "--tail", "=", "50", ""], 5),
        (&["pods", "logs", "--tail=50", ""], 3),
        (
            &[
                "pods",
                "logs",
                "--since",
                "=",
                "2026-01-01T12",
                ":",
                "00",
                ":",
                "00",
                "",
            ],
            9,
        ),
        (
            &[
                "pods",
                "logs",
                "--since",
                "2026-01-01T12",
                ":",
                "00",
                ":",
                "00",
                "",
            ],
            8,
        ),
        (&["pods", "logs", "--until", "=", "12", ":", "30", ""], 7),
    ];
    for &(words, cword) in logs_cases {
        assert_logs_subactions(&workspace, words, cword);
    }
    assert!(run_completion(&workspace, &["pods", "logs", ""], 2).contains(&String::from("help")));
    assert!(
        run_completion(&workspace, &["pods", "--config", "=", "pods.conf", ""], 4)
            .contains(&String::from("up"))
    );
    assert!(
        run_completion(
            &workspace,
            &["pods", "logs", "--since", "=", "2026-01-01T12", ":"],
            5,
        )
        .is_empty()
    );
    assert!(
        run_completion(
            &workspace,
            &["pods", "logs", "--since", "=", "2026-01-01T12", ":", "00"],
            6,
        )
        .is_empty()
    );

    // Quoted PSL tokens and headers
    let quoted_workspace = TestWorkspace::new("comp_quoted_psl");
    fs::write(quoted_workspace.dir().join("pods.conf"), QUOTED_PSL_CONFIG).unwrap();
    fs::create_dir_all(quoted_workspace.dir().join("stacks")).unwrap();
    fs::write(
        quoted_workspace.dir().join("stacks/api.pod"),
        QUOTED_PSL_RECIPE,
    )
    .unwrap();
    assert_eq!(
        run_completion(&quoted_workspace, &["pods", "up", ""], 2),
        vec![
            String::from("@all"),
            String::from("api"),
            String::from("db"),
        ]
    );
    assert_eq!(
        run_completion(&quoted_workspace, &["pods", "up", "api/"], 2),
        vec![String::from("api/2"), String::from("api/my_db")]
    );
    assert_eq!(
        run_completion(&quoted_workspace, &["pods", "up", "api/*"], 2),
        vec![String::from("api/*my_db")]
    );
    assert_eq!(
        run_completion(
            &quoted_workspace,
            &["pods", "command", "exec", "api", ""],
            4
        ),
        vec![String::from("migrate")]
    );
}

#[test]
fn completion_scopes_flags_suppresses_invalid_combos_and_suggests_dynamic_targets() {
    let workspace = TestWorkspace::new("completion_flags_targets");
    let init = workspace.run_pods(&["init"], b"");
    assert!(init.success, "pods init failed: {}", init.stderr);

    // Unknown words and sorted top-level list
    for (words, cword) in [
        (&["pods", "typo", ""][..], 2),
        (&["pods", "typo", "-"][..], 2),
        (&["pods", "--debug", "typo", ""][..], 3),
        (&["pods", "config", "typo", ""][..], 3),
        (&["pods", "init", "typo", ""][..], 3),
        (&["pods", "image", "typo", ""][..], 3),
    ] {
        assert!(
            run_completion(&workspace, words, cword).is_empty(),
            "expected empty completion for {words:?}"
        );
    }
    let top_level = run_completion(&workspace, &["pods", ""], 1);
    let mut sorted_top = top_level.clone();
    sorted_top.sort();
    assert_eq!(top_level, sorted_top);
    assert!(top_level.contains(&String::from("command")));
    assert!(top_level.contains(&String::from("version")));

    // Scoped flags across modes/actions
    let cases = [
        FlagCase {
            words: &["pods", "up", "-"],
            cword: 2,
            expected: &["--config", "--debug", "--simulate"],
            forbidden: &["--all", "--full", "--force", "--preview", "--tail"],
        },
        FlagCase {
            words: &["pods", "status", "-"],
            cword: 2,
            expected: &["--all", "--config", "--debug", "--full", "--simulate"],
            forbidden: &["--force", "--preview", "--tail"],
        },
        FlagCase {
            words: &["pods", "status", "recipe", "-"],
            cword: 3,
            expected: &["--config", "--debug", "--full", "--simulate"],
            forbidden: &["--all"],
        },
        FlagCase {
            words: &["pods", "image", "update", "-"],
            cword: 3,
            expected: &["--config", "--debug", "--simulate"],
            forbidden: &["--all", "--force", "--preview"],
        },
        FlagCase {
            words: &["pods", "image", "prune", "-"],
            cword: 3,
            expected: &[
                "--all",
                "--config",
                "--debug",
                "--force",
                "--preview",
                "--simulate",
            ],
            forbidden: &["--full", "--tail"],
        },
        FlagCase {
            words: &["pods", "image", "prune", "--preview", "-"],
            cword: 4,
            expected: &["--all", "--config", "--debug", "--simulate"],
            forbidden: &["--force"],
        },
        FlagCase {
            words: &["pods", "image", "prune", "--force", "-"],
            cword: 4,
            expected: &["--all", "--config", "--debug", "--simulate"],
            forbidden: &["--preview"],
        },
        FlagCase {
            words: &["pods", "recipe", "list", "-"],
            cword: 3,
            expected: &["--all", "--config", "--debug", "--simulate"],
            forbidden: &["--full", "--force"],
        },
        FlagCase {
            words: &["pods", "recipe", "show", "-"],
            cword: 3,
            expected: &["--config", "--debug", "--simulate"],
            forbidden: &["--all"],
        },
        FlagCase {
            words: &["pods", "logs", "show", "-"],
            cword: 3,
            expected: &[
                "--config",
                "--debug",
                "--simulate",
                "--since",
                "--tail",
                "--timestamps",
                "--until",
            ],
            forbidden: &["--all", "--full"],
        },
        FlagCase {
            words: &["pods", "logs", "help", "-"],
            cword: 3,
            expected: &["--config", "--debug"],
            forbidden: &["--simulate", "--since", "--tail", "--timestamps", "--until"],
        },
        FlagCase {
            words: &["pods", "init", "create", "-"],
            cword: 3,
            expected: &["--debug", "--simulate"],
            forbidden: &["--config", "--all"],
        },
        FlagCase {
            words: &["pods", "init", "help", "-"],
            cword: 3,
            expected: &["--debug"],
            forbidden: &["--config", "--simulate"],
        },
        FlagCase {
            words: &["pods", "version", "-"],
            cword: 2,
            expected: &["--config", "--debug"],
            forbidden: &["--simulate", "--all", "--full"],
        },
        FlagCase {
            words: &["pods", "help", "-"],
            cword: 2,
            expected: &["--config", "--debug"],
            forbidden: &["--simulate", "--all", "--full"],
        },
    ];
    for case in &cases {
        assert_flag_case(&workspace, case);
    }

    // Suppression of rejected combinations and duplicates
    assert!(run_completion(&workspace, &["pods", "status", "--all", ""], 3).is_empty());
    assert!(run_completion(&workspace, &["pods", "up", "@all", "recipe/"], 3).is_empty());
    assert!(run_completion(&workspace, &["pods", "up", "@", "all", "recipe/"], 4).is_empty());
    let after_container = run_completion(&workspace, &["pods", "up", "recipe/db", ""], 3);
    assert!(
        !after_container.contains(&String::from("@all"))
            && !after_container.contains(&String::from("recipe"))
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "recipe/db", "recipe/"], 3),
        vec![String::from("recipe/app")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "recipe", ""], 3),
        vec![String::from("@all")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "recipe", "--all", ""], 3),
        vec![String::from("list")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "image", "--preview", ""], 3),
        vec![String::from("prune")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "image", "--force", ""], 3),
        vec![String::from("prune")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "image", "--all", ""], 3),
        vec![String::from("prune")]
    );
    for (words, cword) in [
        (&["pods", "--force", "--preview", ""][..], 3),
        (&["pods", "image", "--force", "--preview", ""][..], 4),
        (&["pods", "image", "--force", "--preview", "-"][..], 4),
        (&["pods", "init", "--config", ""][..], 3),
        (&["pods", "init", "--config", "=", ""][..], 4),
        (&["pods", "init", "--config", "="][..], 3),
        (&["pods", "init", "--config="][..], 2),
        (&["pods", "--full", "recipe", ""][..], 3),
        (&["pods", "--since=1h", "up", ""][..], 3),
        (&["pods", "--all", "config", ""][..], 3),
        (&["pods", "--preview", "logs", ""][..], 3),
    ] {
        assert!(
            run_completion(&workspace, words, cword).is_empty(),
            "CLI-rejected combination must produce no completions for {words:?}"
        );
    }

    // Dynamic targets, containers, commands, and custom config isolation
    assert_eq!(
        run_completion(&workspace, &["pods", "up", ""], 2),
        vec![String::from("@all"), String::from("recipe")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "recipe/"], 2),
        vec![String::from("recipe/app"), String::from("recipe/db")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "up", "recipe/*"], 2),
        vec![String::from("recipe/*app"), String::from("recipe/*db")]
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "connect", "recipe/"], 2),
        vec![String::from("recipe/app"), String::from("recipe/db")]
    );
    let expected_commands = vec![
        String::from("backup"),
        String::from("clear_cache"),
        String::from("migrate"),
    ];
    assert_eq!(
        run_completion(&workspace, &["pods", "cmd", "exec", "recipe", ""], 4),
        expected_commands
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "command", "recipe", ""], 3),
        expected_commands
    );
    assert_eq!(
        run_completion(&workspace, &["pods", "recipe", "show", ""], 3),
        vec![String::from("recipe")]
    );

    fs::write(workspace.dir().join("staging.conf"), CUSTOM_CONFIG).unwrap();
    fs::create_dir_all(workspace.dir().join("stacks")).unwrap();
    fs::write(workspace.dir().join("stacks/api.pod"), CUSTOM_RECIPE).unwrap();
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "=", "staging", "image", "update", ""],
            6,
        ),
        vec![
            String::from("@all"),
            String::from("@backend"),
            String::from("api"),
            String::from("db"),
        ]
    );
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config=staging.conf", "logs", "show", "api/"],
            4,
        ),
        vec![
            String::from("api/3"),
            String::from("api/custom-worker"),
            String::from("api/web"),
        ]
    );
    assert_eq!(
        run_completion(
            &workspace,
            &["pods", "--config", "staging", "cmd", "exec", "api", ""],
            6,
        ),
        vec![String::from("reload_cfg"), String::from("status_check")]
    );
    assert!(
        run_completion(&workspace, &["pods", "--config=../etc/passwd", "up", ""], 3).is_empty()
    );
    fs::write(workspace.dir().join("unsafe.conf"), UNSAFE_CONF).unwrap();
    let _ = run_completion(&workspace, &["pods", "--config=unsafe", "up", ""], 3);
    assert!(!workspace.dir().join("pwned_conf").exists());
}
