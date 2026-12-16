# AGENTS.md - gittsu Engineering Rules

Mandatory rules for all AI-assisted development sessions in this repository.

## Before Making Changes

1. Read this file (`AGENTS.md`).
2. Read the relevant documentation in `docs/` (`ARCHITECTURE.md`, `CODING_STANDARDS.md`, `GIT_BACKEND.md`, `DESIGN_SYSTEM.md`, `TESTING_STRATEGY.md`).
3. Inspect existing code and module boundaries before adding new files or types.
4. Understand the Cargo workspace dependency graph (`gittsu-app` -> `gittsu-workspace` / `gittsu-git` / `gittsu-platform` / `gittsu-ui` / `gittsu-core`).
5. Preserve any unrelated user changes in the working tree.

## During Implementation

- **Respect crate boundaries:**
  - `gittsu-core` has zero dependency on GPUI, `gix`, filesystem I/O, subprocesses, or other gittsu crates.
  - `gittsu-git` depends only on `gittsu-core` and has no GPUI dependency.
  - `gittsu-platform` has no GPUI or Git logic.
  - `gittsu-ui` is presentation-only and does not depend on `gittsu-git`, `gittsu-workspace`, or `gittsu-app`.
  - `gittsu-workspace` depends on `gittsu-core`, `gittsu-ui`, and `gpui`; it accepts `GitBackend` via dependency injection and never depends on `gittsu-git`.
  - Nothing depends on `gittsu-app`.
- **GPUI rendering invariants:**
  - Never execute Git operations, filesystem I/O, network requests, or subprocesses in `render` functions.
  - Never block the UI thread or spawn background tasks as a rendering side effect.
  - Never clone large repository collections per frame; use `Arc<[T]>` / `Rc<[T]>` and virtualized lists (`uniform_list`).
  - Use centralized theme tokens and shared components from `gittsu-ui`; never hardcode hex colors in feature views.
- **Async correctness:**
  - Run blocking Git work on GPUI's background executor.
  - Track request generation IDs and repository identity; discard stale async results.
  - Never hold GPUI entity borrows across `.await` points.
- **Repository data safety:**
  - All Milestone 0.1 Git operations are strictly read-only.
  - Never fabricate diffs or mix mock history with real repository data.
  - Never report a failed Git operation as a clean working tree.
  - Preserve staged and unstaged file status independently.
- **Scope & discipline:**
  - Avoid unnecessary dependencies and speculative abstractions.
  - Update relevant documentation when architecture or behavior changes.
  - Add regression tests for every bug fixed.

## Prohibited Shortcuts

- Never disable or weaken Clippy, rustfmt, architecture tests, or CI gates to hide failures.
- Never add unexplained `#[allow(...)]` suppressions.
- Never fabricate test results, benchmarks, or successful Git mutations.
- Never use `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` in production code.
- Never perform unrelated large-scale refactoring or overwrite user changes.
- Never run destructive or mutating Git commands against user repositories.

## Before Finishing

Run all mandatory verification commands from the workspace root:

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo build --release -p gittsu-app --locked
```

Skip the small build during routine verification. Run `cargo build --profile small -p gittsu-app --locked` only when explicitly requested.

Report clearly:
- What changed and why.
- Files and modules affected.
- Commands and tests actually executed with real outputs (never mark unrun checks as PASS).
- Remaining limitations or environment blockers.
