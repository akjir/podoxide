// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Pod domain models (`pod` and `command` blocks in `.pod` recipes) and single-pod Podman operations.

pub(crate) mod validation;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use crate::error::{PodError, RecipeError};
use crate::io::exec::command::ExecOutcome;
use crate::io::exec::podman::{self, CreatePod};

/// Pod configuration and custom command definitions from the `pod` block of a `.pod` recipe.
#[derive(Clone, Debug, Default)]
pub struct Pod {
    pub commands: BTreeMap<String, PodCommand>,
    pub description: String,
    pub id: String,
    pub line: usize,
    pub name: String,
    pub options: Vec<String>,
    pub path: PathBuf,
    pub publish: Vec<String>,
    pub registry: String,
    creation_state: Cell<PodCreationState>,
}

impl Pod {
    /// Validates `self.id`, `self.publish`, and `self.options` before executing `podman pod create`.
    ///
    /// # Errors
    ///
    /// Returns [`RecipeError`] when `self.id`, any `publish` entry, or any `option` value is invalid.
    pub fn validate_create(&self) -> Result<(), RecipeError> {
        validation::validate_pod_id(self)?;
        validation::validate_pod_publish(&self.publish, self.line)?;
        validation::validate_pod_options(&self.options, self.line)
    }

    /// Executes `podman pod create` assuming [`Self::validate_create`] has already succeeded.
    pub(crate) fn create_validated<W: Write, E: Write>(
        &self,
        simulate: bool,
        stdout: &mut W,
        stderr: &mut E,
    ) -> Result<ExecOutcome, PodError> {
        let prefix = format!("Create pod '{}' ('{}'): ", self.name, self.id);
        let outcome = podman::create_pod(
            &CreatePod {
                options: &self.options,
                pod_name: &self.id,
                publish: &self.publish,
            },
            &prefix,
            simulate,
            stdout,
            stderr,
        )?;
        if outcome == ExecOutcome::Succeeded {
            if simulate {
                if self.creation_state.get() == PodCreationState::Unknown {
                    self.creation_state.set(PodCreationState::Simulated);
                }
            } else {
                self.creation_state.set(PodCreationState::Created);
            }
        }
        Ok(outcome)
    }

    /// Ensures this pod exists assuming [`Self::validate_create`] has already succeeded.
    pub(crate) fn ensure_created_validated<W, E, F>(
        &self,
        simulate: bool,
        pod_exists: F,
        stdout: &mut W,
        stderr: &mut E,
    ) -> Result<ExecOutcome, PodError>
    where
        W: Write,
        E: Write,
        F: FnOnce(&str) -> bool,
    {
        let already_created = match self.creation_state.get() {
            PodCreationState::Created => true,
            PodCreationState::Simulated => simulate,
            PodCreationState::Unknown => false,
        };
        if already_created {
            return Ok(ExecOutcome::Succeeded);
        }
        if pod_exists(&self.id) {
            self.creation_state.set(PodCreationState::Created);
            return Ok(ExecOutcome::Succeeded);
        }
        self.create_validated(simulate, stdout, stderr)
    }

    /// Removes this pod in Podman assuming `self.id` has already been validated.
    pub(crate) fn remove_validated<W: Write, E: Write>(
        &self,
        simulate: bool,
        stdout: &mut W,
        stderr: &mut E,
    ) -> Result<ExecOutcome, PodError> {
        let prefix = format!("Remove pod '{}' ('{}'): ", self.name, self.id);
        let outcome = podman::remove_pod(&self.id, &prefix, simulate, stdout, stderr)?;
        if !simulate || self.creation_state.get() == PodCreationState::Simulated {
            self.creation_state.set(PodCreationState::Unknown);
        }
        Ok(outcome)
    }

    /// Stops this pod in Podman assuming `self.id` has already been validated.
    pub(crate) fn stop_validated<W: Write, E: Write>(
        &self,
        simulate: bool,
        stdout: &mut W,
        stderr: &mut E,
    ) -> Result<ExecOutcome, PodError> {
        let prefix = format!("Stop pod '{}' ('{}'): ", self.name, self.id);
        podman::stop_pod(&self.id, &prefix, simulate, stdout, stderr)
    }
}

impl Eq for Pod {}

impl PartialEq for Pod {
    fn eq(&self, other: &Self) -> bool {
        self.commands == other.commands
            && self.description == other.description
            && self.id == other.id
            && self.line == other.line
            && self.name == other.name
            && self.options == other.options
            && self.path == other.path
            && self.publish == other.publish
            && self.registry == other.registry
    }
}

/// Custom command definition from a `command <name>` sub-block inside a `pod` block.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PodCommand {
    pub container: String,
    pub container_line: usize,
    pub description: String,
    pub execute: String,
    pub line: usize,
    pub name: String,
    pub user: Option<String>,
}

impl PodCommand {
    /// Creates a new [`PodCommand`] with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Cached pod existence state tracked across container operations in a single run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PodCreationState {
    Created,
    Simulated,
    #[default]
    Unknown,
}

#[cfg(test)]
mod tests {
    use crate::error::RecipeErrorKind;
    use crate::io::exec::command::ExecOutcome;
    use super::{Pod, PodCommand};

    #[test]
    fn pod_and_pod_command_defaults_equality_and_state_transitions() {
        let mut pod = Pod::default();
        assert!(pod.commands.is_empty());
        assert!(pod.description.is_empty());
        assert!(pod.id.is_empty());
        assert_eq!(pod.line, 0);
        assert!(pod.name.is_empty());
        assert!(pod.options.is_empty());
        assert!(pod.path.as_os_str().is_empty());
        assert!(pod.publish.is_empty());
        assert!(pod.registry.is_empty());

        let command = PodCommand::new();
        assert!(command.container.is_empty());
        assert!(command.description.is_empty());
        assert!(command.execute.is_empty());
        assert_eq!(command.line, 0);
        assert!(command.name.is_empty());
        assert_eq!(command.user, None);

        pod.id = String::from("si_po");
        pod.name = String::from("Simple Pod");
        pod.publish = vec![
            String::from("127.0.0.1:42:21/TCP"),
            String::from("127.0.0.1::42"),
        ];
        pod.options = vec![
            String::from("--unknown thing"),
            String::from("--another"),
            String::from("unknown"),
        ];
        let baseline = pod.clone();
        assert_eq!(pod, baseline);

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        pod.validate_create().unwrap();
        assert_eq!(
            pod.create_validated(true, &mut stdout, &mut stderr)
                .unwrap(),
            ExecOutcome::Succeeded
        );
        assert_eq!(
            pod, baseline,
            "Pod equality must remain invariant after create_validated flips creation_state"
        );
        assert_eq!(
            pod.stop_validated(true, &mut stdout, &mut stderr).unwrap(),
            ExecOutcome::Succeeded
        );
        assert_eq!(
            pod.remove_validated(true, &mut stdout, &mut stderr)
                .unwrap(),
            ExecOutcome::Succeeded
        );
        let simulated = String::from_utf8(stdout.clone()).unwrap();
        assert!(simulated.contains(
            "podman pod create --name si_po --publish 127.0.0.1:42:21/TCP --publish 127.0.0.1::42 --unknown thing --another unknown"
        ));
        assert!(simulated.contains("podman pod stop si_po"));
        assert!(simulated.contains("podman pod rm si_po"));

        let mut ensure_output = Vec::new();
        pod.ensure_created_validated(true, |_| false, &mut ensure_output, &mut stderr)
            .unwrap();
        assert_eq!(pod, baseline);
        assert_eq!(
            std::str::from_utf8(&ensure_output).unwrap().lines().count(),
            2
        );
        pod.ensure_created_validated(
            true,
            |_| panic!("pod_exists should not be called once pod is marked created"),
            &mut ensure_output,
            &mut stderr,
        )
        .unwrap();
        assert_eq!(
            std::str::from_utf8(&ensure_output).unwrap().lines().count(),
            2
        );

        // Simulated creation must not satisfy live ensure_created_validated calls.
        let mut live_checked = false;
        let mut live_output = Vec::new();
        pod.ensure_created_validated(
            false,
            |_| {
                live_checked = true;
                true
            },
            &mut live_output,
            &mut stderr,
        )
        .unwrap();
        assert!(live_checked);
        assert!(live_output.is_empty());

        // Simulated remove must preserve Created state.
        pod.remove_validated(true, &mut stdout, &mut stderr)
            .unwrap();
        pod.ensure_created_validated(
            false,
            |_| panic!("simulated remove must not clear live Created state"),
            &mut live_output,
            &mut stderr,
        )
        .unwrap();
    }

    #[test]
    fn pod_validate_create_rejects_malformed_id_publish_options_and_zero_line() {
        let zero_line_pod = Pod {
            id: String::from("-bad"),
            ..Pod::default()
        };
        let error = zero_line_pod.validate_create().unwrap_err();
        assert_eq!(error.kind, RecipeErrorKind::InvalidPodId);
        assert_eq!(error.line, None);
        assert!(!error.to_string().contains("line 0:"));
        assert!(!error.to_string().contains("line 1:"));

        let mut bad_publish = Pod {
            id: String::from("ok_pod"),
            line: 11,
            ..Pod::default()
        };
        for invalid_publish in [
            "",
            "--privileged",
            "-p",
            "80:80\nspoof",
            "80:80\u{202E}",
            "8080:80/BOGUS",
            "foo:bar",
        ] {
            bad_publish.publish = vec![String::from(invalid_publish)];
            let error = bad_publish.validate_create().unwrap_err();
            assert_eq!(error.kind, RecipeErrorKind::InvalidPublish);
            assert_eq!(error.line, Some(11));
        }

        let mut bad_option = Pod {
            id: String::from("ok_pod"),
            line: 13,
            ..Pod::default()
        };
        for invalid_option in [
            "",
            "   ",
            "--flag\nspoof",
            "--flag\u{202E}spoof",
            "--flag\0spoof",
        ] {
            bad_option.options = vec![String::from(invalid_option)];
            let error = bad_option.validate_create().unwrap_err();
            assert_eq!(error.kind, RecipeErrorKind::InvalidOption);
            assert_eq!(error.line, Some(13));
        }
    }
}
