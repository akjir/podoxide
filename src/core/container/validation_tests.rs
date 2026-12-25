// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for container validation and container name resolution in [`super`].

use std::path::{Path, PathBuf};

use crate::core::pod::Pod;
use crate::core::update::{
    ContainerPullRecord, ContainerUpdateResult, PullCache, PullRunner, UpdateRunners,
};
use crate::error::{PodError, RecipeError, RecipeErrorKind};
use crate::io::exec::podman;
use super::lifecycle::{create, reload, remove, start, stop};
use super::validation::{
    container_label, is_valid_image_value, resolve_image_reference, validate_resolved_image,
};
use super::volume::format_volume_mount;
use super::{
    Container, VolumeMount, is_valid_volume_mount, pull_with_cache, resolve_container_name_value,
    update_with_cache,
};

fn assert_invalid_container_name_rejected(base: &Container, pod: &Pod, invalid_name: &str) {
    let mut target = base.clone();
    target.name = String::from(invalid_name);
    assert_eq!(
        target.validate_create(pod).unwrap_err().kind,
        RecipeErrorKind::InvalidContainerName
    );
    assert!(matches!(
        create(&target, pod, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidContainerName
    ));
    assert!(matches!(
        pull_simulated(&target, pod),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidContainerName
    ));
    assert!(matches!(
        start(&target, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidContainerName
    ));
    assert!(matches!(
        stop(&target, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidContainerName
    ));
    assert!(matches!(
        remove(&target, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidContainerName
    ));
}

fn assert_resolved_image_parity(pod_registry: &str, container_registry: &str, images: &[&str]) {
    for image in images {
        let mut pod = Pod::default();
        pod.registry = String::from(pod_registry);
        let mut container = Container::new();
        container.image = String::from(*image);
        container.image_line = 7;
        container.registry = String::from(container_registry);

        let resolved = resolve_image_reference(&container, &pod);
        let expected_ok = is_valid_image_value(&resolved);
        let actual = validate_resolved_image(&container, &pod);
        assert_eq!(
            actual.is_ok(),
            expected_ok,
            "mismatch for pod_registry={pod_registry:?}, container_registry={container_registry:?}, image={image:?}, resolved={resolved:?}"
        );
        if let Err(error) = actual {
            let expected =
                RecipeError::with_token(RecipeErrorKind::InvalidImage, 7, resolved.as_ref())
                    .with_arg_index(1);
            assert_eq!(error, expected);
        }
    }
}

fn assert_resolved_image_parity_for_pod(pod_registry: &str, images: &[&str]) {
    for container_registry in ["", "override.io"] {
        assert_resolved_image_parity(pod_registry, container_registry, images);
    }
}

fn pull_simulated(container: &Container, pod: &Pod) -> Result<ContainerPullRecord, PodError> {
    let mut cache = PullCache::new();
    let mut pull_image = podman::pull_image_with_id;
    let mut runner = PullRunner {
        cache: &mut cache,
        pull_image: &mut pull_image,
    };
    pull_with_cache(
        container,
        pod,
        "",
        true,
        &mut runner,
        &mut Vec::new(),
        &mut Vec::new(),
    )
}

fn update_simulated(container: &Container, pod: &Pod) -> Result<ContainerUpdateResult, PodError> {
    let mut cache = PullCache::new();
    let mut pull_image = podman::pull_image_with_id;
    let mut no_container = |_: &str| None;
    let mut no_image = |_: &str| None;
    let mut runners = UpdateRunners {
        cache: &mut cache,
        pull_image: &mut pull_image,
        query_container_image: &mut no_container,
        query_image: &mut no_image,
    };
    update_with_cache(
        container,
        pod,
        true,
        &mut runners,
        &mut Vec::new(),
        &mut Vec::new(),
    )
}

#[test]
fn container_and_volume_validation() {
    let mut container = Container::new();
    container.name = String::from("app");
    container.line = 12;

    let missing_image_error = container.validate().unwrap_err();
    assert_eq!(
        missing_image_error.kind,
        RecipeErrorKind::MissingContainerImage
    );

    for bad_image in [
        "-invalid:latest",
        "/alpine:latest",
        "alpine:latest/",
        ":latest",
        "alpine:",
        "alpine@",
        "@sha256:abc",
        "repo/../app:1",
    ] {
        container.image = String::from(bad_image);
        assert_eq!(
            container.validate().unwrap_err().kind,
            RecipeErrorKind::InvalidImage,
            "expected InvalidImage for {bad_image:?}"
        );
    }

    for valid_image in [
        "alpine:latest",
        "myorg/app:1.0@sha256:deadbeef",
        "localhost:5000/ns/app:v2",
    ] {
        container.image = String::from(valid_image);
        assert!(
            container.validate().is_ok(),
            "expected valid image {valid_image:?}"
        );
    }
    container.image = String::from("alpine:latest");

    for bad_registry in [":5000", "docker.io:", "localhost:notaport"] {
        container.registry = String::from(bad_registry);
        assert_eq!(
            container.validate().unwrap_err().kind,
            RecipeErrorKind::InvalidRegistry,
            "expected InvalidRegistry for {bad_registry:?}"
        );
    }
    for valid_registry in [
        "docker.io",
        "localhost:5000",
        "registry.example.com:5000/ns",
        "[::1]:5000",
    ] {
        container.registry = String::from(valid_registry);
        assert!(
            container.validate().is_ok(),
            "expected valid registry {valid_registry:?}"
        );
    }
    container.registry.clear();

    let valid_anonymous = VolumeMount {
        container_dir: String::from("/container/dir/anonymous"),
        host_dir: String::new(),
        options: String::new(),
    };
    assert!(is_valid_volume_mount(&valid_anonymous));

    let valid_named = VolumeMount {
        container_dir: String::from("/container/dir/named"),
        host_dir: String::from("named_volume"),
        options: String::from("ro,Z"),
    };
    assert!(is_valid_volume_mount(&valid_named));

    let empty_target = VolumeMount::default();
    assert!(!is_valid_volume_mount(&empty_target));
    container.volumes.push(empty_target);
    assert_eq!(
        container.validate().unwrap_err().kind,
        RecipeErrorKind::InvalidVolume
    );

    let invalid_volumes = [
        VolumeMount {
            container_dir: String::from("my_vol"),
            host_dir: String::new(),
            options: String::new(),
        },
        VolumeMount {
            container_dir: String::from("/etc"),
            host_dir: String::new(),
            options: String::from("/mnt"),
        },
        VolumeMount {
            container_dir: String::from("/data"),
            host_dir: String::new(),
            options: String::from("../../etc/shadow"),
        },
        VolumeMount {
            container_dir: String::from("/data"),
            host_dir: String::from("../secret"),
            options: String::new(),
        },
        VolumeMount {
            container_dir: String::from("/data"),
            host_dir: String::from("./data"),
            options: String::from("ro:rw"),
        },
        VolumeMount {
            container_dir: String::from("/data"),
            host_dir: String::from("./data"),
            options: String::from("-ro"),
        },
        VolumeMount {
            container_dir: String::from("/data"),
            host_dir: String::new(),
            options: String::from("ro"),
        },
    ];
    for invalid_volume in invalid_volumes {
        assert!(!is_valid_volume_mount(&invalid_volume));
        assert_eq!(
            format_volume_mount(&invalid_volume, Path::new("/pods"), 4, "app")
                .unwrap_err()
                .kind,
            RecipeErrorKind::InvalidVolume
        );
    }
}

#[test]
fn container_defaults_and_name_resolution() {
    let mut container = Container::new();
    assert!(container.name.is_empty());
    assert_eq!(container_label(&container.name), "container");

    let unnamed_missing_image = container.validate().unwrap_err();
    assert_eq!(
        unnamed_missing_image.kind,
        RecipeErrorKind::MissingContainerImage
    );
    assert_eq!(unnamed_missing_image.line, None);
    assert!(!unnamed_missing_image.to_string().contains("line 0:"));
    assert_eq!(unnamed_missing_image.token.as_deref(), Some("container"));

    assert_eq!(
        container.ensure_name("", 1).unwrap_err().kind,
        RecipeErrorKind::InvalidContainerName
    );
    assert_eq!(
        container.ensure_name("--bad", 1).unwrap_err().kind,
        RecipeErrorKind::InvalidContainerName
    );
    assert_eq!(
        container.ensure_name("my_pod", 0).unwrap_err().kind,
        RecipeErrorKind::InvalidContainerName
    );

    container.ensure_name("my_pod", 1).unwrap();
    assert_eq!(container.name, "my_pod-1");
    assert_eq!(container_label(&container.name), "my_pod-1");

    assert_eq!(
        resolve_container_name_value("  supR App ", "si_po", 1, 5).unwrap(),
        "supr_app"
    );
    assert_eq!(
        resolve_container_name_value(" *Relative ", "con_name", 2, 8).unwrap(),
        "con_name-relative"
    );
    assert_eq!(
        resolve_container_name_value("*_db", "con_name", 2, 8).unwrap(),
        "con_name-_db"
    );

    for invalid_pod_id in ["", "--bad", "-p", "_internal", "bad\npod"] {
        assert_eq!(
            resolve_container_name_value("", invalid_pod_id, 1, 6)
                .unwrap_err()
                .kind,
            RecipeErrorKind::InvalidContainerName
        );
        assert_eq!(
            resolve_container_name_value("*web", invalid_pod_id, 1, 6)
                .unwrap_err()
                .kind,
            RecipeErrorKind::InvalidContainerName
        );
    }

    for invalid in [
        "*",
        "*-bad",
        "*.bad",
        "-bad",
        "bad/name",
        "bad\nname",
        "bad\u{202E}name",
    ] {
        let error = resolve_container_name_value(invalid, "pod", 1, 10).unwrap_err();
        assert_eq!(error.kind, RecipeErrorKind::InvalidContainerName);
        assert_eq!(error.line, Some(10));
    }
}

#[test]
fn container_validate_and_lifecycle_reject_malformed_fields() {
    let mut pod = Pod::default();
    pod.id = String::from("app_pod");
    pod.path = PathBuf::from("/pods/app_pod");

    let mut base = Container::new();
    base.name = String::from("app_1");
    base.image = String::from("alpine:latest");
    base.line = 15;

    assert!(base.validate_create(&pod).is_ok());
    let mut no_restart_output = Vec::new();
    create(&base, &pod, true, &mut no_restart_output, &mut Vec::new()).unwrap();
    assert!(
        !String::from_utf8(no_restart_output)
            .unwrap()
            .contains("--restart")
    );

    let mut bad_name = base.clone();
    bad_name.name = String::from("--all");
    assert_eq!(
        bad_name.validate().unwrap_err().kind,
        RecipeErrorKind::InvalidContainerName
    );

    for invalid_registry in ["--privileged", "docker.io/", "https://docker.io"] {
        let mut bad_registry = base.clone();
        bad_registry.registry = String::from(invalid_registry);
        assert_eq!(
            bad_registry.validate().unwrap_err().kind,
            RecipeErrorKind::InvalidRegistry
        );
    }

    let mut bad_restart = base.clone();
    bad_restart.restart = String::from("--privileged");
    assert_eq!(
        bad_restart.validate().unwrap_err().kind,
        RecipeErrorKind::InvalidRestartPolicy
    );

    for invalid_option in ["", "   ", "--env\nBAD=1", "--env\u{202E}BAD=1"] {
        let mut bad_option = base.clone();
        bad_option.options = vec![String::from(invalid_option)];
        assert_eq!(
            bad_option.validate().unwrap_err().kind,
            RecipeErrorKind::InvalidOption
        );
    }

    for invalid_command in ["", "   ", "sh\0-c", "sh\u{202E}-c"] {
        let mut bad_command = base.clone();
        bad_command.commands = vec![String::from(invalid_command)];
        assert_eq!(
            bad_command.validate().unwrap_err().kind,
            RecipeErrorKind::InvalidCommand
        );
    }

    for invalid_name in ["", "--all", "-f", "bad\nname"] {
        assert_invalid_container_name_rejected(&base, &pod, invalid_name);
    }

    let mut bad_pod_id = pod.clone();
    bad_pod_id.id = String::from("--all");
    assert_eq!(
        base.validate_create(&bad_pod_id).unwrap_err().kind,
        RecipeErrorKind::InvalidPodId
    );
    assert!(matches!(
        create(&base, &bad_pod_id, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidPodId
    ));

    let mut bad_pod_publish = pod.clone();
    bad_pod_publish.publish = vec![String::from("--privileged")];
    assert_eq!(
        base.validate_create(&bad_pod_publish).unwrap_err().kind,
        RecipeErrorKind::InvalidPublish
    );

    let mut bad_pod_option = pod.clone();
    bad_pod_option.options = vec![String::from("--flag\nspoof")];
    assert_eq!(
        base.validate_create(&bad_pod_option).unwrap_err().kind,
        RecipeErrorKind::InvalidOption
    );

    let mut bad_pod_registry = pod.clone();
    bad_pod_registry.registry = String::from("--privileged");
    assert_eq!(
        base.validate_create(&bad_pod_registry).unwrap_err().kind,
        RecipeErrorKind::InvalidRegistry
    );
    assert!(matches!(
        create(&base, &bad_pod_registry, true, &mut Vec::new(), &mut Vec::new()),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidRegistry
    ));
    assert!(matches!(
        pull_simulated(&base, &bad_pod_registry),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidRegistry
    ));
    assert!(matches!(
        update_simulated(&base, &bad_pod_registry),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidRegistry
    ));

    let mut with_relative_volume = base;
    with_relative_volume.volumes.push(VolumeMount {
        container_dir: String::from("/data"),
        host_dir: String::from("./data"),
        options: String::new(),
    });
    let mut bad_pod_path = pod;
    bad_pod_path.path = PathBuf::from("../escape");
    assert_eq!(
        with_relative_volume
            .validate_create(&bad_pod_path)
            .unwrap_err()
            .kind,
        RecipeErrorKind::InvalidVolume
    );
    assert!(matches!(
        reload(
            &with_relative_volume,
            &bad_pod_path,
            true,
            &mut Vec::new(),
            &mut Vec::new(),
        ),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidVolume
    ));
    assert!(matches!(
        update_simulated(&with_relative_volume, &bad_pod_path),
        Err(PodError::Recipe(error)) if error.kind == RecipeErrorKind::InvalidVolume
    ));
}

#[test]
fn resolved_image_validation_matches_combined_image_validator() {
    let registries = [
        "",
        "docker.io",
        "registry.example.com:5000/ns",
        "[::1]:5000",
    ];
    let images = [
        "alpine:latest",
        "localhost:5000",
        "org/app:1.0",
        "org/app:1.0@sha256:deadbeef",
        "localhost:5000/ns/app:v2",
        "localhost:5000/ns/app:v2@sha256:deadbeef",
        "[::1]/app:1",
        "[::1]:5000/app:1",
        "[::1]:5000/app@sha256:deadbeef",
    ];
    for pod_registry in registries {
        assert_resolved_image_parity_for_pod(pod_registry, &images);
    }
}
