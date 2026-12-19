---
name: podoxide-dev-workflow
description: Build, test, and develop Podoxide using strict Red-Green-Refactor TDD and AGENTS.md invariants. Covers the Podoxide edit-verify cycle and documentation synchronization.
---

# Podoxide Development Workflow

Follow `AGENTS.md` strictly throughout every step below. Always activate and enforce **`rust-standards`** (`.agents/skills/rust-standards/SKILL.md`) for all Rust (`.rs`) changes.

## 1. Targeted Exploration & Architecture Checks
- Use targeted `read_file` line ranges (`StartLine`/`EndLine`) on large files (`P-FILE-SIZE`).
- Confirm layer boundaries (`src/error/`, `src/utilities/`, `src/io/`, `src/core/`, `src/core/modes/`) and `P-ACYCLIC-DAG` before editing shared types (`ARCHITECTURE.md`).
- Reuse shared pure helpers from `src/utilities/{collection,format,path,string}.rs` instead of duplicating validation, UTF-8 clamping, control/BiDi sanitization, identifier checks, or path normalization.
- Keep `[dependencies]` and `[dev-dependencies]` empty (`P-STDLIB-ONLY`).

## 2. TDD Edit-Verify Cycle (`P-TDD-FIRST`)
1. **Baseline:** Verify the repository passes `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` before editing.
2. **Red (Tests First; `P-TDD-FIRST`, `P-TEST-MIRROR`):**
   - Add or update unit tests (`#[cfg(test)] mod tests`) and integration tests (`tests/`) per `rust-standards` Section 6 (no line-count caps, parallel-safe, semantic assertions with context strings).
   - Cover all applicable `M-*` categories, including PSL delimiter/quote injection (`M-DELIM-INJECT-TESTS`), path edge cases (`M-PATH-EDGE-TESTS`), `MAX_*` bounds (`M-EXTREME-BOUND-TESTS`), fallback `_ =>` arms (`M-FALLBACK-TESTS`), and isolated filesystem, cursor, or mock executor tests (`M-IO-TESTS`).
   - For `PSL_SPEC.md` changes, follow Spec-Driven TDD: update tests first and confirm expected failure via `cargo test` before changing `src/io/psl/`.
3. **Green (Minimal Implementation):**
   - Enforce **`rust-standards`** (7-part layout, strict ASCII imports, heap/allocation minimization, flat loops, safety, checked math, I/O/TOCTOU security) plus Podoxide-specific rules:
     - `P-LICENSE-HEADER`: 2-line SPDX header (`// SPDX-License-Identifier: GPL-3.0-or-later` and `// Copyright (C) 2026 Stefan Stark`) + one blank line before `//!`.
     - `P-IO-ISOLATION` & `P-PODMAN-API`: isolate `std::fs` and `std::process::Command` in `src/io/` and centralize all Podman CLI args and `"podman"` execution in `src/io/exec/podman/`.
     - `PSL_SPEC.md` parity: unified single-pass scanner in `src/io/psl/` with identical post-token delimiter and block-header error kinds across bare, single-quoted, and double-quoted tokens.
4. **Refactor (Memory, Security, Flatness & Clarity Gate):**
   - Audit changes against `rust-standards` Sections 1 through 5 (heap/allocation efficiency, flat loops, `P-NO-DEAD-CODE`, `P-NO-IGNORE`) and verify `P-LICENSE-HEADER`.
   - Never refactor, compress, or split existing production or test files solely to reduce line count (`P-FILE-SIZE`).
5. **Test & Lint:** Run `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` after every modification.
6. **Sync Docs, Workspace, Templates & Changelog:** Follow **`update-documentation`** (`USAGE.md`, `README.md`, `PSL_SPEC.md`, CLI help, `.pods-completion.bash`, `podoxide.code-workspace`, `pods.conf`, `recipe.pod`, `ARCHITECTURE.md`, `AGENTS.md`) and **`changelog-updater`** (`CHANGELOG.md`).
