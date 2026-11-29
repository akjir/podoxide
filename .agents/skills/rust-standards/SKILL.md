---
name: rust-standards
description: General, project-independent Rust engineering standards covering heap and allocation efficiency, performance, flat loop discipline, deterministic file layout, strict type and panic safety, I/O and parsing security, and Rust testing. Activate whenever writing, editing, refactoring, optimizing, auditing, or testing Rust (.rs) code.
---

# General Rust Engineering Standards

Project-independent Rust standards prioritizing memory efficiency, low heap allocation, predictable performance, flat control flow, panic-free safety, and deterministic layout.

## 1. Core Principles, Modularity & Hygiene
- **TDD (`P-TDD-FIRST`):** Develop every feature, parser routine, domain rule, I/O adapter, and bug fix with Red-Green-Refactor TDD (failing tests first -> minimal production code -> refactor with all formatting, Clippy, and test gates green).
- **Language & File Hygiene (`P-LANG-RULES`):** Write identifiers, docs, comments, errors, and tests in concise, factual English (ASD-STE100 80%). Forbid emojis, filler, marketing adjectives, and greetings. Enforce LF (`\n`) line endings, trailing EOF newline, and zero trailing whitespace. Use `//!` for module docs, `///` for item docs, and `//` only for non-obvious domain quirks; forbid `/* ... */` block comments.
- **Responsibility-Based Modularity (`P-VERTICAL-CLARITY`, `P-FILE-SIZE`, `P-CLASS-COHESION`):**
  - Prefer flat control flow (`<= 3` indentation levels), small single-purpose helpers, and cohesive modules over deep nesting, dense expressions, or complex inline closures.
  - Split production `.rs` files strictly by cohesive domain responsibility rather than line count: extract a new leaf file only for a distinct subsystem, service, or reusable module.
  - NEVER refactor, compress, or split existing production or test files solely to reduce line count; enforce no line-count caps on test files.
  - Keep `lib.rs`/`mod.rs` minimal (submodule declarations, `pub use` re-exports, constants, thin facade/dispatch entry points) and avoid gratuitous pass-through re-export shims. Use targeted line-range reads on large files.
- **Naming & Documentation (`P-NO-ABBREV-VARS`, `P-FN-DOCS`):** Never abbreviate variable names (`configuration`, `document`, `repository`, `element`, `response`; loop indices `i`, `j` and coordinates `x`, `y` allowed). Document every production `struct`, `enum`, `type`, constructor, `fn`, and method (`pub`, `pub(crate)`, and private, including extracted helpers) with concise `///` docs; omit routine `#[test]` docs unless explaining a non-obvious edge case or attack vector.
- **Zero Dead Code & No Lint Ignores (`P-NO-DEAD-CODE`, `P-NO-IGNORE`):** Write ONLY directly called items and delete orphans in the same edit; forbid speculative helpers, unused getters/setters/members, hypothetical fallbacks, `_unused` prefixes, and commented-out code (*stub exception:* minimal active `Ok(())` or `Default` stubs wired into the call graph). Never silence rustc or Clippy diagnostics with `#[allow(...)]` or `#![allow(...)]` in production; fix the root cause (keep only crate or workspace lint config in `Cargo.toml`/`clippy.toml`).
- **Acyclic Module Graph (`P-ACYCLIC-DAG`):** Maintain `0` circular import SCCs across crates and internal modules with strict bottom-up dependency order (no upward imports).

## 2. Deterministic `.rs` File Layout (`P-DIRECTIVES-ORDER`)
Organize every leaf `.rs` file in this exact 7-part vertical order:
1. **Module Docs:** `//! ...` at top of file (directly below any project-mandated license header and one blank line).
2. **Crate Attributes:** `#![...]` (`#![forbid(unsafe_code)]` mandatory in crate roots `lib.rs`/`main.rs`).
3. **Imports:** Up to three strict ASCII-alphabetized groups separated by one blank line (omit empty groups): `std::`, external or package crates, then `crate::`, `self::`, and `super::` (including inside `#[cfg(test)] mod tests`; never let `rustfmt` reorder `super::` before `crate::`). Use single-module braces (`imports_granularity = Module`, e.g. `use crate::parser::{Block, Document};`) with zero nested `::`. Forbid `use ...::*;` in production (`use super::*;` allowed only in `#[cfg(test)] mod tests`). Import types (`struct`, `enum`, `trait`) directly; qualify non-local free functions by parent module (`parser::parse_document(...)`, `fs::read_to_string(...)`) so unqualified calls always denote local functions.
4. **Constants & Statics:** Alphabetized module-local `const` and `static` items (avoid dumping unrelated constants in global files).
5. **Types & Impls:** Alphabetized `struct`, `enum`, and `type` definitions (`pub` before private), each owning one cohesive responsibility and immediately followed by:
   - Inherent `impl Type`: constructors (`new`, `with_capacity`) first, remaining methods alphabetized below.
   - Trait `impl Trait for Type`: alphabetized by trait name directly below the inherent `impl`.
6. **Free Functions:** Alphabetized (`pub` before private).
7. **Tests:** `#[cfg(test)] mod tests { ... }` at bottom of file.

Format with `cargo fmt` (`4`-space indent, `max_width = 100`, Unix LF). Alphabetize `#[derive(...)]` lists and struct fields or enum variants within visibility tiers (`pub` before private). Prefer explicit named re-exports (`pub use module::{ItemA, ItemB};`).

## 3. Heap, Memory & Performance Engineering (High Priority)
Treat memory savings, minimal heap allocation, and linear-time execution as primary design goals:
- **Zero-Waste Borrowing & Heap Avoidance (`P-ZERO-ALLOC`):**
  - Accept `&str`, `&[u8]`, `&Path`, or `Cow<'a, str>` for read-only parameters; NEVER accept owned `String` or `PathBuf`.
  - Eliminate avoidable heap allocations: remove redundant `.to_string()`, `.to_owned()`, `.clone()`, `PathBuf::from()`, `format!` on non-error hot paths, `.cloned()` where `.copied()` applies, implicit clones, inefficient `to_string()`, and intermediate `.collect::<Vec<_>>()` calls (especially inside loops).
  - Prefer stack-allocated fixed arrays/slices (`[T; N]`, `&[T]`) or `Cow<'a, str>` over heap `Vec`/`String` when sizes are small and fixed or inputs rarely require mutation.
  - Reuse scratch buffers (`buffer.clear()`) across loop iterations instead of allocating a fresh `String` or `Vec` per iteration.
- **Bounded Pre-Allocation & Exact Sizing (`P-BOUND-ALLOC`):**
  - ALWAYS pre-allocate growing collections and buffers (`Vec::with_capacity`, `String::with_capacity`) using named `const MAX_*` or `INITIAL_*_CAPACITY` constants (no magic literal sizes like `[T; 8]`).
  - Clamp dynamic capacities with `.min(MAX_*)` and verify every `MAX_*` bound BEFORE reading, scanning, or allocating the `(N+1)`-th element to prevent OOM.
  - Pre-allocate exact byte lengths when output size is mathematically known (such as hex or Base64 encoding).
  - Bound every `Read` stream via `Read::take(MAX_*)`; forbid unbounded file, network, or stdio reads.
- **Zero-Cost Lookups & Streaming Hashing (`P-ZERO-COST-LOOKUP`, `P-STREAM-HASH`, `P-CRYPTO-KEY-SEP`):**
  - Query maps (`HashMap::get`, `BTreeMap::get`) with borrowed keys (`&str`, `&Path`) so lookups allocate zero bytes.
  - Stream inputs directly into `Hasher::update(...)` chunks instead of concatenating temporary buffers before hashing.
  - Separate multi-part hash inputs and composite keys with explicit length prefixes or `\0` delimiters to prevent boundary-bleeding collisions (`A:`+`B` vs `A`+`:B`).
- **Zero-Copy Slicing, Case & Repeat (`P-ZERO-COPY`, `P-IDIOM-REPEAT`, `P-UTF8-LOOKAROUND`, `P-ZERO-ALLOC-CASE`, `P-CLI-PURE`):**
  - Use `.split_once()`, `.strip_prefix()`, `.split_first()`, and safe cursor byte offsets rather than intermediate `Vec` allocations, string copies, or raw `as_ptr` pointer-difference arithmetic.
  - Use `str::repeat()` over manual repeat loops.
  - Encapsulate UTF-8 boundary checks and prefix clamping in small dedicated helpers (`P-UTF8-LOOKAROUND`).
  - Use `eq_ignore_ascii_case` instead of allocating `.to_ascii_lowercase()`.
  - Parse CLI arguments and OS paths using pure `OsStr`/`OsString` iterators (handle `=` flags and reject empty values).
- **Single-Pass Scanners, Linear Complexity & Buffers (`P-UNIFIED-PARSER`, `P-NO-QUADRATIC`, `P-EFFICIENT-IO-LOOPS`):**
  - Scan, parse, and serialize structured formats in a single `O(N)` quote- and comment-aware state-machine pass; forbid chained `.replace()` calls and backtracking regexes; unify duplicate forward scans into reusable helpers or iterators.
  - Eliminate hidden `O(N^2)` patterns (`Vec::remove(0)`, linear `.contains()` inside loops, repeated string re-scans, or uncached `fs::metadata`/`fs::canonicalize` syscalls in loops).
  - Use math-based sizing and bounded `1` to `2` pass loops for transformation or I/O resizing loops (`P-EFFICIENT-IO-LOOPS`).
  - Write static literals with `out.write_str("...")` and dynamic output with consolidated `write!(out, "...", vars)` calls (never fragment into dozens of `push_str` calls just to avoid `write!`).
- **Static O(1) Dispatch & Compact State (`P-O1-DISPATCH`, `P-MASK-SAFE`):**
  - Use static arrays (`[&'static dyn Trait; N]`) and bitmask or index routing for `O(1)` dispatch over linear scans or `ptr::eq`, backed by explicit-length tripwire tests.
  - Use bitflags (`SEEN_*` masks with asserted width limits), fixed arrays, or enums instead of chained boolean fields or `&&`/`||` boolean state explosions.
- **Pragmatic Allocation Boundary:** Never micro-obfuscate or sacrifice `P-VERTICAL-CLARITY` or `P-IMMUTABLE-MODELS` for contrived lifetimes. Bounded, structurally required allocations (`Cow::Owned` for unescaped text, pre-allocated AST/domain collections via `P-BOUND-ALLOC`, `OsString` command vectors, and `format!` error messages) are acceptable.

## 4. Flat Loops, Control Flow, Safety, Types & Errors
- **Avoiding Deep Loops & Nesting (`P-NO-NESTED-LOOPS`, `P-LOOP-MODULARITY`, `P-FLAT-CONTROL-FLOW`):**
  - NEVER nest loops (`for`, `while`, `loop`) inside another loop or inside closures/combinators; extract inner iterations into stateless helpers and use map/set/index lookups where applicable so extraction does not conceal `O(N^2)` nested scans.
  - Keep indentation `<= 3` levels across all functions and loops.
  - Keep every loop body single-level and `< 25` lines. Never place multi-arm `match` trees or deep `if/else` ladders inside loops or closures; flatten pyramids with guard clauses and early `return`, `continue`, or `break`.
- **Dispatchers & Combinators (`P-FLATTEN-DISPATCH`, `P-FUNCTIONAL-COMBINATORS`):**
  - Keep dispatchers `< 40` lines and delegate branch work to dedicated helpers.
  - Use shallow, allocation-free combinators (`.filter()`, `.map()`, `.fold()`) only when readable; prefer a flat `for` loop calling a helper over dense chains (`.filter().map().and_then()`) when propagating `?` errors or reducing cognitive load. Never nest loops or multi-branch `if/else` inside closures.
- **Safety & Checked Math (`P-STRICT-TYPES`, `P-NULL-SAFE`):**
  - Enforce `#![forbid(unsafe_code)]` in crate roots.
  - Forbid `static mut`, mutable global state, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `.unwrap()`, and `.expect()` in production (`.unwrap()`/`.expect()` allowed only for proven mathematical invariants and inside `#[cfg(test)]`).
  - Use `TryFrom`/`try_from`, `.checked_add()`, `.saturating_add()`, and `.get()`/`.split_first()`/`.split_once()`/`.strip_prefix()` over raw narrowing `as` casts, unchecked arithmetic, or panicking indexing/slicing (`slice[i]`, `&str[a..b]`).
  - Deconstruct `Option`/`Result` via `match`, `if let`, `?`, or `let ... else` (never `.is_some()`/`.is_ok()` followed by unwrap).
- **Types, Traits, Determinism & Attributes (`P-IMMUTABLE-MODELS`, `P-ATOMIC-STATE`, `P-EXHAUSTIVE-MATCH`, `P-ATTR-USAGE`):**
  - Favor concrete types over premature generics or unused trait hierarchies, immutable value models, named-field structs over multi-element tuples or multi-field tuple structs, and two-state enums over ambiguous `bool` parameters.
  - Implement `Default` for ZSTs and parameterless types (`new()` MUST delegate to `Self::default()` or `Self`), implement standard traits (`Display`, `FromStr`) over custom duplicates, mark constructors and pure getters `#[must_use]`, and mark pure compile-time helpers `const fn`.
  - Prefer `BTreeMap`/`BTreeSet` or `.sort_unstable()` over non-deterministic `HashMap`/`HashSet` iteration whenever ordering affects output, serialization, hashing, or diagnostics.
  - Serialize concurrent mutations and preserve or roll back valid in-memory and on-disk state (atomic temp-file publication) on persistence/I/O failure (`P-ATOMIC-STATE`).
  - Order `match` arms by declaration order; match closed domain enums exhaustively without redundant `_ =>` (`P-EXHAUSTIVE-MATCH`), placing any required `_ =>` arm last.
  - Put `#[inline]` ONLY on trivial getters or proven hot paths; NEVER on allocations, I/O, process spawning, CLI/protocol parsing, or large `match` blocks (`P-ATTR-USAGE`).
- **Error Handling (`P-ERR-PRESERVE`, `P-GLOBAL-ERROR-BOUNDARY`):**
  - Use typed domain error enums; NEVER `Result<T, String>` or swallowed errors.
  - Preserve causes via `Error::source` and `io::ErrorKind`; handle `BrokenPipe` cleanly without panicking; use `format!` for error messages over manual allocation micro-optimizations.
  - Sanitize and clamp untrusted details before crossing IPC, HTTP, CLI, log, or `Display` boundaries, and guard top-level entry boundaries against uncaught errors.

## 5. Systems, I/O & Input Security
- **I/O & Process Isolation (`P-IO-ISOLATION`):** Isolate `std::fs`, `std::process::Command`, database, and network I/O from pure domain and parser logic so core routines stay deterministic and testable without external I/O. Execute subprocesses directly via `Command` argument lists without shell interpolation (`sh -c`, `cmd /C`) and guard against leading-dash flag injection. Forbid `println!`, `eprintln!`, and `dbg!` in core library code; route CLI or diagnostic output to `stderr` or structured buffers.
- **Filesystem, Special Files & TOCTOU (`P-TRANSPORT-SECURITY`):** Verify `/` or end-of-string boundaries when stripping path or URL prefixes; reject `.`, `..`, `\0`, `%2F`, and symlink escapes. Guard `std::fs` reads against FIFOs, sockets, directories, and device nodes via `symlink_metadata` + post-open `file.metadata().is_file()` + `Read::take(MAX_*)`; verify parent existence and target path distinctness before multi-file writes.
- **Sanitization & Secret Hygiene (`P-SECRET-HYGIENE`):** Sanitize and clamp untrusted paths, tokens, CLI arguments, and `io::Error` text containing `\n`, `\r`, `\0`, ANSI escapes (`\x1b`), C0/C1 controls (`\u{0080}..=\u{009F}`, CSI `\u{009B}`), and Unicode BiDi overrides (`\u{061C}`, `\u{200E}`, `\u{200F}`, `\u{202A}..=\u{202E}`, `\u{2066}..=\u{2069}`). Never hardcode credentials or expose secrets/`Authorization` headers in logs, `Debug`/`Display`, or errors.

## 6. Rust Testing & Verification Standards
- **Structure & Parallel Isolation (`P-TEST-MIRROR`, `M-GLOBAL-TEST-LOCK`):** Mirror production modules in `#[cfg(test)] mod tests` and integration suites with no line-count caps. Keep tests parallel-safe and deterministic: avoid wall-clock (`SystemTime::now()`) flakiness and process-global state mutations (`std::env::set_current_dir`, `set_var`); inject deterministic clocks, temp directories, memory cursors, and loopback servers. If shared global mutable state (`LazyLock`/`RwLock`) cannot be avoided in tests, synchronize access via a dedicated `#[cfg(test)]` `Mutex<()>`.
- **Mandatory Edge-Case Categories:**
  - `M-EXHAUSTIVE-STATE-TESTS` & `M-FALLBACK-TESTS`: every enum variant, error kind, state transition, and required `_ =>` fallback arm.
  - `M-EXTREME-BOUND-TESTS`: `0`, `N-1`, `N`, `N+1`, and `usize::MAX` sizing/clamping bounds, empty/whitespace inputs, and maximum nesting depth.
  - `M-DELIM-INJECT-TESTS`: delimiter, quote, escape, comment, CRLF/LF, ANSI, C0/C1 control, Unicode BiDi override, and composite-key boundary-bleeding (`A:`+`B` vs `A`+`:B`) injection.
  - `M-PATH-EDGE-TESTS`: `.`, `..`, `\0`, `%2F`, hidden files (`.env`), trailing dots (`file.`), compound extensions (`.tar.gz`), trailing slashes (`/`), symlinks, POSIX/Windows separators, and empty paths.
  - `M-IO-TESTS`: isolated filesystem, memory cursor, mock executor, and loopback server tests covering failure modes without external networks.
- **Assertions:** Prefer semantic assertions (`.contains()`, typed error variants) over brittle exact strings; include concise context strings in `assert!`/`assert_eq!` inside loops, table-driven cases, and state transitions.
- **Verification Gates:** Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` after every Rust code change (and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` for releases).
