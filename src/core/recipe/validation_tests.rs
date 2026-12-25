// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for `.pod` recipe semantic validation, command completeness, and zero-line errors in [`super`].

use std::path::PathBuf;
use std::str::FromStr;

use crate::core::config::Config;
use crate::core::container::Container;
use crate::core::pod::{Pod, PodCommand};
use crate::error::{PodError, RecipeErrorKind};
use crate::io::log::DebugGuard;
use crate::io::system::fs as system_fs;
use crate::io::system::test_support::TestTempDir;
use super::{Recipe, validation};

fn assert_validate_error(
    recipe: &mut Recipe,
    config: &Config,
    file_name: &str,
    expected_kind: RecipeErrorKind,
) {
    let error = validation::validate_recipe_inner(recipe, config, file_name).unwrap_err();
    assert_eq!(error.kind, expected_kind, "case: {file_name}");
}

#[test]
fn recipe_options_reject_managed_flag_overrides_and_positional_hijacks() {
    let pod_attacks = [
        "option extra-arg",
        "option --name hijacked",
        "option --name=hijacked",
        "option -n hijacked",
        "option --publish 0.0.0.0:22:22",
        "option -p 22:22",
        "option -qp 22:22",
        "option -qn hijacked",
        "option --replace",
        "option \"--infra '--publish=0.0.0.0:22:22'\"",
        "option --infra \"'--publish=0.0.0.0:22:22'\"",
    ];
    for attack in pod_attacks {
        let psl = format!(
            "pod demo {{\n    name \"Demo\"\n    registry docker.io\n    {attack}\n}}\ncontainer *app {{\n    image alpine:latest\n}}\n"
        );
        let error = psl.parse::<Recipe>().unwrap_err();
        assert!(
            matches!(
                error,
                PodError::Recipe(ref recipe_error)
                    if recipe_error.kind == RecipeErrorKind::InvalidOption
            ),
            "expected InvalidOption for pod {attack:?}, got {error:?}"
        );
    }

    let container_attacks = [
        "option attacker.invalid/backdoor:latest",
        "option --name hijacked",
        "option --pod other",
        "option --restart always",
        "option --volume /:/host",
        "option -v /etc:/etc:rw",
        "option -tv /:/host",
        "option -iv /:/host",
        "option --replace",
        "option \"--read-only --privileged\"",
        "option \"--read-only '--volume=/:/host'\"",
        "option --read-only \"'--volume=/:/host'\"",
    ];
    for attack in container_attacks {
        let psl = format!(
            "pod demo {{\n    name \"Demo\"\n    registry docker.io\n}}\ncontainer *app {{\n    image alpine:latest\n    {attack}\n}}\n"
        );
        let error = psl.parse::<Recipe>().unwrap_err();
        assert!(
            matches!(
                error,
                PodError::Recipe(ref recipe_error)
                    if recipe_error.kind == RecipeErrorKind::InvalidOption
            ),
            "expected InvalidOption for container {attack:?}, got {error:?}"
        );
    }
}

#[test]
fn recipe_validation_rejects_incomplete_commands_at_command_line_and_zero_line_omits_line_zero() {
    let temp_dir = TestTempDir::new("cmd_line_test");

    let missing_container_path = temp_dir.join("missing_container.pod");
    system_fs::write_file(
        &missing_container_path,
        "\
pod app {
    name App
    path /pods/app
    registry docker.io
    command migrate {
        execute \"sh migrate.sh\"
    }
}
container *db {
    image postgres:16
}
",
    )
    .unwrap();

    let missing_execute_path = temp_dir.join("missing_execute.pod");
    system_fs::write_file(
        &missing_execute_path,
        "\
pod app {
    name App
    path /pods/app
    registry docker.io
    command migrate {
        container *db
    }
}
container *db {
    image postgres:16
}
",
    )
    .unwrap();

    let mut temp_config = Config::new();
    temp_config.recipes.path = temp_dir.to_path_buf();

    for target in ["missing_container", "missing_execute"] {
        let error = Recipe::inspect(&temp_config, target).unwrap_err();
        match error {
            PodError::Recipe(recipe_error) => {
                assert_eq!(recipe_error.kind, RecipeErrorKind::InvalidCommand);
                assert_eq!(
                    recipe_error.line,
                    Some(5),
                    "expected command block line 5 for {target}, got {:?}",
                    recipe_error.line
                );
            }
            other => panic!("expected InvalidCommand at line 5 for {target}, got {other:?}"),
        }
    }

    let mut zero_pod = Pod::default();
    zero_pod.id = String::from("-bad");
    zero_pod.line = 0;
    let zero_pod_error = zero_pod.validate_create().unwrap_err();
    assert_eq!(zero_pod_error.line, None);
    assert!(!zero_pod_error.to_string().contains("line 0:"));
    assert!(!zero_pod_error.to_string().contains("line 1:"));

    let mut zero_container = Container::new();
    zero_container.name = String::from("app");
    zero_container.line = 0;
    let zero_container_error = zero_container.validate().unwrap_err();
    assert_eq!(zero_container_error.line, None);
    assert!(!zero_container_error.to_string().contains("line 0:"));
    assert!(!zero_container_error.to_string().contains("line 1:"));
}

#[test]
fn recipe_validation_rejects_missing_and_invalid_fields() {
    let mut config_no_pod_path = Config::new();
    config_no_pod_path.pods.path = PathBuf::new();

    let mut config_with_pod_path = Config::new();
    config_with_pod_path.pods.path = PathBuf::from("/pods");

    let mut no_pod = Recipe::from_str("container {\n    image alpine:latest\n}\n").unwrap();
    assert_validate_error(
        &mut no_pod,
        &config_with_pod_path,
        "recipe_002_no_pod",
        RecipeErrorKind::MissingPodBlock,
    );
    assert_validate_error(
        &mut no_pod,
        &config_with_pod_path,
        "../unsafe_name",
        RecipeErrorKind::MissingPodBlock,
    );
    let missing_pod_error =
        validation::validate_recipe_inner(&mut no_pod, &config_with_pod_path, "missing_pod")
            .unwrap_err();
    assert_eq!(missing_pod_error.kind, RecipeErrorKind::MissingPodBlock);
    assert_eq!(missing_pod_error.line, None);
    assert!(!missing_pod_error.to_string().contains("line 0:"));

    let mut no_name = Recipe::from_str(
        "pod test {\n    registry docker.io\n}\ncontainer {\n    image alpine:latest\n}\n",
    )
    .unwrap();
    assert_validate_error(
        &mut no_name,
        &config_with_pod_path,
        "recipe_001_empty",
        RecipeErrorKind::MissingPodName,
    );
    for control_name in ["   ", "\nApp\n", "\tApp\t", "\u{0085}App\u{0085}"] {
        no_name.pod.name = String::from(control_name);
        assert_validate_error(
            &mut no_name,
            &config_with_pod_path,
            "control_pod_name",
            RecipeErrorKind::InvalidPodName,
        );
    }
    no_name.pod.name = String::from("  Trimmed Name  ");
    validation::validate_recipe_inner(&mut no_name, &config_with_pod_path, "trimmed_pod_name")
        .unwrap();
    assert_eq!(no_name.pod.name, "Trimmed Name");

    let mut no_registry =
        Recipe::from_str("pod test {\n    name Test\n}\ncontainer {\n    image alpine:latest\n}\n")
            .unwrap();
    assert_validate_error(
        &mut no_registry,
        &config_with_pod_path,
        "recipe_004_no_registry",
        RecipeErrorKind::MissingPodRegistry,
    );

    let mut no_path = Recipe::from_str(
        "pod nopathpod {\n    name Test\n    registry docker.io\n}\ncontainer {\n    image alpine:latest\n}\n",
    )
    .unwrap();
    assert_validate_error(
        &mut no_path,
        &config_no_pod_path,
        "recipe_005_no_path",
        RecipeErrorKind::MissingPodPath,
    );
    for invalid_fallback in ["/", "-flag", "   ", "../escape"] {
        let mut config_invalid_fallback = Config::new();
        config_invalid_fallback.pods.path = PathBuf::from(invalid_fallback);
        let mut fallback_recipe = no_path.clone();
        assert_validate_error(
            &mut fallback_recipe,
            &config_invalid_fallback,
            "invalid_fallback_pods_path",
            RecipeErrorKind::InvalidPath,
        );
    }

    let base_valid = Recipe::from_str(
        "pod test {\n    name Test\n    registry docker.io\n}\ncontainer {\n    image alpine:latest\n}\n",
    )
    .unwrap();

    let mut invalid_description = base_valid.clone();
    invalid_description.pod.description = String::from("   ");
    assert_validate_error(
        &mut invalid_description,
        &config_with_pod_path,
        "invalid_description",
        RecipeErrorKind::InvalidDescription,
    );

    let mut invalid_publish = base_valid.clone();
    invalid_publish.pod.publish.push(String::from("-8080:80"));
    assert_validate_error(
        &mut invalid_publish,
        &config_with_pod_path,
        "invalid_publish",
        RecipeErrorKind::InvalidPublish,
    );

    let mut invalid_option = base_valid.clone();
    invalid_option.pod.options.push(String::from("   "));
    assert_validate_error(
        &mut invalid_option,
        &config_with_pod_path,
        "invalid_option",
        RecipeErrorKind::InvalidOption,
    );

    let mut no_containers =
        Recipe::from_str("pod nocontainers {\n    name Test\n    registry docker.io\n}\n").unwrap();
    assert_validate_error(
        &mut no_containers,
        &config_with_pod_path,
        "recipe_006_no_containers",
        RecipeErrorKind::MissingContainersBlock,
    );

    let mut missing_image = Recipe::from_str(
        "pod test {\n    name Test\n    registry docker.io\n}\ncontainer app {\n    restart never\n}\n",
    )
    .unwrap();
    assert_validate_error(
        &mut missing_image,
        &config_with_pod_path,
        "missing_image",
        RecipeErrorKind::MissingContainerImage,
    );

    let mut duplicate_containers = Recipe::from_str(
        "\
pod my_pod {
    name Test
    registry docker.io
}
container my_pod-2 {
    image alpine:1
}
container *2 {
    image alpine:2
}
",
    )
    .unwrap();
    assert_validate_error(
        &mut duplicate_containers,
        &config_with_pod_path,
        "dup_containers",
        RecipeErrorKind::InvalidContainerName,
    );

    let mut control_pod_id = base_valid.clone();
    control_pod_id.pod.id = String::from("bad\x07id");
    assert_validate_error(
        &mut control_pod_id,
        &config_with_pod_path,
        "control_pod_id",
        RecipeErrorKind::InvalidPodId,
    );

    let mut invalid_pod_id = base_valid.clone();
    invalid_pod_id.pod.id = String::from("-invalid");
    assert_validate_error(
        &mut invalid_pod_id,
        &config_with_pod_path,
        "invalid_pod_id",
        RecipeErrorKind::InvalidPodId,
    );

    for bad_registry in ["-bad-registry", "docker.io/", "https://docker.io"] {
        let mut invalid_registry = base_valid.clone();
        invalid_registry.pod.registry = String::from(bad_registry);
        assert_validate_error(
            &mut invalid_registry,
            &config_with_pod_path,
            "invalid_registry",
            RecipeErrorKind::InvalidRegistry,
        );
    }

    let mut invalid_pod_path = base_valid.clone();
    invalid_pod_path.pod.path = PathBuf::from("../escape");
    assert_validate_error(
        &mut invalid_pod_path,
        &config_with_pod_path,
        "invalid_pod_path",
        RecipeErrorKind::InvalidPath,
    );

    let mut valid_command = PodCommand::new();
    valid_command.name = String::from("migrate");
    valid_command.container = String::from("*db");
    valid_command.execute = String::from("sh migrate.sh");

    let mut mismatched_command_key = base_valid.clone();
    mismatched_command_key
        .pod
        .commands
        .insert(String::from("other"), valid_command.clone());
    assert_validate_error(
        &mut mismatched_command_key,
        &config_with_pod_path,
        "mismatched_command_key",
        RecipeErrorKind::InvalidCommand,
    );

    let mut empty_command = base_valid.clone();
    let mut blank_command = PodCommand::new();
    blank_command.name = String::from("migrate");
    empty_command
        .pod
        .commands
        .insert(String::from("migrate"), blank_command);
    assert_validate_error(
        &mut empty_command,
        &config_with_pod_path,
        "empty_command",
        RecipeErrorKind::InvalidCommand,
    );

    let mut invalid_command_container = base_valid.clone();
    let mut bad_container_command = valid_command.clone();
    bad_container_command.container = String::from("   ");
    invalid_command_container
        .pod
        .commands
        .insert(String::from("migrate"), bad_container_command);
    assert_validate_error(
        &mut invalid_command_container,
        &config_with_pod_path,
        "invalid_command_container",
        RecipeErrorKind::InvalidCommand,
    );

    let mut invalid_command_description = base_valid.clone();
    let mut bad_description_command = valid_command.clone();
    bad_description_command.description = String::from("bad\x07desc");
    invalid_command_description
        .pod
        .commands
        .insert(String::from("migrate"), bad_description_command);
    assert_validate_error(
        &mut invalid_command_description,
        &config_with_pod_path,
        "invalid_command_description",
        RecipeErrorKind::InvalidCommand,
    );

    let mut invalid_command_execute = base_valid.clone();
    let mut bad_execute_command = valid_command.clone();
    bad_execute_command.execute = String::from("   ");
    invalid_command_execute
        .pod
        .commands
        .insert(String::from("migrate"), bad_execute_command);
    assert_validate_error(
        &mut invalid_command_execute,
        &config_with_pod_path,
        "invalid_command_execute",
        RecipeErrorKind::InvalidCommand,
    );

    for bad_execute in [
        "--privileged sh",
        "'--privileged' sh",
        "sh -c 'unclosed",
        "'' arg",
        "'my script.sh' arg",
    ] {
        let mut recipe_case = base_valid.clone();
        let mut command_case = valid_command.clone();
        command_case.execute = String::from(bad_execute);
        recipe_case
            .pod
            .commands
            .insert(String::from("migrate"), command_case);
        assert_validate_error(
            &mut recipe_case,
            &config_with_pod_path,
            "bad_command_execute",
            RecipeErrorKind::InvalidCommand,
        );
    }

    let mut dangling_command_target = base_valid.clone();
    let mut dangling_command = valid_command.clone();
    dangling_command.container = String::from("*nonexistent");
    dangling_command_target
        .pod
        .commands
        .insert(String::from("migrate"), dangling_command);
    assert_validate_error(
        &mut dangling_command_target,
        &config_with_pod_path,
        "dangling_command_target",
        RecipeErrorKind::ContainerNotFound,
    );

    let mut host_port_with_registry = base_valid.clone();
    host_port_with_registry.containers[0].image = String::from("localhost:5000/ns/app:v2");
    assert_validate_error(
        &mut host_port_with_registry,
        &config_with_pod_path,
        "host_port_with_registry",
        RecipeErrorKind::InvalidImage,
    );

    let mut invalid_command_user = base_valid.clone();
    let mut bad_user_command = valid_command;
    bad_user_command.user = Some(String::from("-root"));
    invalid_command_user
        .pod
        .commands
        .insert(String::from("migrate"), bad_user_command);
    assert_validate_error(
        &mut invalid_command_user,
        &config_with_pod_path,
        "invalid_command_user",
        RecipeErrorKind::InvalidCommand,
    );

    let mut debug_fallback_recipe = base_valid;
    let debug_result = {
        let _debug_guard = DebugGuard::new(true);
        validation::validate_recipe_inner(
            &mut debug_fallback_recipe,
            &config_with_pod_path,
            "debug_fallback",
        )
    };
    debug_result.unwrap();
    assert_eq!(debug_fallback_recipe.pod.path, PathBuf::from("/pods/test"));

    let temp_dir = TestTempDir::new("validate_diag");
    let broken_path = temp_dir.join("broken.pod");
    system_fs::write_file(
        &broken_path,
        "pod broken {\n    name Broken\n}\ncontainer {\n    image alpine:latest\n}\n",
    )
    .unwrap();
    let mut config_temp = Config::new();
    config_temp.pods.path = PathBuf::from("/pods");
    config_temp.recipes.path = temp_dir.to_path_buf();
    let broken_error = Recipe::inspect(&config_temp, "broken").unwrap_err();
    match broken_error {
        PodError::Recipe(recipe_error) => {
            assert_eq!(recipe_error.kind, RecipeErrorKind::MissingPodRegistry);
            assert!(recipe_error.diagnostic.is_some());
        }
        other => panic!("expected MissingPodRegistry with diagnostic, got {other:?}"),
    }

    for inverted_publish in ["publish 600-500", "publish 8090-8080 8080-8090"] {
        let input = format!(
            "pod app {{\n    name App\n    registry docker.io\n    {inverted_publish}\n}}\ncontainer {{\n    image alpine:latest\n}}\n"
        );
        let error = Recipe::from_str(&input).unwrap_err();
        assert!(
            matches!(
                error,
                PodError::Recipe(ref recipe_error)
                    if recipe_error.kind == RecipeErrorKind::InvalidPublish
            ),
            "expected InvalidPublish for {inverted_publish:?}, got {error:?}"
        );
    }

    let bad_command_path = temp_dir.join("bad_cmd.pod");
    system_fs::write_file(
        &bad_command_path,
        "\
pod demo {
    name \"Demo\"
    registry docker.io
    command migrate {
        description \"Run migrations\"
        container *missing
        execute \"echo hi\"
    }
}
container *app {
    image alpine:latest
}
",
    )
    .unwrap();
    let bad_command_error = Recipe::inspect(&config_temp, "bad_cmd").unwrap_err();
    match bad_command_error {
        PodError::Recipe(recipe_error) => {
            assert_eq!(recipe_error.kind, RecipeErrorKind::ContainerNotFound);
            assert_eq!(
                recipe_error.line,
                Some(6),
                "command target error must point to the 'container' directive line"
            );
            let diagnostic = recipe_error.diagnostic.as_ref().unwrap();
            assert_eq!(diagnostic.line_number, 6);
            assert_eq!(diagnostic.col_number, 19);
            assert_eq!(diagnostic.annotation_carets, "                  ^^^^^^^^");
        }
        other => panic!("expected ContainerNotFound at line 6, got {other:?}"),
    }

    let bad_image_path = temp_dir.join("bad_img.pod");
    system_fs::write_file(
        &bad_image_path,
        "\
pod demo {
    name \"Demo\"
    registry docker.io
}
container *app {
    restart always
    image localhost:5000/org/app:1.0
}
",
    )
    .unwrap();
    let bad_image_error = Recipe::inspect(&config_temp, "bad_img").unwrap_err();
    match bad_image_error {
        PodError::Recipe(recipe_error) => {
            assert_eq!(recipe_error.kind, RecipeErrorKind::InvalidImage);
            assert_eq!(
                recipe_error.line,
                Some(7),
                "combined registry/image error must point to the 'image' directive line"
            );
            let diagnostic = recipe_error.diagnostic.as_ref().unwrap();
            assert_eq!(diagnostic.line_number, 7);
            assert_eq!(diagnostic.col_number, 11);
            assert_eq!(
                diagnostic.annotation_carets,
                "          ^^^^^^^^^^^^^^^^^^^^^^^^^^"
            );
        }
        other => panic!("expected InvalidImage at line 7, got {other:?}"),
    }
}
