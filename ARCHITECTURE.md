# Podoxide Architecture and File Structure

This document defines the module hierarchy, layer boundaries, and execution flow for Podoxide (`pods`).

> [!IMPORTANT]
> Update this document and [`AGENTS.md`](AGENTS.md) whenever layers, directories, or entry points change.

## Architectural Layers

Podoxide enforces a strict 4-layer bottom-up acyclic dependency graph (`P-ACYCLIC-DAG`) behind a private library boundary (`src/lib.rs` exports only `pub fn execute`):

| Layer | Path | Allowed Internal Dependencies | Responsibility |
| :--- | :--- | :--- | :--- |
| **1. Utilities** | `src/utilities/` | None | Pure, stateless helpers (`collection`, `format`, `option`, `path`, `string`) with zero I/O or domain imports. |
| **2. Errors** | `src/error/` | `utilities` | Typed domain errors (`PodError`, `CliError`, `ConfigError`, `PslError`, `RecipeError`, `SystemError`) and compiler-style diagnostics (`diagnostic`, `span`). |
| **3. I/O & System** | `src/io/` | `utilities`, `error` | All `std::fs`, `std::process::Command`, `podman` CLI execution, PSL parsing, structured logging (`log.rs`), and test fixtures (`system/test_support.rs`). |
| **4. Core Domain** | `src/core/` | `utilities`, `error`, `io` | Pure domain models, CLI parsing, offline shell completion, configuration/recipe loading, lifecycle orchestration, and mode dispatch. |

> [!NOTE]
> Only `src/io/` may call `std::fs` or `std::process::Command` (`P-IO-ISOLATION`), and only `src/io/exec/podman/` may build Podman arguments or invoke `"podman"` (`P-PODMAN-API`). All `src/core/` handlers receive explicit `stdout` and `stderr` writers from `src/lib.rs`.

## Directory Responsibilities

### Root Files, Build Scripts & CI

| Path | Responsibility |
| :--- | :--- |
| `Cargo.toml`, `clippy.toml`, `rustfmt.toml`, `podoxide.code-workspace` | Zero-dependency crate config (`MSRV 1.88`, Edition 2024), linter/formatting rules, and workspace tasks. |
| `build.rs`, `build_metadata.rs` | Compile-time Git version metadata and Cargo rerun directive generation. |
| `.github/workflows/{ci,verify,release}.yml` | Reusable pinned-SHA Linux CI (glibc + musl + MSRV 1.88) and attested static musl release publishing. |
| `pods.conf`, `recipe.pod` | Root configuration and recipe templates embedded by `pods init`. |
| `.pods-completion.bash` | Thin Bash completion wrapper delegating offline candidate generation to `pods __complete`. |
| `README.md`, `USAGE.md`, `PSL_SPEC.md`, `CHANGELOG.md` | Project entry point, CLI/schema reference, normative PSL specification, and release history. |

### Crate Entry Points & Layers (`src/`)

| Path | Responsibility |
| :--- | :--- |
| `src/main.rs` | Binary entry point delegating `std::env::args_os().skip(1)` to `podoxide::execute`. |
| `src/lib.rs` | Private crate root (`#![forbid(unsafe_code)]`); intercepts `__complete` or runs the CLI pipeline with locked `stdout`/`stderr` streams. |
| `src/utilities/` | `collection.rs` (bounded capacity), `format.rs` (columns, bytes, shell quoting, headers), `option.rs` (option tokenization/validation), `path.rs` (lexical path checks), `string.rs` (UTF-8 clamping, control/BiDi sanitization, identifiers, PSL unescaping). |
| `src/error/` | `mod.rs` (`PodError`, `SystemError`), `cli.rs`, `config.rs`, `psl.rs`, `recipe.rs`, `diagnostic.rs` (sanitized rendering and carets), `span.rs` (quote-aware span resolution). |
| `src/io/log.rs` | Sanitized, length-bounded structured output (`write_*`), numbered-line printing, and thread-local debug state. |
| `src/io/exec/` | Bounded child-process runner (`command.rs`), TTY spinner (`spinner.rs`), and centralized Podman API (`podman/{mod,lifecycle,query,runtime}.rs`). |
| `src/io/psl/` | Unified single-pass O(N) PSL scanner (`scanner.rs`), bounded recursive-descent parser (`parser.rs`), and borrowed AST (`ast.rs`). |
| `src/io/system/` | Linux OS, `/proc/self/status` root checks, TTY-aware confirmation prompts (`env.rs`), hardened `O_NONBLOCK`/`O_NOFOLLOW`/`O_EXCL` filesystem I/O (`fs.rs`), bounded symlink resolution (`path_resolve.rs`), and `#[cfg(test)]` fixtures (`test_support.rs`). |
| `src/core/constants.rs` | Application name and compile-time Git version string (`APP_NAME`, `APP_VERSION`). |
| `src/core/context/` | Runtime `Context`, bitmask-backed `Flags`, `Mode`, `ModeAction`, and all 8 typed action enums. |
| `src/core/cli/` | Pure `OsString` flag scanning (`flags.rs`) and mode/action/target positional resolution (`positionals.rs`). |
| `src/core/completion/` | Offline read-only `pods __complete` candidate engine (`mod.rs`) and bounded PSL/filesystem sources (`sources.rs`). |
| `src/core/config/` | `Config` model, `pods.conf` AST parser (`parser.rs`), `.conf` path/editor validation (`path.rs`), and acyclic `@group` expansion (`targets.rs`). |
| `src/core/update/` | Shared `PullCache`, `UpdateSummary` aggregation/rendering (`summary.rs`), and `IndentedWriter` (`writer.rs`). |
| `src/core/pod/` | `Pod` and `PodCommand` models, `PodCreationState`, single-pod Podman lifecycle methods (`mod.rs`), and pod/publish validation (`validation.rs`). |
| `src/core/container/` | `Container` and `VolumeMount` models, lifecycle orchestration (`lifecycle.rs`), cached pulls/stale detection (`update.rs`), validation (`validation.rs`), and mount formatting (`volume.rs`). |
| `src/core/recipe/` | `Recipe` model, PSL directive/block parsing (`directives.rs`, `parser.rs`), container resolution (`resolve.rs`), execute tokenization (`tokenizer.rs`), semantic validation (`validation.rs`), and pod-level lifecycle/update orchestration (`lifecycle.rs`, `update.rs`). |
| `src/core/modes/` | O(1) mode dispatcher (`mod.rs`), declarative help renderer (`help.rs`), shared target/lifecycle helpers (`targets.rs`), shared update runner (`update_runner.rs`), and mode handlers under `command/`, `config/`, `connect/`, `default/` (with `lifecycle.rs` and `status/`), `image/`, `init/`, `logs/` (with `runner.rs`), and `recipe/`. |

### Integration Tests (`tests/`)

| Path | Responsibility |
| :--- | :--- |
| `tests/common/mod.rs` | Isolated `TestWorkspace` with RAII cleanup, mock `podman` shim, and `CliOutput` capture. |
| `tests/build_script.rs` | Compile-time version formatting, Git metadata validation, and Cargo rerun directives. |
| `tests/cli_matrix.rs` | Config bypass/error matrices, simulate overrides, argument validation, and Podman version checks. |
| `tests/cli_runtime.rs` | Live `status`, `connect`, `image prune`, `logs`, offline bypasses, editor exits, and stale-image updates. |
| `tests/cli_workflows.rs` | Symlink CWD handling, `--config` debug logging, exit propagation, live `update`, `reload`, and `prune` flows. |
| `tests/completion.rs` | End-to-end Bash subshell tests (`set -eu`) for `.pods-completion.bash` + `pods __complete`. |

## Execution Flow

1. **Entry (`src/main.rs` -> `src/lib.rs`):** Locks `stdout` and `stderr` once; intercepts `__complete` for offline Bash completion or runs the CLI pipeline and maps `Result<ExecOutcome, PodError>` to `ExitCode`.
2. **CLI Parsing (`src/core/cli/`):** Parses raw `OsString` arguments into `Context` (`src/core/context/`), validating flags and resolving `ModeAction` and positional targets.
3. **Environment Verification (`src/io/system/env.rs`, `src/io/exec/podman/`):** Lazily verifies Linux OS, Podman `5.8.0+` when `context.requires_podman()`, and elevated-execution confirmation when running as `root` and `context.requires_elevation_confirmation()`.
4. **Configuration Loading (`src/io/psl/`, `src/core/config/`):** Loads and validates `pods.conf` unless bypassed (`help`, `version`, `init`, `config show`, or parameterless `command`/`connect`/`image`/`logs` calls).
5. **Mode Dispatch (`src/core/modes/mod.rs`):** Routes `Context`, `ModeAction`, `stdout`, and `stderr` to the active mode handler in O(1) time.
6. **Recipe Execution (`src/core/recipe/`, `src/core/pod/`, `src/core/container/`, `src/io/exec/`):** Expands `@group` targets, validates `.pod` recipes upfront, and executes or simulates direct `podman` commands.
