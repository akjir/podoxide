// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for upfront lifecycle validation, error sanitization, and broken-pipe tolerance in [`super::lifecycle`] and [`super::update`].

use std::io::Write;
use std::path::PathBuf;

use crate::core::container::VolumeMount;
use crate::core::update::{PodUpdateResult, PullCache};
use crate::error::{PodError, RecipeErrorKind};
use crate::io::exec::podman;
use crate::io::log::MAX_LOG_MESSAGE_BYTES;
use crate::io::system::test_support::BrokenPipeWriter;
use super::Recipe;
use super::lifecycle::{create, down, reload, remove, restart, start, stop, up};
use super::lifecycle_tests::sample_multi_container_recipe;
use super::update::pull_with_cache;
use super::update_tests::run_update_no_inspect;

fn assert_create_lifecycles_reject(
    recipe: &Recipe,
    expected_kind: RecipeErrorKind,
    expected_line: usize,
) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    assert!(matches!(
        create(recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == expected_kind && error.line == Some(expected_line)
    ));
    assert!(matches!(
        up(recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == expected_kind && error.line == Some(expected_line)
    ));
    assert!(matches!(
        reload(recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == expected_kind && error.line == Some(expected_line)
    ));
    assert!(matches!(
        update_simulated(recipe, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == expected_kind && error.line == Some(expected_line)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());
}

fn assert_invalid_pod_id_rejected(recipe: &Recipe, invalid_id: &str) {
    let mut bad_recipe = recipe.clone();
    bad_recipe.pod.id = String::from(invalid_id);
    bad_recipe.pod.line = 7;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    assert!(matches!(
        bad_recipe.pod.validate_create(),
        Err(error) if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        start(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        pull_simulated(&bad_recipe, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        remove(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        stop(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        down(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        restart(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(matches!(
        reload(&bad_recipe, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidPodId && error.line == Some(7)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());
}

fn pull_simulated<W: Write, E: Write>(
    recipe: &Recipe,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PodUpdateResult, PodError> {
    let mut cache = PullCache::new();
    let mut pull_image = podman::pull_image_with_id;
    pull_with_cache(recipe, true, &mut cache, &mut pull_image, stdout, stderr)
}

fn update_simulated<W: Write, E: Write>(
    recipe: &Recipe,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<PodUpdateResult, PodError> {
    let mut pull_image = podman::pull_image_with_id;
    run_update_no_inspect(recipe, &mut pull_image, stdout, stderr)
}

#[test]
fn recipe_lifecycles_reject_invalid_fields_up_front_without_partial_execution() {
    let base_recipe = sample_multi_container_recipe();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();

    for invalid_id in ["", "--all", "-f", "bad\nname", "bad\u{202E}name"] {
        assert_invalid_pod_id_rejected(&base_recipe, invalid_id);
    }

    let mut bad_publish = base_recipe.clone();
    bad_publish.pod.line = 11;
    bad_publish.pod.publish = vec![String::from("--privileged")];
    assert_create_lifecycles_reject(&bad_publish, RecipeErrorKind::InvalidPublish, 11);

    let mut bad_option = base_recipe.clone();
    bad_option.pod.line = 13;
    bad_option.pod.options = vec![String::from("--flag\nspoof")];
    assert_create_lifecycles_reject(&bad_option, RecipeErrorKind::InvalidOption, 13);

    let mut bad_image = base_recipe.clone();
    bad_image.containers[1].line = 24;
    bad_image.containers[1].image = String::from("--help");
    assert_create_lifecycles_reject(&bad_image, RecipeErrorKind::InvalidImage, 24);
    assert!(matches!(
        pull_simulated(&bad_image, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidImage && error.line == Some(24)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    let mut bad_name = base_recipe.clone();
    bad_name.containers[1].line = 25;
    bad_name.containers[1].name = String::from("--all");
    assert_create_lifecycles_reject(&bad_name, RecipeErrorKind::InvalidContainerName, 25);
    assert!(matches!(
        pull_simulated(&bad_name, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(matches!(
        start(&bad_name, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(matches!(
        stop(&bad_name, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(matches!(
        remove(&bad_name, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(matches!(
        down(&bad_name, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(matches!(
        restart(&bad_name, true, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(25)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    let mut empty_name = base_recipe.clone();
    empty_name.containers[1].line = 26;
    empty_name.containers[1].name.clear();
    assert_create_lifecycles_reject(&empty_name, RecipeErrorKind::InvalidContainerName, 26);
    assert!(matches!(
        pull_simulated(&empty_name, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidContainerName && error.line == Some(26)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    let mut bad_registry = base_recipe.clone();
    bad_registry.pod.line = 12;
    bad_registry.pod.registry = String::from("--tls-verify=false");
    assert_create_lifecycles_reject(&bad_registry, RecipeErrorKind::InvalidRegistry, 12);
    assert!(matches!(
        pull_simulated(&bad_registry, &mut stdout, &mut stderr),
        Err(PodError::Recipe(error))
            if error.kind == RecipeErrorKind::InvalidRegistry && error.line == Some(12)
    ));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    let mut bad_volume_path = base_recipe;
    bad_volume_path.pod.path = PathBuf::new();
    bad_volume_path.containers[1].line = 27;
    bad_volume_path.containers[1].volumes.push(VolumeMount {
        container_dir: String::from("/data"),
        host_dir: String::from("./data"),
        options: String::new(),
    });
    assert_create_lifecycles_reject(&bad_volume_path, RecipeErrorKind::InvalidVolume, 27);
}

#[test]
fn recipe_pull_sanitizes_name_and_tolerates_broken_pipe() {
    let recipe = sample_multi_container_recipe();
    let mut broken_stdout = BrokenPipeWriter;
    let mut stderr = Vec::new();

    assert!(create(&recipe, true, &mut broken_stdout, &mut stderr).is_ok());
    assert!(start(&recipe, true, &mut broken_stdout, &mut stderr).is_ok());
    assert!(
        recipe
            .pod
            .stop_validated(true, &mut broken_stdout, &mut stderr)
            .is_ok()
    );
    assert!(
        recipe
            .pod
            .remove_validated(true, &mut broken_stdout, &mut stderr)
            .is_ok()
    );
    assert!(pull_simulated(&recipe, &mut broken_stdout, &mut stderr).is_ok());
    assert!(update_simulated(&recipe, &mut broken_stdout, &mut stderr).is_ok());

    let mut injected = recipe;
    injected.pod.name = format!(
        "Bad\nINFO: Spoof\r\x1b[31m\0\u{009b}\u{202E}{}",
        "ä".repeat(MAX_LOG_MESSAGE_BYTES)
    );
    let mut stdout = Vec::new();
    pull_simulated(&injected, &mut stdout, &mut stderr).unwrap();
    let output = String::from_utf8(stdout).unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 7);
    let first_line = lines[0];
    assert!(first_line.starts_with("Update pod 'Bad INFO: Spoof"));
    assert!(first_line.len() <= MAX_LOG_MESSAGE_BYTES);
    assert!(!first_line.contains('\r'));
    assert!(!first_line.contains('\x1b'));
    assert!(!first_line.contains('\0'));
    assert!(!first_line.contains('\u{009b}'));
    assert!(!first_line.contains('\u{202E}'));
}
