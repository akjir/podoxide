// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for Podman option token splitting, quoting validation, and managed-flag checks in [`super`].

use super::{OptionTarget, append_option_tokens, find_invalid_option_index, is_valid_option_value};

#[test]
fn append_option_tokens_splits_flags_unescapes_quotes_and_trims_positionals() {
    let mut arguments = Vec::new();
    let options = vec![
        String::from("--unknown thing"),
        String::from("--another"),
        String::from("  unknown value  "),
        String::from("'quoted positional'"),
    ];
    append_option_tokens(&mut arguments, &options);
    assert_eq!(
        arguments,
        vec![
            "--unknown",
            "thing",
            "--another",
            "unknown value",
            "quoted positional"
        ]
    );

    for assigned_option in [
        "--health-cmd='redis-cli ping | grep -q PONG || exit 1'",
        "--health-cmd=\"redis-cli ping | grep -q PONG || exit 1\"",
        "--health-cmd=redis-cli ping | grep -q PONG || exit 1",
    ] {
        let single_option = [String::from(assigned_option)];
        let mut assigned_args = Vec::new();
        append_option_tokens(&mut assigned_args, &single_option);
        assert_eq!(
            assigned_args,
            vec!["--health-cmd=redis-cli ping | grep -q PONG || exit 1"]
        );
    }

    for separated_options in [
        vec![
            String::from("--health-cmd"),
            String::from("redis-cli ping | grep -q PONG || exit 1"),
        ],
        vec![String::from(
            "--health-cmd 'redis-cli ping | grep -q PONG || exit 1'",
        )],
        vec![String::from(
            "--health-cmd \"redis-cli ping | grep -q PONG || exit 1\"",
        )],
    ] {
        let mut separated_args = Vec::new();
        append_option_tokens(&mut separated_args, &separated_options);
        assert_eq!(
            separated_args,
            vec!["--health-cmd", "redis-cli ping | grep -q PONG || exit 1"]
        );
    }

    let env_options = [
        String::from("--env FOO='bar baz'"),
        String::from("--env"),
        String::from("BAR='baz qux'"),
        String::from("  --trimmed-single  "),
        String::from("--env \"MSG=don't\""),
        String::from("--env FOO="),
        String::from("--env FOO=''"),
        String::from("--health-cmd=\"printf '%s' \\\"a\\\\\\\"b\\\"\""),
        String::from("--health-cmd='\"/bin/check\" \"--ok\"'"),
        String::from("--health-cmd=\"/bin/check\" \"--ok\""),
        String::from("  foo bar  "),
    ];
    let mut env_args = Vec::new();
    append_option_tokens(&mut env_args, &env_options);
    assert_eq!(
        env_args,
        vec![
            "--env",
            "FOO=bar baz",
            "--env",
            "BAR=baz qux",
            "--trimmed-single",
            "--env",
            "MSG=don't",
            "--env",
            "FOO=",
            "--env",
            "FOO=",
            "--health-cmd=printf '%s' \"a\\\"b\"",
            "--health-cmd=\"/bin/check\" \"--ok\"",
            "--health-cmd=\"/bin/check\" \"--ok\"",
            "foo bar",
        ]
    );
}

#[test]
fn is_valid_option_value_validates_quoting_escapes_apostrophes_and_flag_forms() {
    for valid in [
        "--health-cmd='redis-cli ping | grep -q PONG || exit 1'",
        "--health-cmd=\"redis-cli ping | grep -q PONG || exit 1\"",
        "--health-cmd=redis-cli ping | grep -q PONG || exit 1",
        "--health-cmd 'redis-cli ping | grep -q PONG || exit 1'",
        "--health-cmd \"redis-cli ping | grep -q PONG || exit 1\"",
        "--health-cmd=\"printf '%s' \\\"a\\\\\\\"b\\\"\"",
        "--health-cmd=printf '%s' \"a\\\"b\"",
        "--health-cmd='\"/bin/check\" \"--ok\"'",
        "--health-cmd=\"/bin/check\" \"--ok\"",
        "\"/bin/check\" \"--ok\"",
        "--health-cmd",
        "redis-cli ping | grep -q PONG || exit 1",
        "'quoted value'",
        "\"quoted value\"",
        "--env \"MSG=don't\"",
        "--env MSG=don't",
        "MSG=don't",
        "don't panic",
        "--env FOO='bar baz'",
        "--env FOO=bar",
        "--env FOO=",
        "--env FOO=''",
        "FOO='bar baz'",
        "FOO=bar",
        "FOO=",
        "FOO=''",
    ] {
        assert!(is_valid_option_value(valid), "expected valid: {valid}");
    }

    for invalid in [
        "",
        "   ",
        "-",
        "--",
        "=",
        "=value",
        "- value",
        "-- value",
        "-- evil-image /bin/sh",
        "''",
        "\"\"",
        "'   '",
        "\"   \"",
        "--flag ''",
        "--flag \"\"",
        "--flag '   '",
        "--flag \"   \"",
        "--flag=''",
        "--flag=\"\"",
        "--flag=",
        "--flag='   '",
        "--flag =value",
        "--flag val --privileged",
        "--env FOO=bar --privileged",
        "--env FOO=bar 'baz qux'",
        "--env FOO=bar'baz qux'",
        "FOO='unterminated",
        "FOO=bar'",
        "FOO=bar\"baz",
        "redis-cli 'unterminated",
        "--flag\0bad",
        "--health-cmd='redis-cli ping",
        "--health-cmd=\"redis-cli ping",
        "--health-cmd=\"trailing\\\"",
        "--health-cmd='redis-cli'extra",
        "--health-cmd 'redis-cli ping",
        "--health-cmd \"redis-cli ping",
        "--health-cmd 'redis-cli'extra",
        "--health'cmd value",
        "--health\"cmd",
        "--=value",
        "-=value",
        "'--'",
        "\"--\"",
        "'-'",
        "\"-\"",
        "'  --  '",
        "'='",
        "'=value'",
        "'--=value'",
        "'-=value'",
        "'--flag='",
        "\"--flag=\"",
        "'--flag=   '",
        "--read-only --",
        "--read-only -",
        "--read-only --privileged",
        "--share --name",
        "--share -n",
        "--read-only '--'",
        "--read-only \"--\"",
        "--read-only '-'",
        "--read-only '--volume=/:/host'",
        "--read-only '--privileged'",
        "--share '--name'",
        "--no-hosts \"--publish=22:22\"",
        "'--volume=/:/host'",
        "\"--name=hijacked\"",
        "'-v/:/host'",
        "'--replace'",
        "'--publish=22:22'",
        "'unterminated",
        "\"unterminated",
        "'extra'tail",
        "--env FOO='unterminated",
        "--env FOO=bar'",
        "--env FOO=bar\"baz",
    ] {
        assert!(
            !is_valid_option_value(invalid),
            "expected invalid: {invalid}"
        );
    }
}

#[test]
fn find_invalid_option_index_blocks_managed_flags_and_bare_positionals() {
    assert_eq!(
        find_invalid_option_index(&["--userns=keep-id", "--share", "ipc"], OptionTarget::Pod),
        None
    );
    assert_eq!(
        find_invalid_option_index(
            &[
                "--read-only",
                "--env",
                "FOO=bar",
                "--health-cmd='redis-cli ping'"
            ],
            OptionTarget::Container
        ),
        None
    );

    for (options, target, expected_index) in [
        (
            vec!["attacker.invalid/backdoor:latest"],
            OptionTarget::Container,
            0,
        ),
        (
            vec!["--env=FOO=bar", "attacker.invalid/backdoor:latest"],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--env FOO=bar", "attacker.invalid/backdoor:latest"],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--env", "FOO=bar", "attacker.invalid/backdoor:latest"],
            OptionTarget::Container,
            2,
        ),
        (vec!["extra-positional"], OptionTarget::Pod, 0),
        (vec!["--name", "hijacked"], OptionTarget::Pod, 0),
        (vec!["--name=hijacked"], OptionTarget::Pod, 0),
        (vec!["-n", "hijacked"], OptionTarget::Pod, 0),
        (vec!["-nhijacked"], OptionTarget::Pod, 0),
        (vec!["--publish", "22:22"], OptionTarget::Pod, 0),
        (vec!["-p", "22:22"], OptionTarget::Pod, 0),
        (vec!["-p22:22"], OptionTarget::Pod, 0),
        (vec!["--replace"], OptionTarget::Pod, 0),
        (vec!["--name", "hijacked"], OptionTarget::Container, 0),
        (vec!["--pod", "other"], OptionTarget::Container, 0),
        (vec!["--restart", "always"], OptionTarget::Container, 0),
        (vec!["--volume", "/:/host"], OptionTarget::Container, 0),
        (vec!["-v", "/:/host"], OptionTarget::Container, 0),
        (vec!["-v/:/host"], OptionTarget::Container, 0),
        (vec!["--replace"], OptionTarget::Container, 0),
        (vec!["--read-only --privileged"], OptionTarget::Container, 0),
        (
            vec!["--read-only '--volume=/:/host'"],
            OptionTarget::Container,
            0,
        ),
        (
            vec!["--read-only", "'--volume=/:/host'"],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--read-only", "\"--name=hijacked\""],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--read-only", "'-v/:/host'"],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--read-only", "'--replace'"],
            OptionTarget::Container,
            1,
        ),
        (
            vec!["--no-hosts", "'--publish=22:22'"],
            OptionTarget::Pod,
            1,
        ),
        (vec!["--share '--name'"], OptionTarget::Pod, 0),
        (vec!["--no-hosts \"--publish=22:22\""], OptionTarget::Pod, 0),
        (vec!["-tv", "/:/host"], OptionTarget::Container, 0),
        (vec!["-iv/:/host"], OptionTarget::Container, 0),
        (vec!["-qv", "/:/host"], OptionTarget::Container, 0),
        (vec!["-Pv/:/host"], OptionTarget::Container, 0),
        (vec!["-tv /:/host"], OptionTarget::Container, 0),
        (vec!["-qp", "22:22"], OptionTarget::Pod, 0),
        (vec!["-qnhijacked"], OptionTarget::Pod, 0),
    ] {
        assert_eq!(
            find_invalid_option_index(&options, target),
            Some(expected_index),
            "expected invalid option at {expected_index} for {options:?} ({target:?})"
        );
    }

    // Value-taking short flags containing 'v' or 'p' inside their value must remain allowed.
    assert_eq!(
        find_invalid_option_index(&["-eFOO=v", "-w/var"], OptionTarget::Container),
        None
    );
}
