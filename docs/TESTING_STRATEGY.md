# Testing Strategy

gittsu uses layered automated testing to verify domain logic, real Git correctness, UI interaction behavior, and architectural integrity.

## Test Layers

### 1. Domain Unit Tests (`gittsu-core`)
Fast, pure, deterministic tests verifying:
- Repository snapshot loading transitions and `LoadState` modeling.
- Clean working tree representation (zero changed files).
- Modified, added, deleted, renamed, untracked, and conflicted file status representation.
- Independent staged and unstaged status coexistence on the same file.
- Selection preservation across refreshes when the selected file still exists.
- Selection invalidation when the selected file disappears after refresh.
- Failure state transitions never producing a misleading clean-repository state.
- Deterministic `MockGitBackend` fixtures with per-repository call recording.
- Forge contracts: GitHub remote mapping for HTTPS, `ssh://`, `git://` and scp-style URLs with and without `.git`, rejection of lookalike hosts and malformed paths, the upstream-then-origin-then-unique remote choice, encoded branch links, and redacted `Debug` for tokens, device codes and remote URLs.
- Syntax lexing: sorted keyword tables, language detection, token kinds per language family, comment and string state carried across lines on each diff side, char-boundary safety for every language and starting state, and the overlong-line limit.

### 2. Real Git Integration Tests (`gittsu-git`)
Test Git commands run inside disposable directories with isolated configuration (ignoring user global/system Git config via `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL` pointing to a temporary file).

**Prerequisite:** `git` CLI installed on `PATH` for fixture creation (the `gix` backend itself does not shell out to `git`).

Covered scenarios:
- Repository discovery from root and nested subdirectories.
- Invalid or non-repository path returning `GitError::RepositoryNotFound` / `InvalidRepository`.
- Clean working tree.
- Untracked files.
- Unstaged modified files.
- Unstaged deleted files.
- Staged additions/modifications.
- Simultaneous staged and unstaged changes on the same file.
- Unborn branch (fresh `git init` with no commits) and detached `HEAD`.
- Compare porcelain status plus bytes of the index, HEAD, main branch ref, configuration and selected tracked and untracked files before and after inspection.
- Staged and unstaged diff sides of a partially staged file computed independently.
- Remote fetch URLs listed in name order with `.git/config` bytes unchanged.
- Packed remote refs, symbolic aliases and nested tags keep their labels. An unchanged refresh reuses history, moving a ref updates the labels, and a broken target reports partial history until repaired.

`gittsu-github` runs `GitHubClient` against a scripted local HTTP server, one reply per connection, with no network access. Tests cover every device-flow outcome including `slow_down`, `ETag` revalidation with `304` reuse, cache entries scoped to the token, refusal until an exhausted rate limit resets, status mapping (401, 404, 403 with an empty limit, 429, 500), HTML error pages and malformed JSON, unreachable hosts reported without the URL, encoded pull request heads, combined statuses and check runs, and bounded pagination. Each test checks a synthetic token marker is absent from errors and `Debug`.

`gittsu-platform` round-trips a disposable Windows Credential Manager entry (`gittsu-test`, removed even when an assertion fails) and checks that errors never echo stored bytes.

`tests/cli_operations.rs` exercises `CliGitOperations` against sandboxed repositories with an isolated global config (`GIT_CONFIG_GLOBAL` pointing at a temporary file, `GIT_CONFIG_NOSYSTEM=1`) and local bare remotes, so no network or user configuration is involved:
- Staging/unstaging files (including glob-like names such as `new file [1].txt`) and unstaging before the first commit.
- Staging and unstaging single hunks; refusing stale hunks; `core.autocrlf=true` diffs and stages clean content (regression test for the CRLF false-diff bug).
- Discard keeps staged content and ignored files.
- Commit summary/description; empty message and nothing-to-commit errors.
- Branch create/list/switch, invalid names, switching refused over conflicting local changes.
- Clone, push, fetch, fast-forward pull, publishing a new branch, switching to a remote branch.
- Diverged pull and outdated push rejected as `SyncRejected`; push without a remote.
- Clone into a non-empty folder refused; failed clones clean up.
- Cancellation of a hanging remote operation (`GIT_SSH_COMMAND` that sleeps) returns promptly with `OperationCancelled`.
- On Windows, hold Git open on stdin through a cancellation interval, then verify that process exit wakes a longer bounded wait. A successful exit still wins over late cancellation.

Unit tests cover Git version parsing, progress-line parsing, error classification, stderr buffering, and pathspec batching.

### 3. Headless GPUI Component & Workspace Tests (`gittsu-ui` & `gittsu-workspace`)
Executed with GPUI 0.3.0's `test-support` feature (`#[gpui::test]` and `TestAppContext`):
- `gittsu-ui`: component rendering, disabled button click suppression, keyboard focus tracking, action dispatch, empty states, loading states, and error states.
- `gittsu-workspace`: Changes/History tab switching, file and commit selection, repository switching, deterministic stale-result rejection (using channel/barrier synchronization rather than arbitrary `sleep`), loading/failure state transitions, and refresh selection preservation.
- `gittsu-workspace` with `MockGitOperations`: staging checkboxes and stage-all, operation serialization and post-operation refresh, typing a commit message (simulated keyboard input) and committing, failed commits keeping the message, discard confirmation (cancel, Escape, confirm), hunk buttons and the Unstaged/Staged toggle, push success and rejection details in the bottom status bar, cancelling a fetch, branch menu switching and new-branch validation, the clone dialog deriving its destination and opening the clone, read-only behaviour without Git, and persisting the appearance preference.

> **Limitation:** Headless GPUI tests verify element tree construction, state transitions, focus, and action dispatch. They do not verify GPU shader output, native DirectX presentation, DPI scaling, or OS screen-reader integration.

### Rendered behavior gates

Exercise GPUI controls through their actual click or keyboard paths. Inspect bounds after layout and interact with a non-default row. A test that only reads the cache or selected mode misses a collapsed viewport.

| Area | Regression coverage |
| --- | --- |
| History | Verify that graph width follows each row and click the second row. At minimum width with the limit notice, eight lanes and a long ref, measure usable subject space, toggle Full graph and Compact, then scroll to row 200 and select it. Check that adjacent rows meet at the same pixel during fractional scrolling and that lane labels clear the rails. Check rail coordinates and contrast on normal, hover and selected surfaces in both themes. |
| Git traversal | Use disposable Git repos for an ancestor tip, merges, a changed tag at the same HEAD, a malformed ref, and 200 versus 201 commits. Include unmerged local tips and a branch outside the sample. Verify that every row after HEAD has an incoming rail, merge sides rejoin the mainline, and off-page parents continue to the bottom. Expect partial results to be identified. |
| Context menus | Right-click the open commit header and the second inspector file in a constrained window. Check selection, path copying, read-only actions and the diff path menu. Verify Explorer receives native drive and UNC paths, with a bounded folder fallback for missing files. |
| Commit inspector | Use two paths with identical basenames and distinct content. Verify per-file and total counts, an omitted tail and change kinds against a temporary repository. With a long body and constrained width, measure the second row and path header, click the row, switch to Split and refresh. Check the selected content and reuse of the same commit detail. |
| Sync activity | Exercise Fetch, Pull and Push from unknown to measured progress. Check that the track and Cancel stay within the original toolbar bounds, including reduced motion. Click Cancel, verify the token and cleared percentage, then verify the idle action returns. |
| Motion and contrast | Advance the GPUI test clock through a progress update and enable reduced motion mid-transition. Verify immediate completion. Measure text on normal, elevated, hover, selected and diff surfaces in both themes. Check root-only font inheritance and prohibit literal text sizes. |
| Menu edges | At 900 x 460 with the widest sidebar, verify branch menu bounds and select a remote branch. Check that the menu closes and the selected branch reaches the backend. |
| Header menus | Open each selector and the hamburger menu. Verify the overlay spans the workspace below the toolbar and disappears on an outside click. |
| History refresh | Add a branch, lightweight tag and annotated tag at the same commit after the initial load. Verify all labels survive ref resolution and cache invalidation. |
| Git command output | Feed oversized and repeated chunks across the diagnostic buffer boundary. Check exact tail order, progress redraw handling, cancellation and failure reporting. |
| Repository picker | At 900 x 460, filter 20 checkouts by owner and name, measure the matching row and its text, then click the last checkout. Check no matches, Escape, reopening with an empty filter, and Add > Clone. Keep Add > Open Local Repository available above the scrolling list. |
| Open Repository | Click the welcome button with an injected nested folder and a real temporary Git checkout. Verify the discovered root, snapshot and live edits. Exercise the repository menu with 20 entries at 960 × 480, the app menu, Ctrl+O and cancellation. Interleave a refresh before picker completion. A later explicit selection must win even after navigating back to the origin. |
| Compact workspace | Check the commit label bounds at minimum sidebar width with a long branch. Click Fetch when synchronized and Push when ahead. Check badge visibility, success in the bottom bar, expandable errors, dismissal and a fork already containing HEAD. Verify the status bar has no diff switch. Click Split in both file and commit headers. |
| Diffs | Check visible rows in both modes, pairing and padding, an insertion of 200,000 lines, no eager split index, mode reuse and invalidation during a repository switch. A small known-language diff is highlighted in its first frame. A large diff renders plain, indexes on a worker and drops a result made stale by a selection or repository switch. |
| Filters | At 900 × 460 with the narrowest sidebar, type into the Changes filter, measure the shown rows below the field and header, click a non-default match and verify selection. Check that the header checkbox and Discard touch only shown files, the filter survives refresh, Escape clears it and each repository keeps its own text. In History, verify that subject, author and SHA prefix filters hide the graph and report loaded matches. |
| GitHub | Use `MockForgeClient` and an in-memory credential store. Assert no recorded request while signed out or for a non-GitHub remote. Drive sign-in through the app menu: code shown, Copy Code fills the clipboard, Open GitHub opens the verification page, polls wait for the interval and `slow_down`, Cancel stops polling, denial offers Try Again, success saves the token. At 900 × 460 measure the pull request badge, click it and the branch-menu links and check the opened URLs. A live refresh reuses the lookup and a manual refresh repeats it. A rejected token at restore or during a lookup signs out and clears the store. A rate limit keeps the sign-in, and a network failure at restore keeps it until a manual refresh names the account. A local file change while the sign-in dialog is open waits until the dialog closes, so polling continues. A late lookup after a repository switch, or with an older generation, never changes the shown pull request. The clone picker lists, filters and fills the URL and destination. |
| Find in diff | Open with Ctrl+F, type, and step with Enter, Shift+Enter, F3, Shift+F3 and the bar buttons, including wrapping. Verify that each current match row is laid out below the bar in Unified and Split. Escape returns focus to the diff. Switch files while a search is queued and expect only results for the new diff. |
| Activity | Verify failed refresh overrides earlier success, retry restores activity, clone records the destination, and repository switching restores the correct session. |

### 4. Regression matrix for changes to repository operations

| Scenario | Must prove |
| --- | --- |
| Local notifications | Burst saves produce one update. Ignore untracked build output and read-only access. Exercise external add, commit, tag, rename, deletion and separate linked-worktree metadata |
| Live scheduling | Check stale timestamps, a clean checkout receiving its first file, preserved drafts, listener replacement, dialog deferral, discard invalidation, disconnect retry and no healthy idle scans |
| Two worktrees share a relative filename | Modal shortcuts cannot retarget discard. Switching or refreshing invalidates review. Check recorded repository IDs and zero writes |
| Same hunk header, changed bytes or competing index writer | Staging and unstaging reject stale input. Compare the actual index, including when the last line has no newline |
| A separate writer adds a note while clone runs | Wait for observable private clone metadata. Cancel and verify the independent note survives |
| Fetch upstream differs from push remote | Compare tips of both disposable remotes. Reconfigure the destination mid-review and expect refusal. Select a branch with a duplicate short name |
| A commit finishes after more edits or a switch | Submit and edit before releasing GPUI callbacks. Preserve the newer draft and deliver feedback to the original repository |
| Unreadable storage or concurrent updates | Preserve the original bytes on error and retain unrelated settings across writers |
| Large or missing data | Cover history reuse and invalidation, a missing tracking ref, aggregate preview omissions, virtual row boundaries and bounded output without a newline |
| Input and focus | Cover IME composition, UTF-16 ranges, grapheme deletion, multiline clipboard actions, disabled and mixed checkboxes, forward and reverse Tab and restored focus |
| Sensitive text | Use synthetic markers in URLs and diagnostics. Verify user-facing messages and debug representations before sharing errors |

Use disposable directories and local remotes. Keep mutations out of the developer checkout. Use synchronization or observable state with a timeout for races. A regression must assert the desired final state and the data that must remain untouched.

#### Milestone 0.4.2 acceptance matrix

| Scenario | Required evidence |
| --- | --- |
| Root loss | Open a subfolder of a nested repository, then move its Git metadata aside. Refresh, reopen from recents, request details, subscribe and attempt writes. Require errors and unchanged parent HEAD, index and file bytes. Restore metadata and retry. Include a linked worktree. |
| Stale commit | After snapshot acceptance separately change the tip, switch branches at the same tip and restage different bytes under identical status flags. Include unborn HEAD. Submit through the button and shortcut. Assert no extra commit, unchanged external index and preserved draft. Refresh, review and retry once. |
| Completion | Switch repositories or edit the message during submission. Exercise hook refusal, late cancellation and failed ID lookup after success. Check actual history, notice, draft revisions and refresh target. |
| Fork | Use local upstream and fork remotes. Cover upstream ahead with fork current, upstream current with fork behind, both directions pending, different branch names, missing refs and capped comparisons. Verify toolbar action, pill, status text and destination. Check untouched refs after a push. |
| Action lifecycle | Drive stage, unstage, hunk, discard, commit, branch, sync and clone through workspace controls. Check duplicate submission, cancellation until completion, stale dialog results and recovery after errors. Assert recorded calls and resulting selection, focus and notices. |
| Watch and diff | Exceed 256 ignored paths without notification loss and expect no extra snapshot. Mix in a tracked path under an ignored directory and require refresh. Count diff loads for unrelated edits, same-status selected rewrites, rename, metadata, overflow, manual refresh and writes. Queue events during a read and switch selection before completion. |

### 5. Architecture and automation

The [architecture suite](../crates/gittsu-app/tests/architecture.rs) checks normal and build dependency edges, inherited workspace lints, recursive feature colors and subprocess placement. It confirms nested workspace modules are included and checks presentation-only panes for direct projection, task and I/O calls. These textual checks cannot prove that every render function is pure.

Run from the workspace root in this order.

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo build --release -p gittsu-app --locked
```

CI also builds public docs with `RUSTDOCFLAGS=-D warnings`. A second Windows job runs `cargo +1.100.0 check --workspace --all-targets --locked` to verify the minimum Rust version against the locked dependencies. GPUI 0.3.0 and its macros use `std::mem::DropGuard` and `str::trim_prefix`, both stable since Rust 1.100. Keep the job and workspace minimum in sync when changing dependencies.

gittsu targets Windows only for now, so CI has no Linux or macOS jobs. A job definition alone is not a passing result. The size-optimized profile is opt-in only.

### 6. Desktop and performance checks

Run `./scripts/smoke.ps1` on Windows after the release build, or request a manual CI run. The default fixture uses an isolated profile and 500 untracked files. Use `-Files 10000 -DelayMs 10000` for a larger run. A graphical desktop and working GPUI renderer are required.

For 0.4.2 require a bounded successful exit and the correct recorded recent path in both modes. The visible run must fail if either the first workspace or loaded repository frame callback is absent. Run `./scripts/smoke.ps1 -Hidden -LiveChanges -DelayMs 7000` separately. A hidden window may receive no frame callbacks. Require the live snapshot change and report unavailable frame evidence explicitly. Keep the visible run as a separate gate.

Run `./scripts/smoke.ps1 -LiveChanges -DelayMs 7000` to edit a new file 50 times after the initial repository opens. The check reads the app's debug snapshot counts and requires the added file to appear without a refresh action. Record the number of reads including startup. This checks the native event path. The live_refresh integration test creates two files in a real temporary checkout, clicks the second row and checks the updated diff after an external rewrite. Headless GPUI tests verify acceptance, selection and draft behavior.

Manually verify high DPI, resizing, scrolling, keyboard focus indicators, first commit, cancellation and retry. With a native screen reader check announcements for labels, checked, mixed, unchecked and disabled states. Record OS and reader versions. A headless test or timed launch cannot verify those announcements or GPU output. See [performance](PERFORMANCE.md) for the release example and measurement boundaries.

### Conflict resolution regression matrix

| Scenario | Required evidence |
| --- | --- |
| Real merge with content and modify/delete conflicts | Both paths remain conflicted even when the second working copy is missing. Ordinary stage and unstage reject the unmerged path. |
| Saved text and staged output | Reject remaining marker lines, NUL, invalid UTF-8 and excess size. Check the filtered blob. Stage only the chosen path, preserving another conflict and unrelated index content. |
| Stale or blocked resolution | External staging, a competing index lock, cancellation and replay after success must fail without removing another writer's lock. |
| GPUI Changes at 900 by 460 | Measure row and usable width, click the second file, jump to a conflict, check bulk and context actions, and verify separate editor and resolution calls. |
| Picker lifecycle | Ignore cancellation and changed selection. Queue live notifications during selection and restore normal display after external resolution. |
| Manual Windows release check | Open a disposable merge in a trusted IDE with a path containing spaces. Save, retry with markers, then remove markers and stage. Verify the reviewed result in Git. Check Change IDE and a repository switch with a picker open. |

### Startup regression checks

- Verify the workspace accepts the local snapshot without system Git and enables writes after successful detection without a new snapshot request.
- With two known GitHub repositories, resolve only the active label at startup. Opening the repository selector resolves the second label.
- Compare snapshots with and without phase reports in a real checkout. Verify index, branch, status, revalidation and history ordering. Exercise repository switching and stale completion.
- Time a first launch after restart or resume separately from warm launches. Record the last visible inspection step if loading stalls. Hidden smoke checks snapshot acceptance and cannot establish visible frame latency.
- In a constrained GPUI viewport, select the second verified change while history loads. Assert that writes remain blocked, unrelated roots are rejected, and final history selects its first commit without moving the file selection.
- Check isolated saved-repository startup as well as explicit-path startup. Record verified status separately from complete snapshot acceptance. Require the complete snapshot for hidden smoke success.

### Staged branch switch regression matrix

| Scenario | Expected behavior |
| --- | --- |
| Partially staged file and local or remote branch selection | Focus Stay. Stay and Escape issue no operation. Bring changes switches to the selected destination once. |
| Create branch from HEAD or History | Validate the name first. Require confirmation before creating or switching and preserve the selected starting commit. |
| Unstaged changes only | Switch directly using Git safety checks. |
| Refresh while deciding, or external restage before the command starts | Invalidate the dialog or reject the stale review. Leave the branch and local edits intact. |
| Real switch with staged and unstaged edits to the same file | Check the destination branch, index blob and working file independently. Verify an overlapping switch is refused. |
