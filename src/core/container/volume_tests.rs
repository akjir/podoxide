// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for container volume formatting, host path resolution, and option token splitting in [`super`].

use std::path::Path;

use crate::error::RecipeErrorKind;
use crate::utilities::option;
use super::VolumeMount;
use super::volume::{HostVolumeParts, format_volume_mount, resolve_host_volume_parts};

#[test]
fn container_volume_formatting_and_options() {
    let pod_path = Path::new("/my_pod_path");
    assert!(matches!(
        resolve_host_volume_parts("/absolute/path", pod_path, 1, "app").unwrap(),
        HostVolumeParts::Absolute("/absolute/path")
    ));
    for (raw_host, base, expected) in [
        ("data", "pods", "./pods/data"),
        (".", ".", "."),
        ("data", "/my_pod_path/", "/my_pod_path/data"),
        (".", "/my_pod_path/", "/my_pod_path"),
        (".//data/", "/my_pod_path", "/my_pod_path/data"),
        (".//./data", "/my_pod_path", "/my_pod_path/data"),
        (".//.", "/my_pod_path", "/my_pod_path"),
        (".//", "/my_pod_path", "/my_pod_path"),
    ] {
        let parts = resolve_host_volume_parts(raw_host, Path::new(base), 1, "app").unwrap();
        let mut rendered = String::new();
        assert!(parts.append_to(&mut rendered));
        assert_eq!(rendered, expected, "host={raw_host}, base={base}");
    }

    let cases = [
        (
            "",
            "/container/dir/anonymous",
            "",
            "/container/dir/anonymous",
        ),
        (
            "named_volume",
            "/container/dir/named",
            "ro",
            "/my_pod_path/named_volume:/container/dir/named:ro",
        ),
        (
            "/absolute/path",
            "/container/dir/absolute",
            "",
            "/absolute/path:/container/dir/absolute",
        ),
        (
            "./relative/path",
            "/container/dir/relative",
            "z",
            "/my_pod_path/relative/path:/container/dir/relative:z",
        ),
        (
            "././relative/path",
            "/container/dir/repeated_dot",
            "ro",
            "/my_pod_path/relative/path:/container/dir/repeated_dot:ro",
        ),
        (
            ".relative/path2",
            "/container/dir/relative2",
            "",
            "/my_pod_path/.relative/path2:/container/dir/relative2",
        ),
        (
            "relative/path3",
            "/container/dir/relative3",
            "",
            "/my_pod_path/relative/path3:/container/dir/relative3",
        ),
        (
            ".config",
            "/container/dir/hidden1",
            "",
            "/my_pod_path/.config:/container/dir/hidden1",
        ),
        (
            "./.config2",
            "/container/dir/hidden2",
            "",
            "/my_pod_path/.config2:/container/dir/hidden2",
        ),
        (
            ".",
            "/container/dir/root",
            "ro",
            "/my_pod_path:/container/dir/root:ro",
        ),
        (
            "./.",
            "/container/dir/dot_root",
            "",
            "/my_pod_path:/container/dir/dot_root",
        ),
        (
            "./my dir",
            "/container/my dir",
            "ro,Z",
            "/my_pod_path/my dir:/container/my dir:ro,Z",
        ),
    ];

    for (host_dir, container_dir, options, expected) in cases {
        let volume = VolumeMount {
            container_dir: String::from(container_dir),
            host_dir: String::from(host_dir),
            options: String::from(options),
        };
        let formatted = format_volume_mount(&volume, pod_path, 1, "volumes-1").unwrap();
        assert_eq!(formatted, expected);
    }

    let relative_volume = VolumeMount {
        container_dir: String::from("/container/dir/data"),
        host_dir: String::from("./data"),
        options: String::from("ro"),
    };
    for invalid_pod_path in [Path::new(""), Path::new("/pods:ro"), Path::new("../escape")] {
        let error = format_volume_mount(&relative_volume, invalid_pod_path, 9, "app").unwrap_err();
        assert_eq!(error.kind, RecipeErrorKind::InvalidVolume);
        assert_eq!(error.line, Some(9));
    }

    let raw_options = [
        String::from("--unknown thing"),
        String::from("  --trimmed flag  "),
        String::from("--another"),
        String::from("unknown value"),
    ];
    let mut options = Vec::new();
    option::append_option_tokens(&mut options, &raw_options);
    assert_eq!(
        options,
        vec![
            "--unknown",
            "thing",
            "--trimmed",
            "flag",
            "--another",
            "unknown value",
        ]
    );
}
