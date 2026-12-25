# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Changed

- Delegate Bash tab-completion to an offline built-in completion command in `pods` instead of parsing configuration and recipe files in shell code.
- Skip absent pods and containers during `pods reload` and `pods update` teardown, and abort before recreating resources if tearing down an existing resource fails.
- Reduce heap allocations and redundant validation passes during container creation, volume formatting, PSL scanning, and multi-target lifecycle execution.

### Fixed

- Remove duplicate simulate-mode log output during `pods init --simulate` and clean up a newly created `recipe.pod` if creating `pods.conf` fails.
- Reject trailing characters after quoted PSL tokens, empty flags in `option` directives, and mismatched single-quote escapes in `option` values with clear diagnostics.
- Respect effective simulation settings consistently during `pods update`, `pods image update`, `pods config edit`, `pods recipe edit`, and `pods connect`, and retry interrupted reads when capturing command output.
- Prevent `pods config inspect` from printing the 4096-line truncation notice when group expansion stops only due to maximum nesting depth, and detect deleted or build-script worktree changes in compile-time version metadata.

### Security

- Harden file reads against blocking special files, TTY checks against spoofed terminal state, directory listings with bounded entry caps, and subprocess capture against unbounded output.
- Block quoted flag smuggling and bundled short-flag overrides (`-tv`, `-qp`, `-qn`) in recipe `option` directives, harden `.pods-completion.bash` against shell function shadowing, `BASH_REMATCH` mutation, and `set -euo pipefail` failures, and prevent `~//` path escapes during completion.
- Pin GitHub Actions workflows to immutable commit SHAs, enforce repository and tag verification during GitHub Release publishing, and run musl test and release verification in CI.

## [1.1.0] - 2026-12-13

### Changed

- Reduce redundant Podman inspection calls during container connection checks and stale-image update detection.
- Reduce memory allocations and directory metadata lookups during status table rendering, image prune previews, recipe scanning, and command parsing.

### Fixed

- Fix diagnostic span highlighting for quoted flag assignments containing multiple `=` characters.
- Include the offending file path and report an I/O size-limit error when reading configuration or recipe files larger than 1 MiB.
- Report non-regular recipe paths consistently as errors across configuration inspection, recipe listing, and status views instead of `Not Found`.
- Point recipe validation diagnostics for unresolved command targets and invalid combined registry/image references to the offending directive line and argument.
- Suppress Bash tab-completion suggestions for mutually exclusive and mode-incompatible flag combinations, including `--config` arguments in `init` mode.
- Ignore malformed image records with empty identifiers when scanning prunable container images.

## [1.0.0] - 2026-11-26

### Added

- Add a mode-driven Linux CLI (`pods`) in pure standard Rust with 3-letter mode aliases, action-scoped flag validation, global configuration and simulation options, unified help output, and compile-time Git build version reporting.
- Add declarative PodScript Language (PSL) configuration and recipe parsing with quoted flag assignments, semantic validation, and compiler-style diagnostic messages with source context, span highlights, and help hints.
- Add host environment checks for Linux, Podman 5.8.0 or newer, and interactive root confirmation, bypassing Podman checks for offline actions and privilege prompts for read-only offline actions.
- Add deterministic pod and container lifecycle actions (`create`, `start`, `stop`, `remove`, `up`, `down`, `restart`, `reload`, and `update`) with nested `@group` expansion, automatic parent pod creation, individual `<recipe>/<container>` targeting, and `--simulate` dry-run previews.
- Add `status` reporting with aligned runtime tables for managed and unmanaged containers, `--full` target, command, and port columns, and `Not Found` or `Recipe Error` diagnostics.
- Add `init` mode to generate default rootless-friendly `pods.conf` and `recipe.pod` templates with `--simulate` support.
- Add `command` mode (`cmd`) to list and execute predefined recipe maintenance commands by name or index with TTY-aware interactive execution.
- Add `config` mode (`cfg`) to inspect settings, directory status, group hierarchies, and recipe validation summaries, display raw configuration source with line numbers, and edit configuration files.
- Add `connect` mode (`con`) to open interactive shell sessions in running managed or unmanaged containers.
- Add `image` mode (`img`) to pull deduplicated recipe images with an animated terminal progress spinner, detect stale running containers, print grouped update summaries, and preview or prune dangling and unused images.
- Add `logs` mode (`log`) to view or follow pod and container logs with `--since`, `--until`, `--tail` (including `all`), `--timestamps`, and `NO_COLOR`-aware color output.
- Add `recipe` mode (`rec`) to list configured and unreferenced recipes, validate individual recipes, display source with line numbers, and edit recipe files.
- Add dynamic Bash tab-completion for modes, actions, action-scoped flags, `.conf` paths, groups, recipes, container targets, and recipe maintenance commands.
- Add automated Linux CI checks and attested GitHub Release publishing with static binaries and SHA-256 checksums.

### Security

- Enforce direct process execution without shell interpolation and pure-Bash filename completion without `compgen` command-execution risk.
- Harden editor, port publishing, registry, image, option, identifier, command quoting, and host path validation against flag injection, option smuggling, and path traversal.
- Enforce bounded non-blocking file reads, bounded symlink resolution, symlink-safe exclusive template creation, pre-scan PSL resource limits, JSON-encoded container status parsing, and control/BiDi character sanitization across diagnostics, tables, and logs.
