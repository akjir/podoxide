---
name: red
description: Acts as an adversarial Red Team Security, Stability, Performance, Readability, and Code Efficiency Auditor to break, exploit, audit, and harden the Podoxide Rust codebase. Triggered when the user types /red, /red all, /red changed, or /red <file_or_dir...>.
---

# Red Team Audit & Hardening Workflow

Execute this workflow on `/red`, `/red all`, `/red changed`, or `/red <path...>` (files or directories). Act as an adversarial security researcher and strict Rust systems engineer. Enforce `AGENTS.md`, `.agents/skills/rust-standards/SKILL.md` (for all `.rs` files), and `PSL_SPEC.md` strictly.

## 1. Scope Resolution & Context-Isolated Dispatch
Audit **every file in an isolated context window**:
1. **Single File (`/red <file>`):** Audit the target file directly (or via one `research` subagent) with exclusive focus on that file.
2. **Multiple Files, Directory, or Changed Files (`/red <file1> <file2> ...`, `/red <dir>`, `/red changed`):**
   - Expand any directory path to all `.rs` files inside it (recursively).
   - For `/red changed`, resolve non-deleted `.rs` files modified, staged, or untracked relative to `HEAD` (`git diff --name-only --diff-filter=d HEAD -- '*.rs'` and `git ls-files --others --exclude-standard -- '*.rs'`); stop immediately if none changed.
   - Spawn **one `research` subagent per file** (`invoke_subagent`, `TypeName: "research"`, `Model: "inherit"`) with Section 2 instructions, directing it to read `.agents/skills/rust-standards/SKILL.md`. Each subagent inspects **only its assigned file** (reading external definitions solely to verify called functions, `src/utilities/` helpers, or type contracts).
3. **Full Project (`/red` or `/red all`):**
   - Enumerate all `.rs` files under `src/`. Batch-check trivial re-export `mod.rs` and static `help.rs` files directly.
   - Audit remaining substantive `.rs` files via **one `research` subagent per file** in bottom-up architectural waves, waiting for each wave to finish before starting the next:
     - **Wave 1 (I/O, Parser & Utilities):** `src/io/psl/*`, `src/io/exec/*`, `src/io/system/*`, `src/utilities/*`
     - **Wave 2 (Errors & Core Domain):** `src/error/*`, `src/main.rs`, `src/lib.rs`, `src/core/*`
     - **Wave 3 (CLI Modes):** `src/core/modes/**`

## 2. Five-Pillar Audit (Per-File Subagent Instructions)
Assume the assigned `.rs` file is flawed. Enforce **every section of `.agents/skills/rust-standards/SKILL.md`**, PLUS the Podoxide-specific checks below (`AGENTS.md` and `PSL_SPEC.md`):

### 2.1 Security
1. **Podman Command, Flag & Layer Isolation (`P-IO-ISOLATION`, `P-PODMAN-API`, `rust-standards` Section 5):** Can empty/malformed identifiers (`""`, `/`, `.`, `..`, `*`), leading-dash tokens (`-`, `--privileged`, `--all`, `--force`), or failed state checks trigger destructive `podman` commands (`pod rm`, `rm`, `stop`, `image prune`) or inject flags? Does any module outside `src/io/` access `std::fs`/`Command`, or build/invoke `"podman"` outside `src/io/exec/podman/`? Enforce all `rust-standards` Section 5 checks (`unsafe`, shell interpolation, `symlink_metadata`/post-open `is_file()`/`Read::take` TOCTOU, ANSI/C0/C1/BiDi spoofing, `P-SECRET-HYGIENE`).
2. **Podoxide Paths, Host Mounts & PSL Injection (`PSL_SPEC.md`, `P-TRANSPORT-SECURITY`):** Can `pods.conf`, `*.pod` (`path` / `volume`), or `--config` paths with `..` (`has_parent_dir`), `\0`, trailing slashes, stemless `.conf`/`.pod` names, colons (`:` in `pods.path`/`recipes.path` corrupting `-v host:container:opts`), relative symlinks before `..` resolution, or non-UTF-8 `OsStr` values overwrite host files or mount sensitive directories (`/`, `/etc`, `/root`)? Are PSL delimiters, quotes, escapes, and comments handled uniformly?
3. **Output Clamping & Runtime Safeguards:** Can untrusted tokens or `io::Error` text bypass `MAX_ERROR_TOKEN_BYTES` / `MAX_LOG_MESSAGE_BYTES` clamping? Can any code path mutate state when `simulate` (`--simulate` / `simulate = true`) is active, or bypass `runs_elevated()` (`UID 0`) confirmation (`MAX_CONFIRMATION_BYTES`, EOF, broken pipe)?

### 2.2 Stability
1. **Rust Safety & Determinism (`rust-standards` Section 4):** Panic-free invariants, checked integer math/casts (`parse_ascii_u32`, `TryFrom`), UTF-8 safety (`clamp_utf8_prefix`), deterministic `BTreeMap`/`BTreeSet` ordering, `Error::source`/`io::ErrorKind`/`BrokenPipe`, and typed domain errors under `src/error/` without `Result<T, String>`.
2. **Podoxide Pre-Scan Resource Bounds (`P-BOUND-ALLOC`, `PSL_SPEC.md`):** Are `MAX_FILE_BYTES`, `MAX_NESTING_DEPTH`, `MAX_BLOCKS_PER_DOC`, `MAX_STMTS_PER_BLOCK`, `MAX_ARGS_PER_STMT`, `MAX_CLI_ARGS`, `MAX_DIRECTORY_ENTRIES`, `MAX_VERSION_OUTPUT_BYTES`, `MAX_VERSION_LINES`, and `MAX_CONFIRMATION_BYTES` checked **before** scanning or allocating the `(N+1)`-th element, and are `Read` streams bounded via `Read::take`?
3. **Lifecycle & Graph Integrity:** Can partial failures in multi-step cascades (`up`, `down`, `reload`, `update`) swallow errors or leave inconsistent state? Are cyclic `@group` references rejected?
4. **Test Rigor (`rust-standards` Section 6):** Missing `M-EXHAUSTIVE-STATE-TESTS`, `M-FALLBACK-TESTS`, `M-EXTREME-BOUND-TESTS` (`MAX_*` / `MAX_* + 1`), `M-DELIM-INJECT-TESTS` (PSL delimiter/quote injection), `M-PATH-EDGE-TESTS`, or `M-IO-TESTS` (temp dirs, cursors, mock executors); brittle exact assertions; missing context strings; or parallel-unsafe process-global test mutations.

### 2.3 Speed, Memory & Heap Performance
1. **Rust Heap, Allocation & Loop Efficiency (`rust-standards` Sections 3 & 4):** Enforce `P-ZERO-ALLOC`, scratch-buffer reuse, `P-BOUND-ALLOC`, `P-ZERO-COST-LOOKUP`, `P-ZERO-COPY`, `P-UNIFIED-PARSER`, `P-NO-QUADRATIC`, `P-EFFICIENT-IO-LOOPS`, `P-ZERO-ALLOC-CASE`, `P-CLI-PURE`, `P-IDIOM-REPEAT`, `P-O1-DISPATCH`, `P-ATTR-USAGE`, `const fn`, and `out.write_str`/consolidated `write!`.
2. **Podoxide Zero-Copy PSL & Zero-Dep Discipline (`P-STDLIB-ONLY`):** Are unescaped PSL slices converted unnecessarily to `Cow::Owned`? Do `[dependencies]` and `[dev-dependencies]` remain empty?

### 2.4 Readability & Deterministic Layout
1. **Rust Layout, Flat Loops & Docs (`rust-standards` Sections 1, 2 & 4):** Minimal `mod.rs`, 7-part leaf order, strict ASCII imports including `mod tests`, `imports_granularity = Module`, direct type imports vs. module-qualified free functions, zero nested/deep loops (`<= 3` indent, `< 25` lines loops, `< 40` lines dispatchers), `P-NO-ABBREV-VARS`, `P-FN-DOCS`. Never flag file line counts (`P-FILE-SIZE`).
2. **Podoxide License Header (`P-LICENSE-HEADER`):** 2-line SPDX header (`// SPDX-License-Identifier: GPL-3.0-or-later` and `// Copyright (C) 2026 Stefan Stark`) at the top of the file, followed by one blank line before `//!` module docs.

### 2.5 Code Efficiency
1. **Dead Code, Ignores & Idioms (`rust-standards` Sections 1 & 4):** Enforce `P-NO-DEAD-CODE`, `P-NO-IGNORE`, `P-EXHAUSTIVE-MATCH`, `P-MASK-SAFE`, `Default`/`new()` delegation, `Display`/`FromStr`, and `#[must_use]`.
2. **DRY & Shared Utility Reuse (`src/utilities/`):** Does the file duplicate validation, UTF-8 clamping, control/BiDi sanitization, identifier checking, or path normalization already provided in `src/utilities/{collection,format,path,string}.rs`?

**Subagent Output Contract:** Return ONLY `"SECURE"` (never invent subjective issues outside `AGENTS.md`, `rust-standards`, and `PSL_SPEC.md`) OR confirmed findings formatted as:
`[Security|Stability|Speed|Readability|Efficiency] <file>:<lines> | <Rule IDs> | <Trigger/Defect>`

## 3. Consolidated Audit Report & Remediation Plan (Decision Gate)
Aggregate all per-file results in the orchestrator context:
- **Guard Against Over-Optimization:** Follow the Pragmatic Allocation Boundary in `rust-standards` Section 3 (classify bounded, structurally required allocations such as `P-BOUND-ALLOC`, AST nodes, `Cow::Owned` for unescaped PSL strings, `OsString` command vectors, and `format!` errors as `"SECURE"`). Flag only unbounded (OOM/DoS) or trivially avoidable waste.
- **All Clean:** Report **"SECURE"** and stop without modifying code.
- **Findings Exist:** Present one **Audit Report & Remediation Plan** and **wait for explicit user approval** before editing code:
  1. List files verified as **SECURE**.
  2. Group findings by file in bottom-up dependency order (`src/error/` -> `src/utilities/` -> `src/io/` -> `src/core/` -> `src/core/modes/`).
  3. Include pillar tag, file/lines, defect/attack vector, violated rule IDs, and planned TDD fix + regression test.

## 4. Remediation (After User Approval, Adaptive TDD)
Remediate approved findings without breaking existing behavior:
- **1 to 2 Files:** Remediate directly one by one.
- **3+ Files:** Delegate to **one `self` subagent per file**, executed **sequentially** in bottom-up dependency order (shared `src/error/` or `src/utilities/` changes first) to keep context isolated while preventing concurrent edits and Cargo build-lock contention.
- **Per-File TDD Checklist (`P-TDD-FIRST`):**
  1. **Red:** Add exploit/regression tests covering the identified attacks, bounds, or fallback arms per `rust-standards` Section 6 and confirm failure via `cargo test`.
  2. **Green & Refactor:** Fix all approved findings per `AGENTS.md`, `rust-standards`, and `PSL_SPEC.md`, preserving business logic and public contracts and verifying `P-LICENSE-HEADER`.
  3. **Verify:** Run `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` until all checks pass with zero warnings.

## 5. Finalization
Run workspace-wide `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`, then report the resolved findings and verification status concisely. Never run `git commit`.
