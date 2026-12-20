# gittsu Architecture

gittsu is structured as a modular Rust 2024 Cargo workspace (resolver 3) with strict unidirectional dependency boundaries.

## Workspace Dependency Diagram

```text
gittsu-app (composition root, binary `gittsu`)
├── gittsu-workspace (GPUI views, entities, task orchestration)
│   ├── gittsu-core (domain models, state transitions, GitBackend, GitOperations and forge traits)
│   └── gittsu-ui (theme tokens, reusable GPUI primitives)
├── gittsu-git (gix GitBackend reads + system git CLI GitOperations mutations)
│   └── gittsu-core
├── gittsu-github (blocking GitHub REST and OAuth device-flow ForgeClient)
│   └── gittsu-core
├── gittsu-platform (OS directories, folder picker, recent repositories, settings, Credential Manager)
├── gittsu-core
└── gittsu-ui
```

## Crate Responsibilities

| Crate | Type | Responsibility | Forbidden Dependencies |
| --- | --- | --- | --- |
| `gittsu-core` | Library | Domain models (`RepositoryId`, `RepositorySummary`, `RepositorySnapshot`, `BranchInfo`, `BranchSummary`, `CommitSummary`, `FileStatus`, `FileChange`, `DiffSide`, `HunkSelection`, `CommitMessage`, `DiffHunk`, `GitError`), the `GitBackend` (reads) and `GitOperations` (mutations) traits, `CancellationToken` / `OperationProgress`, pure `RepositoryState` transitions, the `forge` contracts (`GitHubRepo` and remote-URL mapping, `ForgeClient`, `CredentialStore`, redacted `AccessToken`), and feature-gated `MockGitBackend` / `MockGitOperations` / `MockForgeClient`. | `gpui`, `gix`, filesystem I/O, network, subprocesses, other gittsu crates |
| `gittsu-git` | Library | `GixGitBackend`: discovery, status, byte-exact diffs (clean-filtered), history, and branch lists via `gix`. `CliGitOperations`: every mutation through the system `git` executable, with progress parsing, cancellation, and error classification. The only crate allowed to spawn processes. | `gpui`, `gittsu-platform`, `gittsu-ui`, `gittsu-workspace`, `gittsu-app` |
| `gittsu-github` | Library | `GitHubClient`: OAuth device flow, account, repository list, branch pull request and combined checks over `ureq` with native TLS (Schannel). Tracks the rate limit and refuses requests until reset, revalidates responses with `ETag`, and keeps tokens out of errors and `Debug`. | `gpui`, `gix`, subprocesses and every workspace crate except `gittsu-core` |
| `gittsu-platform` | Library | Native OS interactions: application directories, folder picker, recent repositories, the `SettingsStore` (theme preference), the default clone folder, and `SecretStore` over Windows Credential Manager for the GitHub token. | `gpui`, `gix` and all other workspace crates |
| `gittsu-ui` | Library | Centralized design tokens (`Theme`, `ThemeColors`, `ThemePreference`, `Spacing`, `Typography`), stateless `RenderOnce` components (`Button`, `IconButton`, `Checkbox`, `Dialog`, `Notice`, `ProgressBar`, `SegmentedControl`, `StatusBadge`, `FileRow`, `EmptyState`, `LoadingState`, `ErrorState`), and the stateful `TextInput` entity. | All other workspace crates, `gix`, filesystem I/O |
| `gittsu-workspace` | Library | Application GPUI entities (`WorkspaceView`), repository session management, Changes/History views, virtualized diff viewer with hunk actions, commit panel, branch menu, dialogs, toolbar, keyboard actions, and background task lifecycle. Receives `Arc<dyn GitBackend>`, `Option<Arc<dyn GitOperations>>` and optional `ForgeServices` via dependency injection. | `gittsu-git`, `gittsu-github`, `gittsu-platform`, `gittsu-app`, `gix` |
| `gittsu-app` | Binary + Library | Composition root: CLI argument parsing, `tracing` initialization, platform paths, Git detection, concrete backend construction, the GitHub client and Credential Manager adapter when a client ID is configured, settings persistence, GPUI `application()` startup, keybinding registration, window creation, and clean shutdown. | Nothing may depend on `gittsu-app` |

## Ownership and boundaries

The composition root constructs `Arc<dyn GitBackend>` for reads and an optional `Arc<dyn GitOperations>` for writes. It also injects the folder picker and persistence callbacks. A missing or timed-out Git executable leaves the read backend usable. Keep OS and Git libraries behind these interfaces.

| Owner | Data and decisions | Lifetime |
| --- | --- | --- |
| `gittsu-core::RepositoryState` | Accepted snapshot, selected indices, derived counts and load status | One active snapshot, retained while refreshing the same repository |
| `workspace/session.rs` | Draft text and its revision pair, operation results, dialog focus and invalidation | Per repository within this window. Drafts are memory-only |
| `workspace/loading.rs` | Discovery, snapshot requests, lazy file and commit details, recent-record scheduling | Request generation and repository ID. Detail loads also follow selection and side |
| `workspace/git_actions.rs` and `workspace/git_actions/` | Shared operation lifecycle and focused staging, discard, commit, branch, sync and clone handlers | Dialog, branch or operation generation plus the captured target |
| `workspace.rs` and the pane modules | Keyboard routing, navigation, layout and delegated rendering in `toolbar`, `sidebar`, `changes`, `history`, `main_pane`, `status_bar` and `overlays` | One window |
| `gittsu-ui` | Control families under `components/` and text selection, composition and edit revisions in `text_input.rs` | GPUI handle or element |
| `gittsu-git` | Read policy, history cache, exact review identities, command policy, subprocess lifetime and diagnostics | One backend or command. Keep command construction separate from pipe handling |
| `gittsu-platform` | Native paths, dialogs and serialized replacement of settings and recents | Per-user files, shared by application windows |
| `workspace/github.rs` and `workspace/github/` | Account state, device-flow dialog, the active branch's GitHub link and pull request, clone picker list | Account, link and list generations plus the repository and branch key |
| `gittsu-github` | Rate-limit window and `ETag` cache keyed by URL and token fingerprint | One client per application |

## Motion ownership

The active loading ring uses GPUI timed SVG rotation. Its lifetime follows the rendered busy state. No application animation loop or additional Git polling is required. On cancellation, stop progress delivery while retaining the operation until the worker returns.

On Windows, `gittsu-platform` reads the system animation preference using `UISettings`. The application applies it to GPUI on startup and window activation. A failed query falls back to static controls. The UI crate owns transition timing and view-local interpolation. Only an unfinished transition requests another frame. Workspace state, repository reads and Git operations never wait for animation completion.

## Read lifecycle

Queue the active checkout before restoring GitHub sign-in. Resolve other recent repositories' display labels only when the repository menu opens. System Git detection runs independently after the workspace is created. A supported executable enables writes on the existing view without starting a second read. A missing executable leaves local inspection usable.

During initial loading, a bounded channel retains the latest phase. Apply progress and completion only to the matching repository and generation. Refreshes keep their existing snapshot visible. When the active identity and pinned root match, the worker can publish a verified branch and working tree before reading history. Share the immutable file list and gate mutations until history completes. Discovery with a different root waits for the normal identity handoff. A late completion cannot replace the selection or diff from a different request.

A folder picker captures the navigation generation and originating repository. Starting another picker, choosing a recent repository or opening a path supersedes it. Refreshes advance the snapshot generation independently. Returning focus from the native dialog can trigger a refresh before the picker callback arrives. Accept the folder if navigation is still current and no modal is open.

1. On activation, save the previous repository's draft and notice, invalidate open overlays and branch results, then restore the new session. Invalidate a pending discard on every refresh.
2. Increment the request generation before spawning work. Capture the identity and owned inputs. Use GPUI's background executor for blocking work. Release entity borrows before awaiting anything.
3. Accept a completion only when its generation and repository still match. For details also verify the requested selection. Dropping an old task cannot guarantee an already running worker stopped.
4. Apply the accepted result and recompute selected indices and counts together. Schedule recent-path persistence only after a successful open. A refresh may retain the old view for browsing while it runs. Block writes until authoritative state returns.
5. Represent failure explicitly. An unavailable history or upstream has its own state. A repository load error must never produce a clean working tree. Retain only the latest successful history cache entry keyed by worktree, full HEAD ID, symbolic HEAD name and ref fingerprint.

## Live refresh ownership

- `gittsu-core` defines the optional `GitBackend::watch_repository` contract. A timestamped `ChangeSignal` is a hint to read. It cannot authorize a write or directly modify an accepted snapshot.
- `gittsu-git/src/watch.rs` owns native subscriptions, bounded event batching, Git exclusions and teardown. Register on the load worker after discovering the root and before reading the first snapshot. Dropping the handle only requests shutdown. Native cleanup stays on the worker.
- `workspace/live.rs` owns the active listener and a single pending refresh. It compares repository identity and subscription generation separately from snapshot generation. An event observed before the latest read started is already covered even when the debounce delay delivers it later.
- `workspace/loading.rs` shares one path for automatic, post-operation and manual reads. A busy read or write keeps at most one follow-up. Switching repositories drops the old listener. Preserve the selected immutable commit detail on refresh, and reload working files unless the automatic refresh excludes the selected path and rename source and the snapshot confirms unchanged file state, branch and commit review.
- Automatic updates invalidate discard confirmations and wait for branch, clone and GitHub sign-in dialogs to close. They do not impersonate manual refresh activity. See [watcher constraints](GIT_BACKEND.md#live-local-changes).

## Write lifecycle

| Phase | Required invariant | Regression to exercise |
| --- | --- | --- |
| Begin | Require operations support and a free write slot. Validate current load state and action-specific preconditions in the handler as well as the button | Trigger two commands before the first refresh finishes |
| Review | Capture repository, generation, side and the data the user approved. Isolate modal shortcuts and focus | Open discard, use Ctrl+O, switch programmatically and try to confirm |
| Revalidate | Check the current worktree or index and destination immediately before mutation. Fail closed on uncertainty | Edit a line without changing its hunk header, replace an index entry, or redirect a push remote |
| Execute | Pass owned inputs and `OperationContext` to a worker. Publish only complete output from locations the operation owns | Cancel a clone while another writer adds an unrelated file |
| Complete | Check operation generation. Send feedback to the originating repository. Clear only the submitted draft revision. Refresh an active target after success, failure or cancellation | Type a new draft or switch repositories while a commit runs |

A reviewed hunk uses a content digest and Git's index lock. Discard rechecks the index, paths, status and on-disk contents, then restores and cleans in separate commands. That sequence cannot provide a filesystem transaction. A push binds the configured target and current tip to an explicit destination ref. See [Git backend](GIT_BACKEND.md) for limitations, cancellation semantics and recovery.

## Derived views

- `workspace/sidebar.rs` owns the available space and tab switch. `changes.rs` owns file rows and the commit panel. `history.rs` owns the history viewport, graph presentation and badges. `commit_detail.rs` owns the inspector and file selection. The Git adapter prepares per-file previews with shared immutable lines. Changing files reuses the detail, invalidates the old split projection and uses the selected hunks for both layouts. Both virtual lists need a definite viewport after headers and notices take their share.
- `gittsu-git` orders visible commits and supplies partial-history reasons. The snapshot worker builds the pure core graph, reusing it only for the same repository and shared history allocation. Publish the snapshot and geometry together after checking identity and generation.
- `diff_viewer/unified.rs` indexes hunk starts. `diff_viewer/split.rs` indexes contiguous context and edit ranges. The workspace starts split preparation on demand, outside render. Accept it only for the same repository, diff generation and shared hunk allocation. Reuse the result across mode toggles and invalidate it when the source changes.
- `gittsu-core::syntax` is a pure line lexer for 21 languages. `SyntaxIndex` stores only the lexer state at the start of each hunk line, tracking the old and new sides separately so block comments and multiline strings carry across lines. The workspace builds it when the selected hunks change: synchronously up to 2,000 lines, otherwise on a worker accepted only for the same repository, diff generation and shared hunk allocation. Visible rows tokenize their own text from the stored state, so no tokens are retained for off-screen lines.
- `gittsu-core::filter` and `RepositoryState` own list filtering. The state keeps the indices that pass each filter, counts for the shown files, and keyboard navigation over shown rows only. It recomputes them when a snapshot or filter changes, never per frame. `workspace/filters.rs` owns the fields and keeps their text per repository session.
- `gittsu-core::search` finds matches in shared diff hunks. `workspace/find.rs` runs it on a worker for each query and accepts the result only for the same find generation, diff generation, repository and hunk allocation. A changed diff drops results at once and searches again. Visible rows look up their matches by line, and `diff_viewer/text.rs` merges them with syntax tokens into non-overlapping highlights.
- `workspace/github.rs` maps the active branch to GitHub after a snapshot is accepted. A worker reads the remotes through `GitBackend::load_remotes` and picks the push remote, then `origin`, then the only GitHub remote. Only when signed in, and only for a named branch on a GitHub remote, the same worker asks for the open pull request and its combined checks. Results apply only for the same link generation, repository and branch key. Live refreshes of the same branch reuse the result. A manual refresh or an account change looks again. After a restore that could not reach GitHub, a manual refresh also asks for the account login. A rejected token signs out and removes it from Credential Manager. Browser links need no sign-in, only the mapped remote.
- `toolbar.rs` displays the snapshot sync action, measured count and in-flight progress. `status_bar.rs` owns repository activity, relative timestamps and expandable operation feedback. Session changes preserve results per repository. `main_pane.rs` owns both diff layout controls.

## Resource boundaries

- Keep shared collections in `Arc<[T]>`. Virtualize files, history, branch choices and diff lines. `DiffRows` indexes hunk starts and formats visible rows on demand. Avoid repository-wide scans on every frame or keystroke.
- Bound file conversion, commit previews, subprocess output and incomplete progress lines. Display when results are capped. Measure row preparation separately from rendering and I/O.
- Serialize background preference and recent-path writes in request order. Lock a stable sibling across the read, update and same-directory replacement. Propagate existing-file read errors.
- Retain native path identity at every boundary. Only display strings can be lossy. Use structured operational telemetry and filter diagnostics before presentation.

## Milestone 0.4.2 design

1. Separate an explicit first open from a read of a known root in `workspace/loading.rs`. Only the former may discover ancestors. Bind session state, recents and the watcher to the accepted canonical root. Refreshes, retries of a known root and reopening a saved root must fail if that worktree disappears. Preserve the failed target for recovery and block writes.
2. Carry commit review data and independent upstream and push comparisons through pure core models and injected traits. The Git adapter computes and validates them on workers. Workspace handlers capture the accepted review and draft revisions together. See [Git invariants](GIT_BACKEND.md#milestone-042-design).
3. Keep `workspace/git_actions.rs` as the shared operation coordinator. Move staging and hunks, discard review, commit, branches, sync and clone into focused child modules. Keep public entry points stable. Share the write slot, generation checks, cancellation, progress, session feedback and refresh scheduling. Keep dialog and picker invalidation scoped to their own requests. No new dependency edges.
4. Carry event scope through `workspace/live.rs` and pending reads. Merge uncertainty conservatively, even if a later event has a more recent timestamp. Never reuse a stale worker completion. Manual refresh remains a full recovery path.

## Extending the application

Start with the read or write contract and the state transition in `gittsu-core`. Define which changes invalidate the action, who owns temporary data and what can already have succeeded when an error arrives. Implement Git policy inside the adapter, inject through the composition root and wire the action and disabled reason to the same guard. Keep reusable presentation in `gittsu-ui`.

The [architecture tests](../crates/gittsu-app/tests/architecture.rs) use Cargo metadata to check allowed first-party, GPUI and Git dependencies, including build dependencies. Source checks recurse through nested modules for subprocess calls and literal feature colors. These are textual guardrails. Review aliases, side effects and callback ownership manually. New crates require an explicit dependency decision and test update.

Follow the [coding standards](CODING_STANDARDS.md) and [testing strategy](TESTING_STRATEGY.md) before changing a contract or a release gate.

## Conflict resolution plan and specification

Goal: fix a conflicted working copy in a Windows IDE, then explicitly stage one saved resolution. Git owns merge state. The same workflow applies to unmerged entries left by rebase, cherry-pick, revert or stash. No automatic choice of side, commit, continue, abort or change to fast-forward pull policy.

1. Detect conflicts in the existing snapshot worker. Unmerged index stages take precedence over ordinary status, including deleted files. Count each path once, separately from staged changes. Marker text alone does not indicate a conflict. Preserve normal changes and the active draft.
2. Show the selected path, unresolved state, instructions and recovery in Changes instead of an ordinary two-way diff. Preserve History. Skip ordinary diff work for conflicts. Disable bulk actions over conflicted selections and exclude unsafe row and context actions. Commit stays blocked while any conflict remains.
3. Inject a Windows executable picker through workspace services. On explicit user action choose a trusted installed IDE outside the checkout. Validate selection, repository identity and reviewed index before opening a regular file as a single argument without a shell. Cancel silently. Never launch a file association or execute a repository-supplied command. Opening or saving cannot trigger staging.
4. Route Mark resolved through the existing serialized operation lifecycle. Check root, HEAD, index, unmerged path and saved text. Reject missing files, links, submodules, binary content, files over 1 MiB and remaining conflict markers. Use Git filters and an isolated copy under the index lock. Recheck before publication. Never overwrite the working copy. Unsupported cases require external Git resolution and refresh.
5. Refresh after writes and use existing watcher notifications for external resolution. Keep the conflict visible on rejection. After the final resolution review staged content and finish the originating operation manually. A resolution identical to HEAD may have no staged diff.
6. Validate with disposable Git merges, mixed changes, stale evidence, marker rejection, cancellation and lock contention. Exercise actual GPUI selection, disabled shortcuts, editor handoff and explicit staging. Verify the workspace gates. Native editor behavior depends on the chosen IDE supporting a positional file argument.
