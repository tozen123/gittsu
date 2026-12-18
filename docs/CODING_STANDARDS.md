# Coding Standards

gittsu follows strict Rust systems engineering practices focused on correctness, clarity, and maintainability.

## Toolchain & Lints

- **Edition:** Rust 2024 with Cargo workspace resolver 3.
- **Safety:** `#![forbid(unsafe_code)]` via `[workspace.lints.rust]` across all first-party crates. (Third-party dependencies such as GPU drivers and Win32 bindings may internally use unsafe code.)
- **Clippy:** `all` and `pedantic` warnings enabled; CI runs `cargo clippy --workspace --all-targets --locked -- -D warnings`.
- **Forbidden in production code:** `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, `dbg!()`, and `println!()` debugging.
- **Tests:** Prefer returning `Result<(), Box<dyn std::error::Error>>` or typed errors from fallible tests. Local `#[allow(clippy::unwrap_used, clippy::expect_used)]` is permitted strictly inside `#[cfg(test)]` modules when clearer.
- **Formatting:** Stable `rustfmt` only (`rustfmt.toml`).

## Ownership, Borrowing, and Memory Efficiency

- Use `Arc<[T]>` for immutable collections shared between background workers and UI views (`FileChange`, `CommitSummary`, `DiffHunk`).
- Borrow slices (`&[T]`) and paths (`&Path`) whenever ownership is unnecessary.
- Use `PathBuf`, `Path`, `OsString`, and `OsStr` for filesystem identity. Never use `to_string_lossy()` as a map key or file identity; keep lossy strings strictly for display formatting.
- Derive counts and selected indices together when accepting a snapshot. Recompute them on replacement and reset them on failure or repository change.

## Error Handling

- Library crates (`gittsu-core`, `gittsu-git`, `gittsu-platform`) use `thiserror` with structured, semantic error enums (`GitError`, `PlatformError`).
- Preserve error causes and structured context rather than flattening errors to strings prematurely.
- `anyhow` is permitted **only** at the executable composition boundary (`gittsu-app`).
- Log operational events with `tracing` (`info!`, `warn!`, `error!`, `debug!`). Never log credentials, tokens, private keys, file contents, or unnecessary sensitive absolute paths.

## Documentation Requirements

- Edit `README.md` only when the user explicitly requests a README change. Keep routine documentation updates in `docs/`.
- `missing_docs = "warn"` is active across the workspace; all public modules, structs, enums, traits, and methods require concise rustdoc comments.
- Fallible public functions must include an `# Errors` section documenting failure conditions.

## GPUI Rendering & Async Rules

- Scope asynchronous invalidation to the intent being replaced. A read refresh can supersede an older snapshot while a pending user choice remains valid. Check both the originating repository and the appropriate generation.
- When introducing automatic work on focus, timers or filesystem events, exercise existing user flows that can overlap it. Use real controls and deterministic completion ordering. Verify the resulting repository or visible data, cancellation and a superseding user action. A callback invocation alone does not establish success.

- `Render::render` and `RenderOnce::render` must be pure projections of existing state into GPUI elements and event handlers.
- Never run Git operations, filesystem reads, sorting of large collections, or lock waits inside `render`.
- Never clone full repository snapshots per frame.
- Never hold GPUI entity borrows across `.await` points; read needed owned inputs, drop borrows, await background completion, then call `entity.update(cx, ...)`.
- Always verify request generation and active repository identity before applying asynchronous results.

## Review rules for state and Git operations

1. **State the target in the type.** A selection carries native path, side and review identity. A branch choice retains its remote and full identity. A dialog captures the repository ID and generation before it starts work. Never reconstruct a command target from a label or the current selection at completion.
2. **Validate twice.** Show a disabled reason when an action is unavailable. Check the same preconditions in the handler. Under the relevant backend lock, compare the approved contents, index mode and object identity again. Reject changed content even when line numbers match. Avoid repository-wide locks while waiting for a user.
3. **Protect unrelated work.** Reserve temporary files exclusively in the publication directory. Clean up only owned paths. Never recursively remove a user-selected destination, break another process's index lock, force a push, or retry an ambiguous write automatically.
4. **Preserve truthful outcomes.** Distinguish a successful command followed by an unavailable ID from a failed commit. Treat cancellation as a request. After a partial write, refresh and give concrete recovery guidance. Count unresolved conflicts separately. Distinguish missing, unknown and capped tracking state.
5. **Route feedback deliberately.** Capture the draft revision at submission. A successful completion may clear only that revision for that repository. A late result cannot dismiss a newer dialog, overwrite another repository's notice or initiate a switch.
6. **Respect platform identity.** Use reversible Git path conversion, literal pathspecs and NUL-delimited streams where available. Refuse unsupported input before writing. Do not use display-normalized text to select a path.
7. **Contain modal input.** Handle Escape, Tab and reverse Tab inside the active dialog. Restore the originating focus on dismissal. Expose labels, toggle state, disabled state and keyboard behavior on reusable controls. Treat grapheme navigation and UTF-16 composition offsets as separate concerns.

## Resource and diagnostic discipline

- Keep Git policy in `cli.rs`, child and pipe lifetimes in `cli/runner.rs`, error classification and filtering in `cli/diagnostics.rs`, and shared review checks in `review.rs`. Group controls by family and workspace presentation by pane. Prefer small focused helpers over new frameworks.
- Stream or cap data before allocation where possible. Budget both individual files and aggregate previews. Drain pipes even when the retained tail is full. Bound waiting for readers inherited by another process. Use the [performance procedure](PERFORMANCE.md) before claiming an improvement.
- Log only operation names, safe outcome categories, counts, elapsed time and request generations. Exclude argument vectors, environment dumps, repository paths, URLs, raw command output, commit messages and file bytes at every log level. Use synthetic private markers in tests. A hook can print arbitrary text, so review diagnostic details before sharing them.
- Hold a stable store lock across read, modify and replacement. Only a missing file initializes an empty store. Propagate all other read errors. Write and sync a temporary sibling before publishing. Schedule persistence outside render and UI callbacks.
- Keep domain contracts free of UI and Git implementation types. Enforce the [dependency graph](ARCHITECTURE.md) for build dependencies too. A source scan supplements review of aliases, generated code and callback side effects.

## Live updates

Keep native watcher dependencies in the Git adapter. Never do Git reads in an OS notification callback. Bound both event storage and the number of pending UI refreshes. Record the source event time before batching. During continuous activity, use a deadline to avoid starving the view. Prefer a fresh snapshot whenever an event is ambiguous. Test idle behavior, lost notifications, overlapping work, delayed delivery and repository switches before changing scheduling.

## Milestone 0.4.2 review criteria

- Distinguish user-selected discovery paths from accepted roots at each call site. Trace a reviewed commit from snapshot through the operation trait to the final Git check. Reject missing evidence. Review success, refusal and uncertain completion separately.
- Name the ref and direction behind every sync count. Test action selection, visible labels and the actual command target together.
- Extract Git actions by feature in a behavior-preserving step. Keep one lifecycle implementation and run the same workflow tests before and after extraction. Include nested modules in architecture checks.
- For each skipped read explain what proves its inputs unchanged. Test coalescing, loss of detail and stale completions. Count actual snapshot and diff requests separately.

## Definition of done

For every defect add a regression that fails for the old behavior. Exercise the refused action and assert what stayed unchanged, including repository identity and bytes where relevant. Use controlled completion order or observable signals instead of guessed sleeps. Cover a successful retry with a fresh review where appropriate.

Update rustdoc, recovery guidance, limits and relevant tests together. Run the complete [verification sequence](TESTING_STRATEGY.md) with the committed lockfile. Report exact commands, failures, skipped platforms and measurements. Do not relax a lint, architecture check or CI gate to ship a change.

## Derived state and layout review

1. Name the source, owner, lifetime and invalidation event of every cache. Keep derived data immutable. Capture a generation and repository identity, and recheck the selected source when a worker completes. Do not use a path or row number alone as a cache key.
2. Keep the window root focused on routing and composition. Put list geometry, row rendering and interaction tests with the pane that owns them. Split by responsibility instead of file length. Avoid allocating geometry buffers inside visible-row callbacks.
3. A virtual list needs a parent with a definite size. Reserve room for fixed controls and notices, give the list the remaining space and allow it to shrink. Check narrow and scrolled states. A nonempty model alone cannot prove that a user can see a row.
4. Preserve relationships and disclose limits. Show an explicit partial state when some usable data survives a read error. Keep failure messaging above stale success and test a successful retry.
5. Treat performance evidence as scoped to the measurement. Check active and inactive mode costs, fragmented and contiguous inputs, and separate preparation latency from frame pacing. Document changes alongside the code.
