// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods image update <target...>`.

use std::io::Write;

use crate::core::context::Context;
use crate::core::modes::update_runner;
use crate::core::update::SummaryKind;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;

/// Pulls the latest container images from configured registries for all containers in target
/// recipes or explicitly targeted containers (`<recipe>/<container>`) without reloading running
/// pods, printing a grouped `Update Summary:` on completion.
///
/// # Workflow
///
/// 1. Expand `@<group>` and `<recipe>` targets (or resolve `<recipe>/<container>` targets) in
///    `context.parameters` against `context.config.recipes.groups`, preserving first-appearance
///    order and deduplicating repeated targets.
/// 2. For pod/group targets: pull the latest image (`podman pull <image_ref>`) for each
///    container in `1..N` declaration order.
/// 3. For container targets: pull the latest image only for the targeted containers.
/// 4. Render the grouped `Update Summary:` section (`Updated`, `Failed`, `Up to date`, or
///    `Simulated`) and concluding totals line.
///
/// # Errors
///
/// Returns [`PodError`] if target expansion or resolution fails, a targeted `.pod` recipe file
/// cannot be read or validated, or `podman pull` fails to spawn.
pub fn handle<W: Write, E: Write>(
    context: &Context,
    stdout: &mut W,
    stderr: &mut E,
) -> Result<ExecOutcome, PodError> {
    update_runner::execute_live_update(context, SummaryKind::ImagePull, stdout, stderr)
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;
    use crate::core::context::{Context, ImageAction, ModeAction};
    use crate::core::modes::update_runner;
    use crate::core::update::SummaryKind;
    use crate::error::{CliErrorKind, ConfigErrorKind, PodError};
    use crate::io::exec::command::ExecOutcome;
    use crate::io::exec::podman::{PullOutcome, PullResult};
    use crate::io::log;
    use crate::io::system::test_support::write_sample_workspace;
    use super::handle;

    #[test]
    fn handle_pulls_recipe_and_group_targets_and_rejects_invalid_targets() {
        let (_workspace, config_path) = write_sample_workspace("image_update");
        let mut context = Context::new();
        context.config = Config::load(&config_path).unwrap();
        context.action = ModeAction::Image(ImageAction::Update);

        let missing_error = handle(&context, &mut Vec::new(), &mut Vec::new()).unwrap_err();
        match missing_error {
            PodError::Cli(cli_error) => assert_eq!(cli_error.kind, CliErrorKind::MissingTarget),
            other => panic!("expected PodError::Cli(MissingTarget), got {other:?}"),
        }

        context.parameters = vec![String::from("unknown_recipe")];
        let unknown_error = handle(&context, &mut Vec::new(), &mut Vec::new()).unwrap_err();
        match unknown_error {
            PodError::Config(config_error) => {
                assert_eq!(config_error.kind, ConfigErrorKind::RecipeNotFound);
            }
            other => panic!("expected PodError::Config(RecipeNotFound), got {other:?}"),
        }

        context.parameters = vec![String::from("@all")];
        assert!(handle(&context, &mut Vec::new(), &mut Vec::new()).is_ok());

        let mut mock_pull = |image_ref: &str,
                             prefix: &str,
                             _simulate: bool,
                             stdout: &mut Vec<u8>,
                             _stderr: &mut Vec<u8>|
         -> Result<PullResult, PodError> {
            let outcome = if image_ref.contains("example-app") {
                PullOutcome::Updated
            } else {
                PullOutcome::UpToDate
            };
            let suffix = if outcome == PullOutcome::Updated {
                "Updated."
            } else {
                "Up to date."
            };
            log::write_print(stdout, &format!("{prefix}{suffix}"));
            Ok(PullResult::from_outcome(outcome))
        };

        let mut pod_out = Vec::new();
        let pod_outcome = update_runner::execute_update_with(
            &context,
            SummaryKind::ImagePull,
            &mut mock_pull,
            &mut pod_out,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(pod_outcome, ExecOutcome::Succeeded);
        let pod_text = String::from_utf8(pod_out).unwrap();
        assert!(pod_text.contains("Update Summary:\n"));
        assert!(pod_text.contains(
            "  Updated (1):\n    - example-stack (Example Web Stack): example-stack-app (docker.io/example/example-app:latest)\n"
        ));
        assert!(
            pod_text.contains("Checked 1 pod (2 images): 1 updated, 1 up to date, 0 failed.\n")
        );

        context.parameters = vec![
            String::from("recipe/1"),
            String::from("recipe/*db"),
            String::from("recipe/db"),
            String::from("recipe/example-stack-db"),
            String::from("recipe/app"),
        ];
        assert!(handle(&context, &mut Vec::new(), &mut Vec::new()).is_ok());

        let mut container_out = Vec::new();
        let container_outcome = update_runner::execute_update_with(
            &context,
            SummaryKind::ImagePull,
            &mut mock_pull,
            &mut container_out,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(container_outcome, ExecOutcome::Succeeded);
        let container_text = String::from_utf8(container_out).unwrap();
        assert!(container_text.contains(
            "  Updated (1):\n    - example-stack-app (docker.io/example/example-app:latest)\n"
        ));
        assert!(container_text.contains("  Up to date (1):\n    - example-stack-db\n"));
        assert!(container_text.contains("Checked 2 images: 1 updated, 1 up to date, 0 failed.\n"));
    }
}
