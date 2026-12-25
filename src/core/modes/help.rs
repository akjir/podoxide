// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Declarative CLI help definitions and renderer for all eight Podoxide modes.

use std::io::Write;
use std::iter;

use crate::core::constants::{APP_NAME, APP_VERSION};
use crate::core::context::Mode;
use crate::error::PodError;
use crate::io::exec::command::ExecOutcome;
use crate::io::log;
use crate::utilities::{format, string};

/// Declarative help specification for `pods command`.
const COMMAND_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "execute a command defined in a recipe (default when COMMAND is provided)",
                    label: "exec",
                },
                HELP_ENTRY,
                HelpEntry {
                    description: "list all valid commands for a recipe (default when RECIPE is provided)",
                    label: "list",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: COMMON_OPTIONS,
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[HelpEntry {
                description: "name of the recipe",
                label: "*",
            }],
            heading: "RECIPE",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "command by name defined in recipe to execute",
                    label: "*",
                },
                HelpEntry {
                    description: "command by numeric index defined in recipe to execute",
                    label: "<number>",
                },
            ],
            heading: "COMMAND|INDEX",
            intro: None,
        },
    ],
    summary: "Execute or list predefined commands declared in a recipe.",
    title: Some("Command Mode"),
    usage: "pods command [OPTIONS] [ACTION] [RECIPE] [COMMAND|INDEX]",
};

/// Shared option list (`--config=NAME`, `--debug`, `--simulate`) used by `command`, `config`, and `connect`.
const COMMON_OPTIONS: &[HelpEntry] = &[OPT_CONFIG, OPT_DEBUG, OPT_SIMULATE];

/// Declarative help specification for `pods config`.
const CONFIG_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "open the configuration file in the configured editor",
                    label: "edit",
                },
                HELP_ENTRY,
                HelpEntry {
                    description: "validate and display settings, directories, and groups (default)",
                    label: "inspect",
                },
                HelpEntry {
                    description: "display the raw configuration file with line numbers",
                    label: "show",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: COMMON_OPTIONS,
            heading: "OPTIONS",
            intro: None,
        },
    ],
    summary: "Inspect, display, and edit the active configuration file.",
    title: Some("Config Mode"),
    usage: "pods config [OPTIONS] [ACTION]",
};

/// Declarative help specification for `pods connect`.
const CONNECT_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HELP_ENTRY,
                HelpEntry {
                    description: "open an interactive shell (default when TARGET is provided)",
                    label: "shell",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: COMMON_OPTIONS,
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: TARGET_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "connect to the container (if the recipe has exactly 1 container)",
                    label: "<recipe>",
                },
                HelpEntry {
                    description: "connect to a specific container (index, relative, absolute)",
                    label: "<recipe>/<container>",
                },
                HelpEntry {
                    description: "connect directly to an absolute container name",
                    label: "<absolute_name>",
                },
            ],
            heading: "TARGET",
            intro: None,
        },
    ],
    summary: "Connect to a running container with an interactive shell.",
    title: Some("Connect Mode"),
    usage: "pods connect [OPTIONS] [ACTION] [TARGET]",
};

/// Declarative help specification for default mode (`pods help`).
const DEFAULT_SCREEN: HelpScreen = HelpScreen {
    footer: Some("For more: pods [MODE] help"),
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "default mode",
                    label: "*",
                },
                HelpEntry {
                    description: "execute a command defined in a recipe",
                    label: "command (cmd)",
                },
                HelpEntry {
                    description: "manage and inspect configuration",
                    label: "config (cfg)",
                },
                HelpEntry {
                    description: "connect to a running container with an interactive shell",
                    label: "connect (con)",
                },
                HelpEntry {
                    description: "pull recipe images and prune unused container images",
                    label: "image (img)",
                },
                HelpEntry {
                    description: "initialize default configuration and recipe",
                    label: "init",
                },
                HelpEntry {
                    description: "show or follow logs for a pod or container",
                    label: "logs (log)",
                },
                HelpEntry {
                    description: "inspect and edit recipes",
                    label: "recipe (rec)",
                },
            ],
            heading: "MODES",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "create a new pod without starting it",
                    label: "create",
                },
                HelpEntry {
                    description: "stop and remove a running pod",
                    label: "down",
                },
                HELP_ENTRY,
                HelpEntry {
                    description: "remove and recreate a pod",
                    label: "reload",
                },
                HelpEntry {
                    description: "remove a pod",
                    label: "remove",
                },
                HelpEntry {
                    description: "stop and start an existing pod",
                    label: "restart",
                },
                HelpEntry {
                    description: "start an existing stopped pod",
                    label: "start",
                },
                HelpEntry {
                    description: "display status of pods and containers",
                    label: "status",
                },
                HelpEntry {
                    description: "stop a running pod",
                    label: "stop",
                },
                HelpEntry {
                    description: "create and start a new pod",
                    label: "up",
                },
                HelpEntry {
                    description: "pull latest images and reload pods or containers when updated",
                    label: "update",
                },
                HelpEntry {
                    description: "display version information and exit",
                    label: "version",
                },
            ],
            heading: "ACTIONS",
            intro: Some("Valid in default mode only:"),
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "include all unmanaged podman containers (status only; invalid with targets)",
                    label: "--all",
                },
                OPT_CONFIG,
                OPT_DEBUG,
                HelpEntry {
                    description: "display extended container information (status only)",
                    label: "--full",
                },
                OPT_SIMULATE,
            ],
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[HelpEntry {
                description: "names of recipes, @groups, or <recipe>/<container> targets",
                label: "*",
            }],
            heading: "TARGETS",
            intro: None,
        },
    ],
    summary: "Manage Podman pods and containers with declarative PSL recipes.",
    title: None,
    usage: "pods [MODE] [OPTIONS] ACTION [TARGETS]",
};

/// Initial byte capacity reserved when formatting a single mode help screen.
const HELP_BUFFER_CAPACITY: usize = 1024;
/// Shared `help` action entry present across all eight CLI modes.
const HELP_ENTRY: HelpEntry = HelpEntry {
    description: "display this help and exit",
    label: "help",
};

/// Declarative help specification for `pods image`.
const IMAGE_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HELP_ENTRY,
                HelpEntry {
                    description: "prune dangling or all unused images",
                    label: "prune",
                },
                HelpEntry {
                    description: "pull latest images for recipes, @groups, or containers without reloading",
                    label: "update",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "prune all unused images, not just dangling ones (prune only)",
                    label: "--all",
                },
                OPT_CONFIG,
                OPT_DEBUG,
                HelpEntry {
                    description: "skip confirmation prompt (prune only; invalid with --preview)",
                    label: "--force",
                },
                HelpEntry {
                    description: "preview images and space that would be deleted (prune only; invalid with --force)",
                    label: "--preview",
                },
                OPT_SIMULATE,
            ],
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[HelpEntry {
                description: "names of recipes, @groups, or <recipe>/<container> targets (update only)",
                label: "*",
            }],
            heading: "TARGETS",
            intro: None,
        },
    ],
    summary: "Pull recipe images and prune dangling or unused container images.",
    title: Some("Image Mode"),
    usage: "pods image [OPTIONS] [ACTION] [TARGETS]",
};

/// Declarative help specification for `pods init`.
const INIT_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "initialize default configuration and recipe (default)",
                    label: "create",
                },
                HELP_ENTRY,
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                OPT_DEBUG,
                HelpEntry {
                    description: "preview template creation without writing files",
                    label: "--simulate",
                },
            ],
            heading: "OPTIONS",
            intro: None,
        },
    ],
    summary: "Initialize the current workspace with default configuration and recipe templates.",
    title: Some("Init Mode"),
    usage: "pods init [OPTIONS] [ACTION]",
};

/// Declarative help specification for `pods logs`.
const LOGS_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "fetch and follow logs",
                    label: "follow",
                },
                HELP_ENTRY,
                HelpEntry {
                    description: "fetch and display logs, then exit (default when TARGET is provided)",
                    label: "show",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                OPT_CONFIG,
                OPT_DEBUG,
                OPT_SIMULATE,
                HelpEntry {
                    description: "show logs since timestamp (show/follow only)",
                    label: "--since=<time>",
                },
                HelpEntry {
                    description: "output the specified number of lines at the end (show/follow only)",
                    label: "--tail=<n>",
                },
                HelpEntry {
                    description: "show timestamps in the log output (show/follow only)",
                    label: "--timestamps",
                },
                HelpEntry {
                    description: "show logs until timestamp (show/follow only)",
                    label: "--until=<time>",
                },
            ],
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: TARGET_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "show logs for all containers in the recipe's pod",
                    label: "<recipe>",
                },
                HelpEntry {
                    description: "filter logs to a specific container (index, relative, absolute)",
                    label: "<recipe>/<container>",
                },
            ],
            heading: "TARGET",
            intro: None,
        },
    ],
    summary: "Show or follow logs for a recipe's pod or container.",
    title: Some("Logs Mode"),
    usage: "pods logs [OPTIONS] [ACTION] [TARGET]",
};

/// Shared `--config=NAME` option entry.
const OPT_CONFIG: HelpEntry = HelpEntry {
    description: "use config with given name or path",
    label: "--config=NAME",
};
/// Shared `--debug` option entry.
const OPT_DEBUG: HelpEntry = HelpEntry {
    description: "enable debug output",
    label: "--debug",
};
/// Shared `--simulate` option entry for Podman and editor command execution modes.
const OPT_SIMULATE: HelpEntry = HelpEntry {
    description: "preview generated commands without executing them",
    label: "--simulate",
};

/// Declarative help specification for `pods recipe`.
const RECIPE_SCREEN: HelpScreen = HelpScreen {
    footer: None,
    sections: &[
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "open a recipe file in the configured editor",
                    label: "edit",
                },
                HELP_ENTRY,
                HelpEntry {
                    description: "validate a recipe file and report diagnostics",
                    label: "inspect",
                },
                HelpEntry {
                    description: "list configured recipes and status (default)",
                    label: "list",
                },
                HelpEntry {
                    description: "display a recipe file with line numbers (default when NAME is provided)",
                    label: "show",
                },
            ],
            heading: "ACTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[
                HelpEntry {
                    description: "include unconfigured recipes found on disk (list only)",
                    label: "--all",
                },
                OPT_CONFIG,
                OPT_DEBUG,
                OPT_SIMULATE,
            ],
            heading: "OPTIONS",
            intro: None,
        },
        HelpSection {
            column_width: STANDARD_COLUMN_WIDTH,
            entries: &[HelpEntry {
                description: "name of the recipe",
                label: "*",
            }],
            heading: "NAME",
            intro: None,
        },
    ],
    summary: "List, inspect, display, and edit recipe files.",
    title: Some("Recipe Mode"),
    usage: "pods recipe [OPTIONS] [ACTION] [NAME]",
};

/// Label column width for standard action, mode, option, and argument entries.
const STANDARD_COLUMN_WIDTH: usize = 19;
/// Label column width for `connect` and `logs` `TARGET:` entries (`<recipe>/<container>`).
const TARGET_COLUMN_WIDTH: usize = 21;

/// Single label-and-description row in a CLI help section.
struct HelpEntry {
    description: &'static str,
    label: &'static str,
}

/// Complete declarative specification for one CLI mode help screen.
struct HelpScreen {
    footer: Option<&'static str>,
    sections: &'static [HelpSection],
    summary: &'static str,
    title: Option<&'static str>,
    usage: &'static str,
}

/// Named section (`MODES`, `ACTIONS`, `OPTIONS`, `TARGET`, etc.) inside a help screen.
struct HelpSection {
    column_width: usize,
    entries: &'static [HelpEntry],
    heading: &'static str,
    intro: Option<&'static str>,
}

/// Writes the help screen for `mode` to `stdout` and returns [`ExecOutcome::Succeeded`].
///
/// # Errors
///
/// Always returns `Ok(ExecOutcome::Succeeded)`, gracefully ignoring broken-pipe write errors.
pub(crate) fn handle<W: Write>(mode: Mode, stdout: &mut W) -> Result<ExecOutcome, PodError> {
    write_help(mode, stdout);
    Ok(ExecOutcome::Succeeded)
}

/// Renders the help screen for `mode` into a single buffered write to `writer`.
pub(crate) fn write_help<W: Write>(mode: Mode, writer: &mut W) {
    let screen = screen_for_mode(mode);
    let mut output = String::with_capacity(HELP_BUFFER_CAPACITY);
    let header = format::format_version_header(APP_NAME, APP_VERSION, screen.title);
    string::push_sanitized_str(&mut output, &header, log::MAX_LOG_MESSAGE_BYTES);
    output.push_str("\n\n");
    output.push_str(screen.summary);
    output.push('\n');
    if let Some(alias) = mode.alias() {
        output.push_str("Alias: ");
        output.push_str(alias);
        output.push('\n');
    }
    output.push_str("Usage: ");
    output.push_str(screen.usage);
    output.push('\n');

    for section in screen.sections {
        append_section(&mut output, section);
    }

    if let Some(footer) = screen.footer {
        output.push('\n');
        output.push_str(footer);
        output.push('\n');
    }
    let _ = writer.write_all(output.as_bytes());
}

/// Appends one formatted [`HelpSection`] into `output`.
fn append_section(output: &mut String, section: &HelpSection) {
    output.push('\n');
    if let Some(intro) = section.intro {
        output.push_str(intro);
        output.push_str("\n\n");
    }
    output.push_str(section.heading);
    output.push_str(":\n");
    for entry in section.entries {
        output.push_str("  ");
        output.push_str(entry.label);
        let padding = section
            .column_width
            .saturating_sub(entry.label.len())
            .max(1);
        output.extend(iter::repeat_n(' ', padding));
        output.push_str(entry.description);
        output.push('\n');
    }
}

/// Resolves the static [`HelpScreen`] table entry for `mode` in O(1) time.
#[inline]
#[must_use]
const fn screen_for_mode(mode: Mode) -> &'static HelpScreen {
    match mode {
        Mode::Command => &COMMAND_SCREEN,
        Mode::Config => &CONFIG_SCREEN,
        Mode::Connect => &CONNECT_SCREEN,
        Mode::Default => &DEFAULT_SCREEN,
        Mode::Image => &IMAGE_SCREEN,
        Mode::Init => &INIT_SCREEN,
        Mode::Logs => &LOGS_SCREEN,
        Mode::Recipe => &RECIPE_SCREEN,
    }
}

#[cfg(test)]
mod tests {
    use crate::core::constants::{APP_NAME, APP_VERSION};
    use crate::core::context::{
        CommandAction, ConfigAction, ConnectAction, DefaultAction, ImageAction, InitAction,
        LogsAction, Mode, RecipeAction,
    };
    use crate::utilities::format;
    use super::{screen_for_mode, write_help};

    fn render(mode: Mode) -> String {
        let mut buffer = Vec::new();
        write_help(mode, &mut buffer);
        String::from_utf8(buffer).unwrap()
    }

    #[test]
    fn all_eight_help_screens_follow_consistent_layout_and_exact_metadata() {
        let specs = [
            (Mode::Default, None, None),
            (Mode::Command, Some("Command Mode"), Some("cmd")),
            (Mode::Config, Some("Config Mode"), Some("cfg")),
            (Mode::Connect, Some("Connect Mode"), Some("con")),
            (Mode::Image, Some("Image Mode"), Some("img")),
            (Mode::Init, Some("Init Mode"), None),
            (Mode::Logs, Some("Logs Mode"), Some("log")),
            (Mode::Recipe, Some("Recipe Mode"), Some("rec")),
        ];

        for (mode, expected_title, expected_alias) in specs {
            let output = render(mode);
            let expected_header =
                format::format_version_header(APP_NAME, APP_VERSION, expected_title);
            assert!(
                output.starts_with(&format!("{expected_header}\n\n")),
                "{mode} help missing expected header"
            );
            if let Some(alias) = expected_alias {
                assert!(
                    output.contains(&format!("Alias: {alias}\n")),
                    "{mode} help missing Alias: {alias}"
                );
            } else {
                assert!(
                    !output.contains("Alias:"),
                    "{mode} help must not declare Alias:"
                );
            }
            assert!(
                output.contains("Usage: pods "),
                "{mode} help missing Usage: line"
            );
            assert!(
                output.contains("  help               display this help and exit\n"),
                "{mode} help missing standardized help wording"
            );
            let actions_pos = output.find("ACTIONS:\n").expect("ACTIONS section");
            let options_pos = output.find("OPTIONS:\n").expect("OPTIONS section");
            assert!(
                actions_pos < options_pos,
                "{mode} help must place ACTIONS: before OPTIONS:"
            );
            assert!(
                !output.lines().any(|line| line.ends_with(' ')),
                "{mode} help must not contain trailing spaces"
            );
        }
    }

    #[test]
    fn help_screens_match_all_cli_modes_and_actions() {
        let default_output = render(Mode::Default);
        for mode in [
            Mode::Command,
            Mode::Config,
            Mode::Connect,
            Mode::Image,
            Mode::Init,
            Mode::Logs,
            Mode::Recipe,
        ] {
            assert!(
                default_output.contains(&format!("  {mode}")),
                "default help MODES section missing {mode}"
            );
        }
        assert!(default_output.contains("Valid in default mode only:\n\nACTIONS:\n"));
        assert!(default_output.ends_with("\nFor more: pods [MODE] help\n"));

        let action_checks: &[(Mode, &[String])] = &[
            (
                Mode::Command,
                &[
                    CommandAction::Exec.to_string(),
                    CommandAction::Help.to_string(),
                    CommandAction::List.to_string(),
                ],
            ),
            (
                Mode::Config,
                &[
                    ConfigAction::Edit.to_string(),
                    ConfigAction::Help.to_string(),
                    ConfigAction::Inspect.to_string(),
                    ConfigAction::Show.to_string(),
                ],
            ),
            (
                Mode::Connect,
                &[
                    ConnectAction::Help.to_string(),
                    ConnectAction::Shell.to_string(),
                ],
            ),
            (
                Mode::Default,
                &[
                    DefaultAction::Create.to_string(),
                    DefaultAction::Down.to_string(),
                    DefaultAction::Help.to_string(),
                    DefaultAction::Reload.to_string(),
                    DefaultAction::Remove.to_string(),
                    DefaultAction::Restart.to_string(),
                    DefaultAction::Start.to_string(),
                    DefaultAction::Status.to_string(),
                    DefaultAction::Stop.to_string(),
                    DefaultAction::Up.to_string(),
                    DefaultAction::Update.to_string(),
                    DefaultAction::Version.to_string(),
                ],
            ),
            (
                Mode::Image,
                &[
                    ImageAction::Help.to_string(),
                    ImageAction::Prune.to_string(),
                    ImageAction::Update.to_string(),
                ],
            ),
            (
                Mode::Init,
                &[InitAction::Create.to_string(), InitAction::Help.to_string()],
            ),
            (
                Mode::Logs,
                &[
                    LogsAction::Follow.to_string(),
                    LogsAction::Help.to_string(),
                    LogsAction::Show.to_string(),
                ],
            ),
            (
                Mode::Recipe,
                &[
                    RecipeAction::Edit.to_string(),
                    RecipeAction::Help.to_string(),
                    RecipeAction::Inspect.to_string(),
                    RecipeAction::List.to_string(),
                    RecipeAction::Show.to_string(),
                ],
            ),
        ];

        for &(mode, actions) in action_checks {
            let screen = screen_for_mode(mode);
            let actions_section = screen
                .sections
                .iter()
                .find(|section| section.heading == "ACTIONS")
                .expect("ACTIONS section");
            let labels: Vec<&str> = actions_section
                .entries
                .iter()
                .map(|entry| entry.label)
                .collect();
            let expected: Vec<&str> = actions.iter().map(String::as_str).collect();
            assert_eq!(
                labels, expected,
                "{mode} help ACTIONS labels must exactly match CLI action enum"
            );
        }

        let init_output = render(Mode::Init);
        assert!(!init_output.contains("--config"));
        assert!(init_output.contains("preview template creation without writing files\n"));

        let connect_output = render(Mode::Connect);
        assert!(connect_output.contains(
            "  <recipe>/<container> connect to a specific container (index, relative, absolute)\n"
        ));

        let logs_output = render(Mode::Logs);
        assert!(logs_output.contains(
            "  <recipe>/<container> filter logs to a specific container (index, relative, absolute)\n"
        ));
    }
}
