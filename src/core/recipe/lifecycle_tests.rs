// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for recipe-level pod lifecycle execution in [`super::lifecycle`].

use std::str::FromStr;

use crate::core::update::{PullCache, UpdateAction};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{self, PullOutcome, PullResult};
use crate::io::log;
use super::Recipe;
use super::lifecycle::{create, down, reload, reload_with_checks, remove, restart, start, stop, up};
use super::update::pull_with_cache;
use super::update_tests::run_update_no_inspect;

pub(super) fn sample_multi_container_recipe() -> Recipe {
    let psl = r#"
pod order {
    name "Order Stack"
    path /pods/order
    registry obey.io
    publish "127.0.0.1:42" 21 TCP
    publish 42 21 UDP
    publish 42 21
    publish "" "127.0.0.1::42"
    option "--unknown thing"
    option --another unknown
}
container {
    image order:1
}
container *two {
    image order:2
}
container three {
    image order:3
    registry custom.io
}
"#;
    let mut recipe = Recipe::from_str(psl).unwrap();
    for (index, container) in recipe.containers.iter_mut().enumerate() {
        container.ensure_name(&recipe.pod.id, index + 1).unwrap();
    }
    recipe
}

#[test]
fn recipe_composite_lifecycles_up_down_restart_reload_pull_update() {
    let recipe = sample_multi_container_recipe();

    let mut up_down_output = Vec::new();
    let mut stderr = Vec::new();
    assert_eq!(
        up(&recipe, true, &mut up_down_output, &mut stderr).unwrap(),
        ExecOutcome::Succeeded
    );
    assert_eq!(
        down(&recipe, true, &mut up_down_output, &mut stderr).unwrap(),
        ExecOutcome::Succeeded
    );
    let up_down_lines: Vec<&str> = std::str::from_utf8(&up_down_output)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(up_down_lines.len(), 30);
    assert_eq!(up_down_lines[0], "Create pod 'Order Stack' ('order'):");
    assert_eq!(up_down_lines[8], "Start container 'order-1':");
    assert_eq!(up_down_lines[14], "Stop container 'three':");
    assert_eq!(up_down_lines[28], "Remove pod 'Order Stack' ('order'):");

    let mut restart_output = Vec::new();
    restart(&recipe, true, &mut restart_output, &mut stderr).unwrap();
    let restart_lines: Vec<&str> = std::str::from_utf8(&restart_output)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(
        restart_lines,
        vec![
            "Stop container 'three':",
            "podman stop three",
            "Stop container 'order-two':",
            "podman stop order-two",
            "Stop container 'order-1':",
            "podman stop order-1",
            "Stop pod 'Order Stack' ('order'):",
            "podman pod stop order",
            "Start container 'order-1':",
            "podman start order-1",
            "Start container 'order-two':",
            "podman start order-two",
            "Start container 'three':",
            "podman start three",
        ]
    );

    let mut pull_output = Vec::new();
    let mut pull_cache = PullCache::new();
    let mut simulated_pull = podman::pull_image_with_id;
    let pull_result = pull_with_cache(
        &recipe,
        true,
        &mut pull_cache,
        &mut simulated_pull,
        &mut pull_output,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(pull_result.action, UpdateAction::Simulated);
    assert_eq!(pull_result.containers.len(), 3);

    let mut reload_output = Vec::new();
    reload(&recipe, true, &mut reload_output, &mut stderr).unwrap();
    let reload_lines: Vec<&str> = std::str::from_utf8(&reload_output)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(reload_lines.len(), 30);

    let mut update_output = Vec::new();
    let update_result = run_update_no_inspect(
        &recipe,
        &mut simulated_pull,
        &mut update_output,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(update_result.action, UpdateAction::Simulated);
    let update_lines: Vec<&str> = std::str::from_utf8(&update_output)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(update_lines.len(), 37);
    assert!(stderr.is_empty());

    let mut up_to_date_output = Vec::new();
    let mut unchanged_pull =
        |_: &str, prefix: &str, _: bool, output: &mut Vec<u8>, _: &mut Vec<u8>| {
            log::write_print(output, &format!("{prefix}Up to date."));
            Ok(PullResult::from_outcome(PullOutcome::UpToDate))
        };
    let up_to_date_result = run_update_no_inspect(
        &recipe,
        &mut unchanged_pull,
        &mut up_to_date_output,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(up_to_date_result.action, UpdateAction::UpToDate);
    assert_eq!(
        std::str::from_utf8(&up_to_date_output)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        vec![
            "Update pod 'Order Stack' ('order') ...",
            "  Trying to pull obey.io/order:1 (order-1): Up to date.",
            "  Trying to pull obey.io/order:2 (order-two): Up to date.",
            "  Trying to pull custom.io/order:3 (three): Up to date.",
            "  Pod 'Order Stack' ('order') is up to date.",
        ]
    );

    let mut partial_update_output = Vec::new();
    let mut partial_pull =
        |image_reference: &str, prefix: &str, _: bool, output: &mut Vec<u8>, _: &mut Vec<u8>| {
            if image_reference == "obey.io/order:2" {
                log::write_print(output, &format!("{prefix}Updated."));
                Ok(PullResult::from_outcome(PullOutcome::Updated))
            } else {
                log::write_print(output, &format!("{prefix}Up to date."));
                Ok(PullResult::from_outcome(PullOutcome::UpToDate))
            }
        };
    let partial_result = run_update_no_inspect(
        &recipe,
        &mut partial_pull,
        &mut partial_update_output,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(partial_result.action, UpdateAction::Reloaded);
    let partial_lines: Vec<&str> = std::str::from_utf8(&partial_update_output)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(partial_lines.len(), 34);

    let mut failed_update_output = Vec::new();
    let mut mixed_failure_pull =
        |image_reference: &str, prefix: &str, _: bool, output: &mut Vec<u8>, _: &mut Vec<u8>| {
            if image_reference == "obey.io/order:2" {
                log::write_print(output, &format!("{prefix}Updated."));
                Ok(PullResult::from_outcome(PullOutcome::Updated))
            } else if image_reference == "custom.io/order:3" {
                log::write_print(output, &format!("{prefix}Failed."));
                Ok(PullResult::from_outcome(PullOutcome::Failed))
            } else {
                log::write_print(output, &format!("{prefix}Up to date."));
                Ok(PullResult::from_outcome(PullOutcome::UpToDate))
            }
        };
    let failed_result = run_update_no_inspect(
        &recipe,
        &mut mixed_failure_pull,
        &mut failed_update_output,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(failed_result.action, UpdateAction::Failed);
}

#[test]
fn recipe_create_start_stop_remove_ordering() {
    let recipe = sample_multi_container_recipe();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();

    create(&recipe, true, &mut stdout, &mut stderr).unwrap();
    start(&recipe, true, &mut stdout, &mut stderr).unwrap();
    stop(&recipe, true, &mut stdout, &mut stderr).unwrap();
    remove(&recipe, true, &mut stdout, &mut stderr).unwrap();

    let output = String::from_utf8(stdout).unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 30);
    assert_eq!(lines[0], "Create pod 'Order Stack' ('order'):");
    assert_eq!(lines[12], "Start container 'three':");
    assert_eq!(lines[14], "Stop container 'three':");
    assert_eq!(lines[28], "Remove pod 'Order Stack' ('order'):");
    assert!(stderr.is_empty());
}

#[test]
fn recipe_reload_with_checks_skips_absent_resources() {
    let recipe = sample_multi_container_recipe();
    let mut absent_stdout = Vec::new();
    let mut absent_stderr = Vec::new();
    let outcome = reload_with_checks(
        &recipe,
        true,
        |_| false,
        |_| false,
        &mut absent_stdout,
        &mut absent_stderr,
    )
    .unwrap();
    assert_eq!(outcome, ExecOutcome::Succeeded);
    let absent_text = String::from_utf8(absent_stdout).unwrap();
    assert!(
        !absent_text.contains("podman stop")
            && !absent_text.contains("podman rm")
            && !absent_text.contains("podman pod stop")
            && !absent_text.contains("podman pod rm"),
        "absent resources must be skipped during reload teardown:\n{absent_text}"
    );
    assert!(
        absent_text.contains("podman pod create --name order")
            && absent_text.contains("podman create --name order-1")
            && absent_text.contains("podman start three"),
        "reload must still create and start pod and containers:\n{absent_text}"
    );
}
