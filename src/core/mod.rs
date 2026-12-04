// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Core domain models, CLI argument parsing, runtime context, and mode orchestration.

pub mod cli;
pub mod config;
pub mod constants;
pub mod container;
pub mod context;
pub mod log;
pub mod modes;
pub mod pod;
pub mod recipe;
pub mod update;

pub use self::config::{Config, PodsConfig, RecipesConfig};
pub use self::constants::{APP_NAME, APP_VERSION};
pub use self::container::{Container, VolumeMount};
pub use self::context::{
    CommandAction, ConfigAction, ConnectAction, Context, DefaultAction, Flags, ImageAction,
    InitAction, LogsAction, Mode, ModeAction, RecipeAction,
};
pub use self::modes::dispatch_mode;
pub use self::pod::{Pod, PodCommand};
pub use self::recipe::Recipe;
