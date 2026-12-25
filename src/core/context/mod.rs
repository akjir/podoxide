// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Central runtime context holding configuration, parsed CLI flags, mode action, and parameters.

mod actions;
mod flags;
#[cfg(test)]
mod tests;

use std::io::Write;

use crate::core::config::Config;
use crate::error::PodError;
use crate::io::log;
pub use self::actions::{
    CommandAction, ConfigAction, ConnectAction, DefaultAction, ImageAction, InitAction, LogsAction,
    Mode, ModeAction, RecipeAction,
};
pub use self::flags::Flags;

/// Application runtime context passed through CLI parsing, mode dispatchers, and action handlers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Context {
    pub action: ModeAction,
    pub config: Config,
    pub flags: Flags,
    pub parameters: Vec<String>,
}

impl Context {
    /// Creates a new [`Context`] initialized with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the resolved [`ModeAction`] for this invocation.
    #[inline]
    #[must_use]
    pub const fn action(&self) -> ModeAction {
        self.action
    }

    /// Returns `true` when simulation is enabled via either `general.simulate` or `--simulate`.
    #[inline]
    #[must_use]
    pub const fn is_simulated(&self) -> bool {
        self.config.simulate || self.flags.simulate()
    }

    /// Loads `pods.conf` if required by the selected mode action, writing any simulate notice to `stderr`.
    ///
    /// # Errors
    ///
    /// Returns [`PodError`] if loading or validating the configuration fails.
    pub fn load_config_if_required_with<W: Write>(
        &mut self,
        stderr: &mut W,
    ) -> Result<(), PodError> {
        if self.requires_config() {
            let mut loaded = Config::load(&self.config.path)?;
            loaded.simulate |= self.flags.simulate();
            self.config = loaded;
            if self.is_simulated() && self.supports_simulate() {
                log::write_info(stderr, "Simulate mode is active.");
            }
        }
        Ok(())
    }

    /// Returns `true` if this context's mode and action require loading and parsing `pods.conf`.
    #[must_use]
    pub const fn requires_config(&self) -> bool {
        if self.action.is_help() {
            return false;
        }
        !matches!(
            self.action,
            ModeAction::Config(ConfigAction::Show)
                | ModeAction::Default(DefaultAction::Version)
                | ModeAction::Init(_)
        )
    }

    /// Returns `true` if elevated (`UID 0`) execution requires interactive confirmation for this action.
    #[must_use]
    pub const fn requires_elevation_confirmation(&self) -> bool {
        self.requires_podman()
            || matches!(
                self.action,
                ModeAction::Config(ConfigAction::Edit)
                    | ModeAction::Init(InitAction::Create)
                    | ModeAction::Recipe(RecipeAction::Edit)
            )
    }

    /// Returns `true` if this context's mode and action require a supported Podman installation (`5.8.0+`).
    #[must_use]
    pub const fn requires_podman(&self) -> bool {
        match self.action {
            ModeAction::Command(CommandAction::Exec)
            | ModeAction::Connect(ConnectAction::Shell)
            | ModeAction::Image(ImageAction::Prune | ImageAction::Update)
            | ModeAction::Logs(LogsAction::Follow | LogsAction::Show) => true,
            ModeAction::Default(action) => {
                !matches!(action, DefaultAction::Help | DefaultAction::Version)
            }
            ModeAction::Command(CommandAction::Help | CommandAction::List)
            | ModeAction::Config(_)
            | ModeAction::Connect(ConnectAction::Help)
            | ModeAction::Image(ImageAction::Help)
            | ModeAction::Init(_)
            | ModeAction::Logs(LogsAction::Help)
            | ModeAction::Recipe(_) => false,
        }
    }

    /// Returns `true` if this context's mode and action support simulation (`--simulate` / `general.simulate`).
    #[must_use]
    pub const fn supports_simulate(&self) -> bool {
        match self.action {
            ModeAction::Command(CommandAction::Exec)
            | ModeAction::Config(ConfigAction::Edit)
            | ModeAction::Connect(ConnectAction::Shell)
            | ModeAction::Image(ImageAction::Update)
            | ModeAction::Init(InitAction::Create)
            | ModeAction::Logs(LogsAction::Follow | LogsAction::Show)
            | ModeAction::Recipe(RecipeAction::Edit) => true,
            ModeAction::Default(action) => !matches!(
                action,
                DefaultAction::Help | DefaultAction::Status | DefaultAction::Version
            ),
            ModeAction::Image(ImageAction::Prune) => !self.flags.preview(),
            ModeAction::Command(CommandAction::Help | CommandAction::List)
            | ModeAction::Config(ConfigAction::Help | ConfigAction::Inspect | ConfigAction::Show)
            | ModeAction::Connect(ConnectAction::Help)
            | ModeAction::Image(ImageAction::Help)
            | ModeAction::Init(InitAction::Help)
            | ModeAction::Logs(LogsAction::Help)
            | ModeAction::Recipe(
                RecipeAction::Help
                | RecipeAction::Inspect
                | RecipeAction::List
                | RecipeAction::Show,
            ) => false,
        }
    }

    /// Returns `true` if this context's mode and action read the configured `pods.conf` file path.
    #[must_use]
    pub const fn uses_config_file(&self) -> bool {
        self.requires_config() || matches!(self.action, ModeAction::Config(ConfigAction::Show))
    }
}
