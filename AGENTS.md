# Podoxide AI Agent Rules

> [!IMPORTANT]
> Update this file, [`ARCHITECTURE.md`](ARCHITECTURE.md), and [`PSL_SPEC.md`](PSL_SPEC.md) when layers, directories, entry points, or PSL syntax change.

## 1. Core Constraints & Workflow
- **Goal:** Manage Podman pods and containers via the deterministic `pods` CLI in pure `std` Rust using declarative `pods.conf` and `*.pod` recipes in the block-based PodScript Language (`PSL`).
- **Zero Dependencies (`P-STDLIB-ONLY`):** Use `std` only. Keep `[dependencies]` and `[dev-dependencies]` in `Cargo.toml` empty.
- **Target & Runtime:** Support Linux only (Rust 1.88+, Edition 2024, Podman 5.8.0+).
- **TDD Edit-Verify Cycle (`P-TDD-FIRST`):** Develop every feature, parser routine, domain rule, I/O adapter, and bug fix with Red-Green-Refactor TDD: confirm baseline passes -> add failing unit/integration tests first (updating tests before `src/io/psl/` on `PSL_SPEC.md` changes) -> write minimal production code -> refactor for memory, security, flatness, and clarity -> run all Section 5 verification gates.
- **Language, Tone & File Hygiene (`P-LANG-RULES`):** Write all responses, code, comments, docs, tests, skills, errors, and commits in concise, factual English (ASD-STE100 80%). Never use emojis, filler text, marketing adjectives, greetings, or Markdown horizontal rules (`---`) outside YAML frontmatter. Enforce LF (`\n`) line endings, a single trailing EOF newline, and zero trailing whitespace.
- **Version Control:** NEVER commit changes unless explicitly instructed by the user. Format release tags as `X.Y.Z` without a leading `v`.
- **Modularity, Flatness & Hygiene (`P-VERTICAL-CLARITY`, `P-FILE-SIZE`, `P-NO-NESTED-LOOPS`, `P-NO-ABBREV-VARS`, `P-FN-DOCS`, `P-NO-DEAD-CODE`, `P-NO-IGNORE`):** Split production `.rs` files by cohesive domain responsibility, never solely to reduce line count; impose no line-count caps on test files. Keep control flow flat (`<= 3` indent levels), loops `< 25` lines, dispatchers `< 40` lines, variable names unabbreviated, and production items documented with `///`. Write only directly called items, delete orphans in the same edit, avoid redundant prose across code/docs/skills, and never suppress rustc or Clippy diagnostics with `#[allow(...)]` or `#![allow(...)]` in production.

## 2. Architecture & Layer Boundaries (`P-ACYCLIC-DAG`)
Enforce strict bottom-up dependencies across four private library layers behind `pub fn execute` in `src/lib.rs` (details in [`ARCHITECTURE.md`](ARCHITECTURE.md)):
1. **`src/utilities/`:** Pure, stateless `collection`, `format`, `option`, `path`, and `string` helpers (UTF-8 clamping, control/BiDi sanitization, option splitting, identifier validation, lexical path checks). Reuse these helpers instead of duplicating logic.
2. **`src/error/`:** Typed domain error enums (`PodError` and variants) preserving causes via `Error::source` and `io::ErrorKind` (`P-ERR-PRESERVE`).
3. **`src/io/` (`P-IO-ISOLATION`, `P-PODMAN-API`):** Isolate all `std::fs`, `std::process::Command`, PSL parsing (`psl/`), host environment checks (`system/`), and structured logging (`log.rs`) here. Centralize all Podman CLI argument construction and `"podman"` invocation in `src/io/exec/podman/`.
4. **`src/core/`:** Pure, deterministic domain models, CLI parsing, offline shell completion (`completion/`), runtime context, and mode orchestration (`modes/`). Never use `println!`, `eprintln!`, `dbg!`, `io::stdout()`, or `io::stderr()` in `src/core/`; thread `&mut W` / `&mut E` writers from `src/lib.rs`.

## 3. Rust Engineering Standards
- **Mandatory Skill Activation (`rust-standards`):** Activate [`.agents/skills/rust-standards/SKILL.md`](.agents/skills/rust-standards/SKILL.md) for all `.rs` work and enforce its full rule set (7-part layout, strict ASCII imports, heap/allocation efficiency, flat loops, `#![forbid(unsafe_code)]`, panic-free checked math, typed errors, deterministic state, TOCTOU/I/O security, and Rust testing standards).
- **License Header (`P-LICENSE-HEADER`):** Start every `.rs` file with `// SPDX-License-Identifier: GPL-3.0-or-later` and `// Copyright (C) 2026 Stefan Stark` (and `#` equivalent in `.pods-completion.bash`), followed by one blank line before `//!`.
- **Import Groups & Formatting:** Library modules use `std::` then `crate::`/`self::`/`super::`; `src/main.rs` and integration tests use `std::` then `podoxide::`. Preserve `rustfmt.toml` (`edition = "2024"`, `tab_spaces = 4`, `max_width = 100`, LF, `reorder_imports = false`) and keep `podoxide.code-workspace` aligned with repository settings and `.github/workflows/verify.yml`.

## 4. PSL (`pods.conf` / `*.pod`) & CLI Safeguards
- **Normative Specification (`PSL_SPEC.md`, `P-UNIFIED-PARSER`, `P-BOUND-ALLOC`, `P-NO-QUADRATIC`):** Treat [`PSL_SPEC.md`](PSL_SPEC.md) as the Single Source of Truth for PSL grammar, error conditions, and parser bounds. Parse `pods.conf` and `*.pod` through the unified single-pass `O(N)` quote-aware (`'`, `"`) and comment-aware (`#`) scanner in `src/io/psl/` with identical post-token delimiter and block-header error kinds across bare, single-quoted, and double-quoted tokens.
- **CLI, Completion & Runtime Safeguards (`P-CLI-PURE`, `P-TRANSPORT-SECURITY`):** Enforce pure `OsStr`/`OsString` CLI parsing, offline read-only completion via `pods __complete` backing the thin `.pods-completion.bash` wrapper, zero state mutation when `--simulate` or `simulate true` is active, `runs_elevated()` (`UID 0`) confirmation safeguards, acyclic `@group` expansion, and rejection of colons (`:`) in `pods.path`/`recipes.path` that could corrupt Podman `-v host:container:opts` mount specs.

## 5. Testing, Documentation & Verification
- **Quiet Hermetic Tests (`rust-standards` Section 6 `M-*`):** Mirror production modules in unit and integration tests covering `M-EXHAUSTIVE-STATE-TESTS`, `M-FALLBACK-TESTS`, `M-EXTREME-BOUND-TESTS`, `M-DELIM-INJECT-TESTS`, `M-PATH-EDGE-TESTS`, and `M-IO-TESTS`. Reuse `src/io/system/test_support.rs` (`TestTempDir`, `BrokenPipeWriter`, `write_sample_workspace`) and `log::DebugGuard` so unit tests stay hermetic and emit zero uncaptured stdout/stderr output.
- **Documentation & Changelog Sync:** Keep `USAGE.md`, `README.md`, `PSL_SPEC.md`, `ARCHITECTURE.md`, `AGENTS.md`, `podoxide.code-workspace`, `.pods-completion.bash`, declarative CLI help (`src/core/modes/help.rs`), and root `pods.conf` / `recipe.pod` templates synchronized per **`update-documentation`**, and record user-facing or security changes in `CHANGELOG.md` per **`changelog-updater`**.
- **Verification Gates:** Run after every code modification:
  `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
