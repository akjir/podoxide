// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Offline, read-only shell completion engine backing `pods __complete <cursor_index> -- <words...>`.

mod sources;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Write;
use std::str::FromStr;

use crate::core::cli::MAX_CLI_ARGS;
use crate::core::context::{
    CommandAction, ConfigAction, ConnectAction, DefaultAction, ImageAction, InitAction, LogsAction,
    Mode, RecipeAction,
};
use crate::utilities::string;
use self::sources::ConfigSources;

const FLAGS_COMMON: &[(u16, &str)] = &[
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_SIMULATE, "--simulate"),
];
const FLAGS_DEFAULT_STATUS: &[(u16, &str)] = &[
    (FLAG_ALL, "--all"),
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_FULL, "--full"),
    (FLAG_SIMULATE, "--simulate"),
];
const FLAGS_DEFAULT_STATUS_TARGETED: &[(u16, &str)] = &[
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_FULL, "--full"),
    (FLAG_SIMULATE, "--simulate"),
];
const FLAGS_HELP: &[(u16, &str)] = &[(FLAG_CONFIG, "--config"), (FLAG_DEBUG, "--debug")];
const FLAGS_IMAGE_PRUNE: &[(u16, &str)] = &[
    (FLAG_ALL, "--all"),
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_FORCE, "--force"),
    (FLAG_PREVIEW, "--preview"),
    (FLAG_SIMULATE, "--simulate"),
];
const FLAGS_INIT: &[(u16, &str)] = &[(FLAG_DEBUG, "--debug"), (FLAG_SIMULATE, "--simulate")];
const FLAGS_INIT_HELP: &[(u16, &str)] = &[(FLAG_DEBUG, "--debug")];
const FLAGS_LOGS: &[(u16, &str)] = &[
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_SIMULATE, "--simulate"),
    (FLAG_SINCE, "--since"),
    (FLAG_TAIL, "--tail"),
    (FLAG_TIMESTAMPS, "--timestamps"),
    (FLAG_UNTIL, "--until"),
];
const FLAGS_RECIPE_LIST: &[(u16, &str)] = &[
    (FLAG_ALL, "--all"),
    (FLAG_CONFIG, "--config"),
    (FLAG_DEBUG, "--debug"),
    (FLAG_SIMULATE, "--simulate"),
];
const FLAG_ALL: u16 = 1 << 0;
const FLAG_CONFIG: u16 = 1 << 1;
const FLAG_DEBUG: u16 = 1 << 2;
const FLAG_FORCE: u16 = 1 << 3;
const FLAG_FULL: u16 = 1 << 4;
const FLAG_PREVIEW: u16 = 1 << 5;
const FLAG_SIMULATE: u16 = 1 << 6;
const FLAG_SINCE: u16 = 1 << 7;
const FLAG_TAIL: u16 = 1 << 8;
const FLAG_TIMESTAMPS: u16 = 1 << 9;
const FLAG_UNTIL: u16 = 1 << 10;
const LOG_OPTION_MASK: u16 = FLAG_SINCE | FLAG_TAIL | FLAG_TIMESTAMPS | FLAG_UNTIL;

/// Output payload emitted by the completion engine (`options\0item1\0item2\0...`).
#[derive(Debug, Default)]
pub(super) struct CompletionOutput {
    pub(super) candidates: Vec<String>,
    pub(super) filenames: bool,
    pub(super) nospace: bool,
}

impl CompletionOutput {
    /// Serializes `self` as NUL-delimited completion output (`<opts>\0<item>\0...`) and flushes `writer`.
    fn write_nul_protocol<W: Write>(&self, writer: &mut W) {
        if self.candidates.is_empty() {
            return;
        }
        let header = match (self.filenames, self.nospace) {
            (true, true) => "filenames,nospace",
            (true, false) => "filenames",
            (false, true) => "nospace",
            (false, false) => "",
        };
        let total_bytes = self
            .candidates
            .iter()
            .fold(header.len().saturating_add(1), |total, item| {
                total.saturating_add(item.len()).saturating_add(1)
            });
        let mut buffer = Vec::with_capacity(total_bytes);
        buffer.extend_from_slice(header.as_bytes());
        buffer.push(0);
        for candidate in &self.candidates {
            buffer.extend_from_slice(candidate.as_bytes());
            buffer.push(0);
        }
        let _ = writer.write_all(&buffer);
        let _ = writer.flush();
    }
}

/// Action resolved while scanning preceding completion words, including implicit `command` targets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CompletionAction {
    Command(CommandAction),
    CommandImplicit,
    Config(ConfigAction),
    Connect(ConnectAction),
    Default(DefaultAction),
    Image(ImageAction),
    Init(InitAction),
    Logs(LogsAction),
    Recipe(RecipeAction),
}

impl CompletionAction {
    /// Returns `true` when the resolved completion action is a `help` sub-action.
    #[must_use]
    const fn is_help(self) -> bool {
        matches!(
            self,
            Self::Command(CommandAction::Help)
                | Self::Config(ConfigAction::Help)
                | Self::Connect(ConnectAction::Help)
                | Self::Default(DefaultAction::Help)
                | Self::Image(ImageAction::Help)
                | Self::Init(InitAction::Help)
                | Self::Logs(LogsAction::Help)
                | Self::Recipe(RecipeAction::Help)
        )
    }

    /// Returns the maximum positional target count accepted by this action, or `None` when unbounded.
    #[must_use]
    const fn max_targets(self) -> Option<usize> {
        match self {
            Self::Command(CommandAction::Help)
            | Self::Config(_)
            | Self::Connect(ConnectAction::Help)
            | Self::Default(DefaultAction::Help | DefaultAction::Version)
            | Self::Image(ImageAction::Help | ImageAction::Prune)
            | Self::Init(_)
            | Self::Logs(LogsAction::Help)
            | Self::Recipe(RecipeAction::Help | RecipeAction::List) => Some(0),
            Self::Command(CommandAction::List)
            | Self::Connect(ConnectAction::Shell)
            | Self::Logs(LogsAction::Follow | LogsAction::Show)
            | Self::Recipe(RecipeAction::Edit | RecipeAction::Inspect | RecipeAction::Show) => {
                Some(1)
            }
            Self::Command(CommandAction::Exec) | Self::CommandImplicit => Some(2),
            Self::Default(_) | Self::Image(ImageAction::Update) => None,
        }
    }
}

/// Parsed state derived from scanning `COMP_WORDS[1..COMP_CWORD]`.
#[derive(Debug, Default)]
struct CompletionState {
    aborted: bool,
    action: Option<CompletionAction>,
    config_argument: String,
    has_container_target: bool,
    has_pod_target: bool,
    mode: Option<Mode>,
    seen_flags: u16,
    split_at_prefix: bool,
    target_set: BTreeSet<String>,
    targets: Vec<String>,
}

impl CompletionState {
    /// Evaluates whether `--all` is permitted for `mode`, `self.action`, and `self.targets`.
    #[must_use]
    fn all_flag_compatible(&self, mode: Mode) -> bool {
        match mode {
            Mode::Default => {
                self.action == Some(CompletionAction::Default(DefaultAction::Status))
                    && self.targets.is_empty()
            }
            Mode::Image => matches!(
                self.action,
                None | Some(CompletionAction::Image(ImageAction::Prune))
            ),
            Mode::Recipe => matches!(
                self.action,
                None | Some(CompletionAction::Recipe(RecipeAction::List))
            ),
            _ => false,
        }
    }

    /// Evaluates whether the scanned flags are compatible with one another and the resolved mode, action, and targets.
    #[must_use]
    fn flags_compatible(&self) -> bool {
        let has_force = self.has_flag(FLAG_FORCE);
        let has_preview = self.has_flag(FLAG_PREVIEW);
        let has_full = self.has_flag(FLAG_FULL);
        let has_log_option = self.has_log_option();
        if (has_force && has_preview)
            || (has_full && (has_force || has_preview || has_log_option))
            || ((has_force || has_preview) && has_log_option)
            || (self.has_flag(FLAG_ALL) && has_log_option)
        {
            return false;
        }
        let Some(mode) = self.mode else {
            return true;
        };
        self.mode_flags_compatible(mode)
    }

    /// Returns `true` when every bit in `mask` has been observed in preceding CLI words.
    #[inline]
    #[must_use]
    const fn has_flag(&self, mask: u16) -> bool {
        (self.seen_flags & mask) == mask
    }

    /// Returns `true` when any logs-only option (`--since`, `--tail`, `--timestamps`, `--until`) was seen.
    #[inline]
    #[must_use]
    const fn has_log_option(&self) -> bool {
        (self.seen_flags & LOG_OPTION_MASK) != 0
    }

    /// Records `mask` as observed in preceding CLI words.
    #[inline]
    const fn insert_flag(&mut self, mask: u16) {
        self.seen_flags |= mask;
    }

    /// Evaluates mode- and action-scoped flag compatibility once `mode` is known.
    #[must_use]
    fn mode_flags_compatible(&self, mode: Mode) -> bool {
        if self.has_flag(FLAG_CONFIG) && mode == Mode::Init {
            return false;
        }
        if self.has_flag(FLAG_FULL)
            && !(mode == Mode::Default
                && self.action == Some(CompletionAction::Default(DefaultAction::Status)))
        {
            return false;
        }
        if (self.has_flag(FLAG_FORCE) || self.has_flag(FLAG_PREVIEW))
            && !(mode == Mode::Image
                && matches!(
                    self.action,
                    None | Some(CompletionAction::Image(ImageAction::Prune))
                ))
        {
            return false;
        }
        if self.has_log_option()
            && !(mode == Mode::Logs
                && matches!(
                    self.action,
                    None | Some(CompletionAction::Logs(
                        LogsAction::Follow | LogsAction::Show
                    ))
                ))
        {
            return false;
        }
        !self.has_flag(FLAG_ALL) || self.all_flag_compatible(mode)
    }

    /// Records a target parameter in `targets`, `target_set`, and container/pod tracking flags.
    fn push_target(&mut self, target: String) {
        if target.contains('/') {
            self.has_container_target = true;
        } else {
            self.has_pod_target = true;
        }
        self.target_set.insert(target.clone());
        self.targets.push(target);
    }
}

/// Outcome of scanning the value token following a value-taking flag (`--config`, `--since`, `--tail`, `--until`).
enum ConsumedFlagValue<'a> {
    Pending,
    Value {
        is_equals_split: bool,
        value: &'a str,
    },
}

/// Parses `raw_arguments` (`<cursor_index> -- <words...>`) and writes NUL-delimited completion results to `stdout`.
pub(crate) fn run_complete<W: Write>(raw_arguments: &[OsString], stdout: &mut W) {
    let Some((cursor_index, words)) = parse_complete_invocation(raw_arguments) else {
        return;
    };
    let output = compute_completions(&words, cursor_index);
    output.write_nul_protocol(stdout);
}

/// Returns allowed `(flag_bit, flag_name)` pairs for `Mode::Default`.
#[must_use]
fn allowed_flags_for_default(state: &CompletionState) -> &'static [(u16, &'static str)] {
    match state.action {
        Some(CompletionAction::Default(DefaultAction::Help | DefaultAction::Version)) => FLAGS_HELP,
        Some(CompletionAction::Default(DefaultAction::Status)) if state.targets.is_empty() => {
            FLAGS_DEFAULT_STATUS
        }
        Some(CompletionAction::Default(DefaultAction::Status)) => FLAGS_DEFAULT_STATUS_TARGETED,
        _ => FLAGS_COMMON,
    }
}

/// Returns the static table of allowed `(flag_bit, flag_name)` pairs for `state`.
#[must_use]
fn allowed_flags_for_state(state: &CompletionState) -> &'static [(u16, &'static str)] {
    match state.mode {
        None => FLAGS_COMMON,
        Some(Mode::Command | Mode::Config | Mode::Connect) => {
            if state.action.is_some_and(CompletionAction::is_help) {
                FLAGS_HELP
            } else {
                FLAGS_COMMON
            }
        }
        Some(Mode::Default) => allowed_flags_for_default(state),
        Some(Mode::Image) => match state.action {
            Some(CompletionAction::Image(ImageAction::Help)) => FLAGS_HELP,
            Some(CompletionAction::Image(ImageAction::Update)) => FLAGS_COMMON,
            _ => FLAGS_IMAGE_PRUNE,
        },
        Some(Mode::Init) => match state.action {
            Some(CompletionAction::Init(InitAction::Help)) => FLAGS_INIT_HELP,
            _ => FLAGS_INIT,
        },
        Some(Mode::Logs) => match state.action {
            Some(CompletionAction::Logs(LogsAction::Help)) => FLAGS_HELP,
            _ => FLAGS_LOGS,
        },
        Some(Mode::Recipe) => match state.action {
            Some(CompletionAction::Recipe(RecipeAction::Help)) => FLAGS_HELP,
            None | Some(CompletionAction::Recipe(RecipeAction::List)) => FLAGS_RECIPE_LIST,
            _ => FLAGS_COMMON,
        },
    }
}

/// Validates and stores a `--config` flag value into `state`, aborting completion on CLI-invalid paths.
fn apply_config_flag_value(state: &mut CompletionState, value: &str) {
    if !sources::is_valid_config_argument(value) {
        state.aborted = true;
        return;
    }
    state.config_argument = value.to_owned();
}

/// Validates a `--since`/`--until` flag value and advances past any `:`-split timestamp tokens.
fn apply_log_time_flag_value(
    value: &str,
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
    state: &mut CompletionState,
) {
    let unquoted = sources::unquote_shell_word(value);
    if string::is_empty_value_literal(value)
        || !string::is_valid_log_time(&unquoted)
        || skip_colon_timestamp_tail(words, cursor_index, current_word, index)
    {
        state.aborted = true;
    }
}

/// Validates a `--tail` flag value against the CLI tail grammar (`all` or non-negative integer).
fn apply_tail_flag_value(state: &mut CompletionState, value: &str) {
    let unquoted = sources::unquote_shell_word(value);
    if string::is_empty_value_literal(value) || !string::is_valid_log_tail(&unquoted) {
        state.aborted = true;
    }
}

/// Maps a standalone boolean CLI flag token to its bitmask constant.
#[must_use]
fn boolean_flag_bit(word: &str) -> Option<u16> {
    match word {
        "--all" => Some(FLAG_ALL),
        "--debug" => Some(FLAG_DEBUG),
        "--force" => Some(FLAG_FORCE),
        "--full" => Some(FLAG_FULL),
        "--preview" => Some(FLAG_PREVIEW),
        "--simulate" => Some(FLAG_SIMULATE),
        "--timestamps" => Some(FLAG_TIMESTAMPS),
        _ => None,
    }
}

/// Collects recipe or maintenance-command completions for `command` mode.
fn collect_command_targets(
    state: &CompletionState,
    action: CompletionAction,
    sources: &ConfigSources,
) -> Vec<String> {
    if state.split_at_prefix {
        return Vec::new();
    }
    if matches!(
        action,
        CompletionAction::Command(CommandAction::Exec | CommandAction::List)
    ) && state.targets.is_empty()
    {
        return sources.recipes.clone();
    }
    if matches!(
        action,
        CompletionAction::Command(CommandAction::Exec) | CompletionAction::CommandImplicit
    ) && let [recipe_part] = state.targets.as_slice()
        && has_recipe(&sources.recipes, recipe_part)
    {
        return sources::load_recipe_commands(&sources.recipes_path, recipe_part);
    }
    Vec::new()
}

/// Collects sub-actions (and implicit recipe/container targets) for `connect` or `logs` mode.
fn collect_container_mode_subactions<I>(
    actions: I,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String>
where
    I: IntoIterator<Item = &'static str>,
{
    if current_word.contains('/') {
        return collect_containers_for_word(sources, current_word);
    }
    actions
        .into_iter()
        .map(String::from)
        .chain(sources.recipes.iter().cloned())
        .collect()
}

/// Collects `<recipe>/<container>` completions for a current word containing `'/'`.
fn collect_containers_for_word(sources: &ConfigSources, current_word: &str) -> Vec<String> {
    let Some((recipe_part, container_part)) = current_word.split_once('/') else {
        return Vec::new();
    };
    if !has_recipe(&sources.recipes, recipe_part) {
        return Vec::new();
    }
    sources::load_recipe_containers(&sources.recipes_path, recipe_part, container_part)
}

/// Collects action-scoped CLI flags permitted for `state`, excluding already-seen and mutually exclusive flags.
fn collect_flags(state: &CompletionState) -> Vec<String> {
    let suppress_prune_pair = state.has_flag(FLAG_FORCE) || state.has_flag(FLAG_PREVIEW);
    let mut flags = Vec::new();
    for &(bit, flag_name) in allowed_flags_for_state(state) {
        if state.has_flag(bit) {
            continue;
        }
        if suppress_prune_pair && (bit == FLAG_FORCE || bit == FLAG_PREVIEW) {
            continue;
        }
        flags.push(String::from(flag_name));
    }
    flags
}

/// Collects sub-actions for `image` mode scoped to already-seen flags.
fn collect_image_subactions(state: &CompletionState) -> Vec<String> {
    if state.has_flag(FLAG_PREVIEW) || state.has_flag(FLAG_FORCE) || state.has_flag(FLAG_ALL) {
        return vec![String::from(ImageAction::Prune.as_str())];
    }
    ImageAction::ALL
        .iter()
        .map(|action| String::from(action.as_str()))
        .collect()
}

/// Collects sub-actions for `init` mode scoped to `--config` presence.
fn collect_init_subactions(state: &CompletionState) -> Vec<String> {
    if state.has_flag(FLAG_CONFIG) {
        return Vec::new();
    }
    InitAction::ALL
        .iter()
        .map(|action| String::from(action.as_str()))
        .collect()
}

/// Collects deduplicated pod, `@group`, or `<recipe>/<container>` lifecycle targets for `state`.
fn collect_lifecycle_targets(
    state: &CompletionState,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String> {
    if state.has_pod_target && state.has_container_target {
        return Vec::new();
    }
    if state.split_at_prefix {
        return if state.has_container_target {
            Vec::new()
        } else {
            collect_unseen(&sources.groups, &state.target_set)
        };
    }
    if current_word.contains('/') {
        return if state.has_pod_target {
            Vec::new()
        } else {
            collect_containers_for_word(sources, current_word)
                .into_iter()
                .filter(|item| !state.target_set.contains(item.as_str()))
                .collect()
        };
    }
    if state.has_container_target {
        return sources
            .recipes
            .iter()
            .map(|recipe| format!("{recipe}/"))
            .collect();
    }
    sources
        .groups
        .iter()
        .chain(sources.recipes.iter())
        .filter(|item| !state.target_set.contains(item.as_str()))
        .cloned()
        .collect()
}

/// Collects sub-actions and implicit targets for `logs` mode scoped to log flags.
fn collect_logs_subactions(
    state: &CompletionState,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String> {
    let actions = LogsAction::ALL
        .iter()
        .filter(|&&action| !state.has_log_option() || action != LogsAction::Help)
        .map(|action| action.as_str());
    collect_container_mode_subactions(actions, sources, current_word)
}

/// Collects mode-specific sub-actions (and implicit recipe/container targets where supported).
fn collect_mode_subactions(
    state: &CompletionState,
    mode: Mode,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String> {
    if state.split_at_prefix {
        return Vec::new();
    }
    match mode {
        Mode::Command => CommandAction::ALL
            .iter()
            .map(|action| String::from(action.as_str()))
            .chain(sources.recipes.iter().cloned())
            .collect(),
        Mode::Config => ConfigAction::ALL
            .iter()
            .map(|action| String::from(action.as_str()))
            .collect(),
        Mode::Connect => collect_container_mode_subactions(
            ConnectAction::ALL.iter().map(|action| action.as_str()),
            sources,
            current_word,
        ),
        Mode::Default => Vec::new(),
        Mode::Image => collect_image_subactions(state),
        Mode::Init => collect_init_subactions(state),
        Mode::Logs => collect_logs_subactions(state, sources, current_word),
        Mode::Recipe => collect_recipe_subactions(state, sources),
    }
}

/// Collects sub-actions and implicit recipe targets for `recipe` mode scoped to `--all`.
fn collect_recipe_subactions(state: &CompletionState, sources: &ConfigSources) -> Vec<String> {
    if state.has_flag(FLAG_ALL) {
        return vec![String::from(RecipeAction::List.as_str())];
    }
    RecipeAction::ALL
        .iter()
        .map(|action| String::from(action.as_str()))
        .chain(sources.recipes.iter().cloned())
        .collect()
}

/// Collects single `<recipe>` or `<recipe>/<container>` targets for `connect` and `logs` modes.
fn collect_single_container_targets(
    state: &CompletionState,
    action: CompletionAction,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String> {
    if state.split_at_prefix || action.is_help() || !state.targets.is_empty() {
        return Vec::new();
    }
    if current_word.contains('/') {
        collect_containers_for_word(sources, current_word)
    } else {
        sources.recipes.clone()
    }
}

/// Collects dynamic target, container, or maintenance-command completions for a resolved mode and action.
fn collect_target_candidates(
    state: &CompletionState,
    mode: Mode,
    action: CompletionAction,
    sources: &ConfigSources,
    current_word: &str,
) -> Vec<String> {
    match mode {
        Mode::Command => collect_command_targets(state, action, sources),
        Mode::Connect | Mode::Logs => {
            collect_single_container_targets(state, action, sources, current_word)
        }
        Mode::Default => match action {
            CompletionAction::Default(DefaultAction::Help | DefaultAction::Version) => Vec::new(),
            CompletionAction::Default(DefaultAction::Status) if state.has_flag(FLAG_ALL) => {
                Vec::new()
            }
            _ => collect_lifecycle_targets(state, sources, current_word),
        },
        Mode::Image if action == CompletionAction::Image(ImageAction::Update) => {
            collect_lifecycle_targets(state, sources, current_word)
        }
        Mode::Recipe
            if !state.split_at_prefix
                && state.targets.is_empty()
                && matches!(
                    action,
                    CompletionAction::Recipe(
                        RecipeAction::Edit | RecipeAction::Inspect | RecipeAction::Show
                    )
                ) =>
        {
            sources.recipes.clone()
        }
        Mode::Config | Mode::Image | Mode::Init | Mode::Recipe => Vec::new(),
    }
}

/// Collects top-level mode names and default lifecycle actions compatible with already-seen flags.
fn collect_top_level(state: &CompletionState) -> Vec<String> {
    if state.split_at_prefix {
        return Vec::new();
    }
    if state.has_flag(FLAG_FULL) {
        return vec![String::from(DefaultAction::Status.as_str())];
    }
    if state.has_flag(FLAG_FORCE) || state.has_flag(FLAG_PREVIEW) {
        return vec![String::from(Mode::Image.as_str())];
    }
    if state.has_log_option() {
        return vec![String::from(Mode::Logs.as_str())];
    }
    if state.has_flag(FLAG_ALL) {
        return vec![
            String::from(Mode::Image.as_str()),
            String::from(Mode::Recipe.as_str()),
            String::from(DefaultAction::Status.as_str()),
        ];
    }
    let has_config = state.has_flag(FLAG_CONFIG);
    Mode::ALL_NAMED
        .iter()
        .filter(|&&mode| !(has_config && mode == Mode::Init))
        .map(|mode| String::from(mode.as_str()))
        .chain(
            DefaultAction::ALL
                .iter()
                .map(|action| String::from(action.as_str())),
        )
        .collect()
}

/// Clones every element of `items` not already present in `seen`.
fn collect_unseen(items: &[String], seen: &BTreeSet<String>) -> Vec<String> {
    items
        .iter()
        .filter(|item| !seen.contains(item.as_str()))
        .cloned()
        .collect()
}

/// Filters and formats target candidates for a resolved `(mode, action)`, enabling `nospace` on unique `<recipe>/` prefixes.
#[must_use]
fn complete_action_targets(
    state: &CompletionState,
    mode: Mode,
    action: CompletionAction,
    sources: &ConfigSources,
    current_word: &str,
) -> CompletionOutput {
    let candidates = collect_target_candidates(state, mode, action, sources, current_word);
    let filter_prefix = if state.split_at_prefix {
        Cow::Owned(format!("@{current_word}"))
    } else {
        Cow::Borrowed(current_word)
    };
    let mut output = filter_and_sort(&filter_prefix, candidates);
    if output.candidates.len() == 1 && output.candidates[0].ends_with('/') {
        output.nospace = true;
    }
    output
}

/// Handles value completion for `--config`, `--since`, `--tail`, and `--until` in split, spaced, and glued forms.
fn complete_value_flag_argument(
    state: &CompletionState,
    current_word: &str,
    previous_word: &str,
    second_previous_word: &str,
) -> Option<CompletionOutput> {
    if previous_word == "=" {
        return match second_previous_word {
            "--config" => Some(sources::complete_config_files(current_word, "")),
            "--since" | "--tail" | "--until" => Some(CompletionOutput::default()),
            _ => None,
        };
    }
    match previous_word {
        "--config" => {
            let prefix = if current_word == "=" {
                ""
            } else {
                current_word
            };
            return Some(sources::complete_config_files(prefix, ""));
        }
        "--since" | "--tail" | "--until" => return Some(CompletionOutput::default()),
        _ => {}
    }
    if let Some(prefix) = current_word.strip_prefix("--config=") {
        if state.mode == Some(Mode::Init) {
            return Some(CompletionOutput::default());
        }
        return Some(sources::complete_config_files(prefix, "--config="));
    }
    if current_word.starts_with("--since=")
        || current_word.starts_with("--tail=")
        || current_word.starts_with("--until=")
    {
        return Some(CompletionOutput::default());
    }
    None
}

/// Computes sorted, deduplicated completions and readline options for `(words, cursor_index)`.
#[must_use]
fn compute_completions(words: &[&str], cursor_index: usize) -> CompletionOutput {
    let current_word = words.get(cursor_index).copied().unwrap_or("");
    let previous_word = cursor_index
        .checked_sub(1)
        .and_then(|index| words.get(index))
        .copied()
        .unwrap_or("");
    let second_previous_word = cursor_index
        .checked_sub(2)
        .and_then(|index| words.get(index))
        .copied()
        .unwrap_or("");

    let state = scan_previous_words(words, cursor_index, current_word);
    if state.aborted || !state.flags_compatible() {
        return CompletionOutput::default();
    }
    if let Some(value_output) =
        complete_value_flag_argument(&state, current_word, previous_word, second_previous_word)
    {
        return value_output;
    }
    if current_word.starts_with('-') {
        return filter_and_sort(current_word, collect_flags(&state));
    }
    let Some(mode) = state.mode else {
        return filter_and_sort(current_word, collect_top_level(&state));
    };
    let sources = load_sources_if_needed(&state, mode);
    let Some(action) = state.action else {
        let subactions = collect_mode_subactions(&state, mode, &sources, current_word);
        return filter_and_sort(current_word, subactions);
    };
    complete_action_targets(&state, mode, action, &sources, current_word)
}

/// Consumes an optional `=` and value token following a space-separated or `=`-split value flag.
fn consume_value_flag<'a>(
    words: &[&'a str],
    cursor_index: usize,
    index: &mut usize,
) -> ConsumedFlagValue<'a> {
    if *index + 1 < cursor_index && words[*index + 1] == "=" {
        if *index + 2 < cursor_index {
            *index += 2;
            return ConsumedFlagValue::Value {
                is_equals_split: true,
                value: words[*index],
            };
        }
        *index += 1;
        return ConsumedFlagValue::Pending;
    }
    if *index + 1 < cursor_index {
        *index += 1;
        return ConsumedFlagValue::Value {
            is_equals_split: false,
            value: words[*index],
        };
    }
    ConsumedFlagValue::Pending
}

/// Filters `candidates` in place by exact case-sensitive `prefix`, removes empty items, sorts lexicographically, and deduplicates.
#[must_use]
fn filter_and_sort(prefix: &str, mut candidates: Vec<String>) -> CompletionOutput {
    candidates.retain(|item| !item.is_empty() && item.starts_with(prefix));
    candidates.sort_unstable();
    candidates.dedup();
    CompletionOutput {
        candidates,
        filenames: false,
        nospace: false,
    }
}

/// Handles a standalone `"@"` word produced by Bash `COMP_WORDBREAKS` splitting `@group`.
fn handle_split_at_word(
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
    state: &mut CompletionState,
) {
    if *index + 1 < cursor_index
        && !words[*index + 1].is_empty()
        && !words[*index + 1].starts_with('-')
    {
        *index += 1;
        let combined = format!("@{}", words[*index]);
        record_positional(state, combined);
    } else if *index + 1 == cursor_index
        && !current_word.is_empty()
        && !current_word.starts_with('-')
    {
        state.split_at_prefix = true;
    } else {
        state.aborted = true;
    }
}

/// Evaluates in O(log N) whether the sorted `recipes` slice contains `recipe_name`.
#[must_use]
fn has_recipe(recipes: &[String], recipe_name: &str) -> bool {
    recipes
        .binary_search_by(|item| item.as_str().cmp(recipe_name))
        .is_ok()
}

/// Evaluates whether `target` matches the CLI `<target>` or `<recipe>/<container>` grammar for `connect` and `logs`.
#[must_use]
fn is_valid_container_target(target: &str) -> bool {
    if let Some((recipe, container)) = target.split_once('/') {
        return string::is_valid_target_segment(recipe)
            && string::is_valid_target_segment(container);
    }
    string::is_valid_target_segment(target)
}

/// Evaluates whether `target` matches the CLI `<recipe>`, `@<group>`, or `<recipe>/<container>` lifecycle grammar.
#[must_use]
fn is_valid_lifecycle_target(target: &str) -> bool {
    if let Some((recipe, container)) = target.split_once('/') {
        return string::is_valid_target_segment(recipe)
            && string::is_valid_target_segment(container);
    }
    let segment = target.strip_prefix('@').unwrap_or(target);
    string::is_valid_target_segment(segment)
}

/// Evaluates whether `target` satisfies the positional target syntax enforced by `src/core/cli/positionals.rs` for `(mode, action)`.
#[must_use]
fn is_valid_target_for_action(mode: Mode, action: CompletionAction, target: &str) -> bool {
    match mode {
        Mode::Command | Mode::Recipe => string::is_valid_target_segment(target),
        Mode::Connect | Mode::Logs => is_valid_container_target(target),
        Mode::Default => is_valid_lifecycle_target(target),
        Mode::Image if action == CompletionAction::Image(ImageAction::Update) => {
            is_valid_lifecycle_target(target)
        }
        Mode::Config | Mode::Image | Mode::Init => false,
    }
}

/// Loads `pods.conf` groups and recipes only when the active mode and action can emit dynamic targets.
#[must_use]
fn load_sources_if_needed(state: &CompletionState, mode: Mode) -> ConfigSources {
    if matches!(mode, Mode::Config | Mode::Init)
        || matches!(
            state.action,
            Some(CompletionAction::Default(DefaultAction::Version))
        )
        || state.action.is_some_and(CompletionAction::is_help)
    {
        return ConfigSources::default();
    }
    sources::load_config_sources(&state.config_argument)
}

/// Parses `<cursor_index> -- <words...>` into borrowed `(cursor_index, words)`, enforcing [`MAX_CLI_ARGS`] and UTF-8 validity.
fn parse_complete_invocation(raw_arguments: &[OsString]) -> Option<(usize, Vec<&str>)> {
    let [raw_cursor_index, separator, word_arguments @ ..] = raw_arguments else {
        return None;
    };
    if separator != "--" || word_arguments.is_empty() || word_arguments.len() > MAX_CLI_ARGS {
        return None;
    }
    let cursor_index: usize = raw_cursor_index.to_str()?.parse().ok()?;
    if cursor_index == 0 || cursor_index >= word_arguments.len() {
        return None;
    }
    let mut words = Vec::with_capacity(word_arguments.len());
    for raw_word in word_arguments {
        words.push(raw_word.to_str()?);
    }
    Some((cursor_index, words))
}

/// Parses a sub-action keyword for `mode` into [`CompletionAction`].
#[must_use]
fn parse_mode_subaction(mode: Mode, word: &str) -> Option<CompletionAction> {
    match mode {
        Mode::Command => CommandAction::from_str(word)
            .ok()
            .map(CompletionAction::Command),
        Mode::Config => ConfigAction::from_str(word)
            .ok()
            .map(CompletionAction::Config),
        Mode::Connect => ConnectAction::from_str(word)
            .ok()
            .map(CompletionAction::Connect),
        Mode::Default => None,
        Mode::Image => ImageAction::from_str(word)
            .ok()
            .map(CompletionAction::Image),
        Mode::Init => InitAction::from_str(word).ok().map(CompletionAction::Init),
        Mode::Logs => LogsAction::from_str(word).ok().map(CompletionAction::Logs),
        Mode::Recipe => RecipeAction::from_str(word)
            .ok()
            .map(CompletionAction::Recipe),
    }
}

/// Records the first positional word following a recognized `mode` into `state.action` (and validated `state.targets` for implicit actions).
fn record_mode_action(state: &mut CompletionState, mode: Mode, word: String) {
    if let Some(action) = parse_mode_subaction(mode, &word) {
        state.action = Some(action);
        return;
    }
    let implicit_action = match mode {
        Mode::Command => Some(CompletionAction::CommandImplicit),
        Mode::Connect => Some(CompletionAction::Connect(ConnectAction::Shell)),
        Mode::Logs => Some(CompletionAction::Logs(LogsAction::Show)),
        Mode::Recipe => Some(CompletionAction::Recipe(RecipeAction::Show)),
        Mode::Config | Mode::Default | Mode::Image | Mode::Init => None,
    };
    let Some(action) = implicit_action else {
        state.aborted = true;
        return;
    };
    if !is_valid_target_for_action(mode, action, &word) {
        state.aborted = true;
        return;
    }
    state.action = Some(action);
    state.push_target(word);
}

/// Records a resolved positional word into `state`, enforcing CLI target syntax, arity, and mixed-target restrictions.
fn record_positional(state: &mut CompletionState, word: String) {
    let Some(mode) = state.mode else {
        if let Ok(parsed_mode) = Mode::from_str(&word) {
            state.mode = Some(parsed_mode);
        } else if let Ok(default_action) = DefaultAction::from_str(&word) {
            state.mode = Some(Mode::Default);
            state.action = Some(CompletionAction::Default(default_action));
        } else {
            state.aborted = true;
        }
        return;
    };
    let Some(action) = state.action else {
        record_mode_action(state, mode, word);
        return;
    };
    if action
        .max_targets()
        .is_some_and(|limit| state.targets.len() >= limit)
        || !is_valid_target_for_action(mode, action, &word)
    {
        state.aborted = true;
        return;
    }
    if mode == Mode::Default || action == CompletionAction::Image(ImageAction::Update) {
        let is_container = word.contains('/');
        if (is_container && state.has_pod_target) || (!is_container && state.has_container_target) {
            state.aborted = true;
            return;
        }
    }
    state.push_target(word);
}

/// Scans `words[1..cursor_index]` in a single pass to populate [`CompletionState`].
fn scan_previous_words(words: &[&str], cursor_index: usize, current_word: &str) -> CompletionState {
    let mut state = CompletionState::default();
    let mut index = 1_usize;
    while index < cursor_index && !state.aborted {
        step_previous_word(words, cursor_index, current_word, &mut index, &mut state);
        index += 1;
    }
    state
}

/// Advances `index` past `:`-separated Bash timestamp tokens following `--since` or `--until`, returning `true` if the cursor lies inside the timestamp.
fn skip_colon_timestamp_tail(
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
) -> bool {
    while *index + 1 < cursor_index && words[*index + 1] == ":" {
        if *index + 2 < cursor_index {
            *index += 2;
        } else {
            return true;
        }
    }
    *index + 1 == cursor_index && current_word == ":"
}

/// Processes a glued `--flag=value` token, returning `true` when `word` matched a known value-flag prefix.
fn step_equals_flag_word(
    word: &str,
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
    state: &mut CompletionState,
) -> bool {
    if let Some(value) = word.strip_prefix("--config=") {
        state.insert_flag(FLAG_CONFIG);
        apply_config_flag_value(state, value);
        return true;
    }
    if let Some(value) = word.strip_prefix("--since=") {
        state.insert_flag(FLAG_SINCE);
        apply_log_time_flag_value(value, words, cursor_index, current_word, index, state);
        return true;
    }
    if let Some(value) = word.strip_prefix("--until=") {
        state.insert_flag(FLAG_UNTIL);
        apply_log_time_flag_value(value, words, cursor_index, current_word, index, state);
        return true;
    }
    if let Some(value) = word.strip_prefix("--tail=") {
        state.insert_flag(FLAG_TAIL);
        apply_tail_flag_value(state, value);
        return true;
    }
    false
}

/// Processes glued `--flag=value` tokens, rejects unknown leading-dash flags, or records positional words.
fn step_non_keyword_word(
    word: &str,
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
    state: &mut CompletionState,
) {
    if step_equals_flag_word(word, words, cursor_index, current_word, index, state) {
        return;
    }
    if word.starts_with('-') {
        state.aborted = true;
        return;
    }
    record_positional(state, word.to_owned());
}

/// Processes `words[*index]` while scanning `words[1..cursor_index]`.
fn step_previous_word(
    words: &[&str],
    cursor_index: usize,
    current_word: &str,
    index: &mut usize,
    state: &mut CompletionState,
) {
    let word = words[*index];
    if let Some(bit) = boolean_flag_bit(word) {
        state.insert_flag(bit);
        return;
    }
    match word {
        "--config" => {
            state.insert_flag(FLAG_CONFIG);
            if let Some(value) = validate_consumed_flag_value(words, cursor_index, index, state) {
                apply_config_flag_value(state, value);
            }
        }
        "--since" | "--until" => {
            state.insert_flag(if word == "--since" {
                FLAG_SINCE
            } else {
                FLAG_UNTIL
            });
            if let Some(value) = validate_consumed_flag_value(words, cursor_index, index, state) {
                apply_log_time_flag_value(value, words, cursor_index, current_word, index, state);
            }
        }
        "--tail" => {
            state.insert_flag(FLAG_TAIL);
            if let Some(value) = validate_consumed_flag_value(words, cursor_index, index, state) {
                apply_tail_flag_value(state, value);
            }
        }
        "@" => handle_split_at_word(words, cursor_index, current_word, index, state),
        _ => step_non_keyword_word(word, words, cursor_index, current_word, index, state),
    }
}

/// Consumes and validates a preceding value-flag argument, aborting on empty values or space-separated flag-like tokens.
fn validate_consumed_flag_value<'a>(
    words: &[&'a str],
    cursor_index: usize,
    index: &mut usize,
    state: &mut CompletionState,
) -> Option<&'a str> {
    match consume_value_flag(words, cursor_index, index) {
        ConsumedFlagValue::Pending => None,
        ConsumedFlagValue::Value {
            is_equals_split,
            value,
        } => {
            if string::is_empty_value_literal(value) || (!is_equals_split && value.starts_with('-'))
            {
                state.aborted = true;
                return None;
            }
            Some(value)
        }
    }
}

#[cfg(test)]
mod tests;
