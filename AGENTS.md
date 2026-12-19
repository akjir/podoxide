# Podoxide AI Agent Rules

> [!IMPORTANT]
> Update this file, [`ARCHITECTURE.md`](ARCHITECTURE.md), and [`PSL_SPEC.md`](PSL_SPEC.md) when the architecture, module structure, file names, or PSL syntax change.

## 1. Core Constraints, Principles & Workflow
- **Goal:** Manage Podman pods and containers via the deterministic `pods` CLI in pure `std` Rust using declarative `pods.conf` and `*.pod` recipes in the block-based PodScript Language (`PSL`).
- **Zero Dependencies (`P-STDLIB-ONLY`):** Use `std` only. Keep `[dependencies]` and `[dev-dependencies]` in `Cargo.toml` empty.
- **Target & Runtime:** Support Linux only (Rust 1.88+, Edition 2024, Podman 5.8.0+).
- **TDD (`P-TDD-FIRST`):** Develop every feature, parser routine, domain rule, I/O adapter, and bug fix with Red-Green-Refactor TDD (failing tests first -> minimal production code -> refactor with all gates green).
- **Language, Tone & File Hygiene (`P-LANG-RULES`):** Write all responses, code, comments, docs, tests, skills, errors, and commits in concise, factual English (ASD-STE100 80%). Never use emojis, filler text, marketing adjectives, greetings, or Markdown horizontal rules (`---`) outside YAML frontmatter. Enforce LF (`\n`) line endings, a single trailing EOF newline, and zero trailing whitespace.
- **Version Control:** NEVER commit changes unless explicitly instructed by the user. Format release tags as `X.Y.Z` without a leading `v`.
- **Responsibility-Based Modularity & Flatness (`P-VERTICAL-CLARITY`, `P-FILE-SIZE`, `P-NO-NESTED-LOOPS`, `P-NO-ABBREV-VARS`, `P-FN-DOCS`):** Split production `.rs` files strictly by cohesive domain responsibility rather than line count; never refactor, compress, or split existing production or test files solely to reduce line count, and enforce no line-count caps on test files. Keep control flow flat (`<= 3` indent levels), avoid nested/deep loops (`< 25` lines), keep dispatchers `< 40` lines, prioritize memory and heap allocation efficiency, never abbreviate variable names, and document every production item with `///`.
- **Token Efficiency, Zero Dead Code & No Ignores (`P-NO-DEAD-CODE`, `P-NO-IGNORE`):** Avoid redundancy across code, docs, rules, and skills; preserve all business logic, signatures, error types, and test semantics during refactors. Write ONLY directly called items and delete orphans in the same edit (minimal active `Ok(())` or `Default` stubs wired into the call graph are permitted). Never suppress rustc or Clippy diagnostics with `#[allow(...)]` or `#![allow(...)]` in production; fix the root cause (keep only crate lint config in `Cargo.toml`).

## 2. Architecture & Layer Boundaries
Enforce strict bottom-up module dependencies with zero circular imports (`P-ACYCLIC-DAG`; full details in [`ARCHITECTURE.md`](ARCHITECTURE.md)):
- **`src/error/`:** Typed domain error enums (such as `PodError`) preserving causes via `Error::source` and `io::ErrorKind` (`P-ERR-PRESERVE`).
- **`src/utilities/`:** Pure, stateless `collection`, `format`, `path`, and `string` helpers (UTF-8 clamping, control/BiDi sanitization, identifier validation, path checks). Reuse these helpers instead of duplicating logic.
- **`src/io/` (`P-IO-ISOLATION`, `P-PODMAN-API`):** Isolate all `std::fs` and `std::process::Command` calls to `src/io/` (`src/io/exec/`, `src/io/psl/`, `src/io/system/`). Centralize all Podman CLI argument construction and `"podman"` invocation in `src/io/exec/podman/`; no other module may build Podman arguments or invoke `"podman"` directly.
- **`src/core/`:** Pure, deterministic domain models, CLI argument parsing, runtime context, logging, and mode orchestration (`src/core/modes/`). Never use `println!`, `eprintln!`, or `dbg!` in core library logic; route output to `stderr` or structured buffers.

## 3. Rust Engineering Standards (Skill Delegation)
- **Mandatory Skill Activation (`rust-standards`):** All work writing, editing, refactoring, optimizing, auditing, or testing Rust (`.rs`) code MUST activate [`.agents/skills/rust-standards/SKILL.md`](.agents/skills/rust-standards/SKILL.md) and enforce its full rule set (7-part layout and strict ASCII imports, heap/allocation minimization and memory/performance rules, zero deep/nested loops, `#![forbid(unsafe_code)]`, panic-free checked math, typed errors, deterministic state, TOCTOU/I/O security, and Rust testing standards).
- **Podoxide-Specific Rust Rules:**
  - **License Header (`P-LICENSE-HEADER`):** Place the 2-line SPDX header (`// SPDX-License-Identifier: GPL-3.0-or-later` and `// Copyright (C) 2026 Stefan Stark`) at the top of every `.rs` file (and `#` equivalent in `.pods-completion.bash`), followed by one blank line before `//!` module docs.
  - **Zero-Dependency Imports (`P-STDLIB-ONLY`):** Keep `[dependencies]` and `[dev-dependencies]` empty (`std`-only). Library modules use two import groups (`std::`, then `crate::`/`self::`/`super::`); `src/main.rs` and integration tests use `std::` then `podoxide::`.
  - **Formatting & Workspace Config:** Preserve `rustfmt.toml` (`edition = "2024"`, `tab_spaces = 4`, `max_width = 100`, Unix LF, `reorder_imports = false`) and keep `podoxide.code-workspace` aligned with repository formatting, `rust-analyzer`, Cargo target, task, launch, file association, and exclusion settings.

## 4. PSL (`pods.conf` / `*.pod`) & CLI Safeguards
- **Normative Specification & Spec-Driven TDD:** Treat [`PSL_SPEC.md`](PSL_SPEC.md) as the normative Single Source of Truth for PSL grammar, error conditions, and parser bounds (`P-BOUND-ALLOC`). On `PSL_SPEC.md` changes, follow Spec-Driven TDD: update unit/integration tests FIRST, verify failure via `cargo test`, and update `src/io/psl/` SECOND.
- **Unified Scanner Parity (`P-UNIFIED-PARSER`, `P-NO-QUADRATIC`):** Parse `pods.conf` and `*.pod` through the unified single-pass `O(N)` quote-aware (`'`, `"`) and comment-aware (`#`) state-machine scanner in `src/io/psl/` with identical post-token delimiter and block-header error kinds across bare, single-quoted, and double-quoted tokens.
- **CLI & Runtime Safeguards (`P-CLI-PURE`, `P-TRANSPORT-SECURITY`):** Enforce pure `OsStr`/`OsString` CLI parsing, guarantee zero state mutation when `--simulate` or `simulate = true` is active, enforce `runs_elevated()` (`UID 0`) confirmation safeguards, reject cyclic `@group` references, and reject colons (`:`) in `pods.path`/`recipes.path` that could corrupt Podman `-v host:container:opts` mount specs.

## 5. Testing, Documentation & Verification
- **Testing (alongside `rust-standards` Section 6 `M-*` rules):** Mirror production modules in unit and integration tests covering `M-EXHAUSTIVE-STATE-TESTS`, `M-FALLBACK-TESTS`, `M-EXTREME-BOUND-TESTS`, `M-DELIM-INJECT-TESTS` (including PSL delimiter/quote injection), `M-PATH-EDGE-TESTS`, and `M-IO-TESTS` (isolated temp dirs, memory cursors, and mock executors).
- **Documentation & Sync:** Keep `USAGE.md`, `README.md`, `PSL_SPEC.md`, `ARCHITECTURE.md`, `AGENTS.md`, `podoxide.code-workspace`, `.pods-completion.bash`, CLI help output, and root `pods.conf` / `recipe.pod` templates synchronized per **`update-documentation`** (updating `.pods-completion.bash` and `USAGE.md` in the same step whenever CLI modes, aliases, actions, or flags change). Follow **`changelog-updater`** for `CHANGELOG.md` and **`podoxide-dev-workflow`** for the edit-verify cycle.
- **Verification:** Run `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` after every code modification.
