# AGENTS.md - gittsu Engineering Rules

Mandatory rules for all AI-assisted development sessions in this repository.

## Before Making Changes

1. Read this file (`AGENTS.md`).
2. Read the relevant documentation in `docs/` (`ARCHITECTURE.md`, `CODING_STANDARDS.md`, `GIT_BACKEND.md`, `DESIGN_SYSTEM.md`, `TESTING_STRATEGY.md`).
3. Inspect existing code and module boundaries before adding new files or types.
4. Understand the Cargo workspace dependency graph (`gittsu-app` -> `gittsu-workspace` / `gittsu-git` / `gittsu-github` / `gittsu-platform` / `gittsu-ui` / `gittsu-core`).
5. Preserve any unrelated user changes in the working tree.

## During Implementation

- **Respect crate boundaries:**
  - `gittsu-core` has zero dependency on GPUI, `gix`, filesystem I/O, subprocesses, or other gittsu crates.
  - `gittsu-git` depends only on `gittsu-core` and has no GPUI dependency.
  - `gittsu-github` depends only on `gittsu-core`, `ureq` and `serde_json`, and has no GPUI or Git dependency.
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
  - Edit `README.md` only when the user explicitly requests a README change. Keep edits within the requested scope.
  - Add regression tests for every bug fixed.

## Preventing regressions

- Prove list and canvas changes through the real GPUI control. Measure the visible row and its usable content area, click a non-default item and verify selection. Include a constrained viewport and any header, notice or limit that competes for space.
- Keep data preparation outside render. Build expensive projections on workers only as needed. Identify their source and generation, reuse unchanged results and test stale completion after a selection or repository switch.
- Keep the workspace root responsible for composing panes and routing events. Add feature-specific rendering and tests to their owning modules. Check dependency boundaries for new files.
- Show failures before previous success and explain incomplete results. Never draw distinct graph lanes at the same coordinate to fit a narrow panel.
- Update the relevant documentation and regression matrix with behavior changes. For projection changes measure each affected mode on both large and fragmented inputs. Report preparation separately from interactive rendering.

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
