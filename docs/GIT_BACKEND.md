# Git backend architecture

## Contracts

`gittsu-core` defines two thread-safe contracts injected by `gittsu-app`. The workspace uses those contracts for both production and recording mocks.

| Interface | Methods | Owner |
| --- | --- | --- |
| `GitBackend` | `discover_repository`, `watch_repository`, `load_snapshot`, `load_file_diff`, `load_commit_detail`, `load_branches`, `load_remotes` | `GixGitBackend` |
| `GitOperations` | `open_conflict`, `resolve_conflict`, `stage_paths`, `unstage_paths`, `apply_hunk`, `review_discard`, `discard_changes`, `commit`, `create_branch`, `switch_branch`, `fetch`, `pull`, `push`, `clone_repository` | `CliGitOperations` |

The final snapshot includes recent history. The progress callback can expose the same verified change list with `CommitHistory::Loading` before history traversal starts. No change list is emitted before index and HEAD revalidation. Each read opens a worker-local `gix::Repository`. Only immutable results and a mutex-protected single-entry history cache are shared. The cache key includes the worktree root, full HEAD object ID, symbolic HEAD name and sorted pairs of peeled object ID and full ref name for branches, remotes and tags. Each scan reuses one packed-refs buffer for peeling and retains symbolic aliases under their original names. A failed ref scan bypasses the cache and reports incomplete labels alongside usable history. Failures remain retryable.

On a cache hit the backend reuses the shared history. On a miss it looks up labels by object ID only for commits in the sample. An external change to history behind an unchanged tip, such as deepening a shallow clone, may require reopening the app.

## Reading status and previews

- Discover a non-bare worktree and distinguish named, unborn and detached HEAD. Preserve the separate `staged` and `unstaged` fields, including conflicts. A failed read yields an error. Never substitute an empty snapshot.
- `DiffSide::Staged` compares HEAD with the index. `Unstaged` compares the index with clean-filtered working bytes. Use Git attributes and line-ending conversion, symlink targets and actual bytes including a missing final newline. External filters can run during conversion.
- Keep native paths throughout. Convert reversibly for Git, including UNC and verbatim (`\\?\`) prefixes. Reject invalid or unrepresentable paths before mutation. Use display strings solely for rendering.
- Cap each blob or converted file side at 1 MiB. The converter reader takes at most the limit plus one byte. Binary and oversized inputs produce explicit placeholders.
- Walk from HEAD through every parent, preferring newer commits. Use local branches, remote branches and tags as labels. Starting at a single tip keeps every sampled commit connected to HEAD, even with many old local branches. Sample up to 200 summaries and probe one more entry before reporting truncation. Order children before parents, visiting ready merge sides before resuming the first parent. Inspect a merge against its first parent. Exclude directory tree entries before counting paths or applying limits. Return all changed file paths but preview only the first 50 files with aggregate input budgets of 8 MiB and 200,000 lines. Include an omission message when the preview is cut short. Keep change kinds aligned with the full path list and store per-file previews in that same order up to the budget. Share immutable line arrays with the combined preview. Never infer file boundaries from displayed hunk headers. Omitted files remain selectable and explain the limit. Aggregate line counts cover previewed text only.
- `load_remotes` lists remote names with their effective fetch URLs, in name order, from configuration only. It never contacts a remote and leaves the configuration file unchanged. A remote whose configuration cannot be resolved is left out. URLs can embed credentials, so `RemoteInfo` redacts them from `Debug` and nothing logs them. The workspace maps them to a GitHub repository on the same worker and keeps only `owner/name`. The default implementation returns no remotes.
- Read upstream tracking offline. Count commits separately in both directions with a 10,000-commit threshold. `Tracking::Unknown` covers unresolved refs and traversal failures. `Tracking::Capped` marks an exceeded threshold. Avoid presenting either case as an exact count. When a push would target a different remote or branch, compare HEAD against its local remote-tracking ref before offering Push. If that destination already contains HEAD, offer Fetch for the pull upstream. Suppress unverified destination counts. This requires no network read.

## Live local changes

The [GitHub Desktop app store](https://github.com/desktop/desktop/blob/development/app/src/lib/stores/app-store.ts) describes refreshing the selected repository on focus. Git's [filesystem monitor](https://git-scm.com/docs/git-fsmonitor--daemon) uses native notifications to track changes and reduce repeated scans. gittsu listens directly through [notify](https://docs.rs/notify/9.0.0/notify/) and leaves the user's Git configuration unchanged. No additional Git daemon, remote fetch or periodic status scan is required for a healthy local subscription.

Watch the worktree recursively, adding the Git directory and common directory when outside an already watched root. This covers a linked checkout's private index and shared refs. Disable symlink following and request change events only. Drop object-store writes, reflogs, temporary Git locks and commit-message scratch data. Do not ignore arbitrary working files by extension or directory name.

A worker waits for 150 ms of quiet, with a 900 ms deadline from the first event during continuous activity. It drains chunks starting at 256 distinct paths and checks the index and ignore rules outside the callback lock. A bounded queue holds up to 4,096 paths while the worker checks earlier chunks. Known tracked paths, Git metadata, ambiguity, overflow and rescan notifications request a new snapshot. [Windows documents that buffer overflow can invalidate the event list](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw). A one-slot channel carries the latest timestamp and optional complete worktree paths. A replaced hint, relevant drained chunk, unknown scope or metadata event invalidates the selected diff conservatively.

If registration fails or the stream closes, retry with a refresh after 15 seconds. On window activation, reconcile when the last read started at least two seconds ago and no dialog is active. Network and virtual filesystems can silently omit notifications even after successful registration. Manual refresh remains available. External changes on a server require fetching the remote.

## Write policy

Every mutating method receives an `OperationContext`. A discard review is a separate read. Run the CLI from the intended worktree with literal pathspecs. Send native NUL-separated paths on stdin where supported. Pass arguments directly through `Command`. Clear inherited repository and index overrides before applying explicit adapter settings.

| Action | Preconditions and effects |
| --- | --- |
| Stage or unstage files | Use `git add` or path-limited `git reset`. Unstaging works on an unborn branch. Whole-file actions operate on current file contents |
| Stage or unstage one hunk | Require a review digest for the modified file. Bind path, repository, side, index ID and mode, and bytes on both sides. Match the hunk index and header too |
| Discard | Capture the approved paths and status, worktree identity, index contents and file bytes. Recheck before writing. Refuse conflicts, directories and unsupported paths. Restore tracked changes from the index and clean selected untracked paths in batches |
| Commit | Require staged entries, no unresolved conflicts and a nonempty summary. Send the message through stdin. After success report the observed HEAD, since a hook can move the current branch. If lookup fails, confirm success and direct the user to History |
| Branches | Validate names. Preserve the remote prefix and switch with an explicit tracking ref. Avoid forced switches |
| Fetch and pull | Fetch updates remote-tracking refs. Pull uses fast-forward only with rebase disabled. Handle divergence outside the application |
| Push or publish | Resolve the push remote independently of fetch using Git configuration. Check the reviewed tip, branch, destination, URL fingerprint and policy again. Pass one full source and destination refspec and disable automatic tag following. Set upstream on publication |
| Clone | Clone to a new private sibling directory. Publish the completed worktree by rename only after checking the destination again. Cleanup is confined to the private staging area |

### Switching with staged changes

Every branch switch, including creation from HEAD or a selected commit, carries the snapshot review. Immediately before starting Git, verify the canonical checkout, HEAD, branch and semantic index entries against that review. A mismatch returns stale content and the workspace refreshes. The check does not lock out external writers during Git execution.

Bring changes runs the normal non-forced Git switch. Git carries compatible working-tree and index changes together and refuses conflicting edits. If a staged version already matches the destination, Git may show no staged difference there. Never stash, reset, restage, discard or commit to force a switch.

### Conflict resolution

The snapshot worker reconciles status with all nonzero index stages. A missing working copy can still be unmerged. Multiple stages count as one conflict. A file containing marker-like text with only a stage-zero entry remains an ordinary file.

**Open in IDE** validates the snapshot review, the path's unmerged entries and the canonical working copy. The adapter launches the selected executable directly with one absolute file argument. Success means Windows accepted the launch. A running editor, a successful save or the absence of markers alone never proves resolution.

**Mark resolved** reserves the same index lock as hunk staging. It rechecks repository, HEAD, branch, index stages and file type. It reads up to 1 MiB plus one byte, requires UTF-8 without NUL, checks standard and diff3 marker lines and consults Git's `conflict-marker-size` attribute for shorter markers. It stages one literal path into the private index with Git's normal filters. It verifies the resulting stage-zero blob, rereads the saved bytes and reviewed state, and publishes only after a cancellation check. Rejection leaves the real index and working copy untouched. Git may have written an unreachable object. Cooperative writers respect the index lock, external editors do not.

Marker checks are conservative. Literal marker lines, custom encodings, symlinks, missing files, submodules and larger files may require resolution outside gittsu. For a modify/delete conflict, explicitly staging a present file keeps it. To accept deletion use Git externally. Refresh after external resolution, review the index and finish the original Git operation. No continue or abort command runs automatically.

### Hunk publication

Create the standard `index.lock` exclusively and copy the existing index there. Reopen the reviewed sides while the lock is held. Compare the SHA-256 digest before reconstructing the selected hunk. Write the blob with `hash-object --no-filters` and update the private copy using `GIT_INDEX_FILE` and `update-index -z --index-info`. Publish by replacing the real index only after Git succeeds. A refused selection leaves the original index unchanged. Never remove someone else's lock.

### Limits of a review

The lock coordinates cooperative Git index writers. External editors can still change working files. Discard and remote commands cannot lock all files or configuration across separate processes. Avoid concurrent editing and refresh after interruption. A partial discard can leave some files already restored or removed. Inspect the refreshed list before retrying.

Push supports a single resolvable target for supported `simple`, `current` and upstream policies. Custom push refspecs, mirror mode, multiple URLs and ambiguous configurations require review in Git. For clone, an existing empty directory can be replaced at publication. On Windows publication may briefly remove that empty directory. A new file prevents its removal. Never use a user destination as a recursive cleanup target.

## Milestone 0.4.2 design

**Root identity.** Resolve an explicit folder to a canonical non-bare worktree once. Fail if canonicalization fails. For every subsequent open require the exact recorded root, including watcher setup, reviews, detail reads and CLI operations. Bind Git commands to that worktree and its actual Git directory so a missing nested checkout cannot redirect a command to its parent after validation. Support linked worktree Git files and separate common directories. Clone creates a new destination outside this existing-root contract.

**Commit review.** Bind the accepted snapshot to the worktree, full symbolic HEAD and full tip ID, distinguishing unborn and detached states, plus an identity of the reviewed index covering paths, stages, modes and object IDs. Read these consistently with status. Reject an unstable review or disable commit until a fresh read succeeds. Recheck on the worker immediately before invoking Git. A new review created only at submission cannot detect an earlier external edit. Preserve normal Git hooks and the stdin message path. A preflight check leaves a race with other writers and hooks during Git execution.

Refusal leaves the draft intact and requests refresh. A confirmed successful exit remains success if cancellation arrives late or ID lookup fails. Clear only the submitted revision in its original session. For an uncertain outcome retain the draft and direct the user to inspect history before retrying. Never retry automatically.

**Sync.** Determine incoming commits reachable from the configured pull upstream but absent from HEAD. Determine outgoing commits reachable from HEAD but absent from the resolved push destination. Use local tracking refs and reuse traversal only for equivalent comparisons. Preserve upstream divergence separately. A measured incoming count takes precedence over outgoing work. When caught up upstream, a fork missing local commits can require Push even with zero upstream ahead. A fork already containing HEAD needs no Push. Label each action with its own remote and count. Keep missing configured refs distinct from an unconfigured upstream. Never infer publication, an exact zero or a count for the other direction from unknown or capped data. Keep the existing push review and policy checks.

**Event filtering.** Classify bounded batches on a worker before discarding path detail. Suppress only proven ignored, untracked output, including bursts beyond one batch. Check tracked descendants before suppressing directories. Preserve real overflow and rescan signals. Mixed or uncertain batches must trigger a read. Reuse a completed working diff only for unrelated changes with unchanged repository, selection, side and relevant inputs. Treat rename endpoints, directory overlap, index, HEAD, attributes, filter configuration, manual and post-write reads, missing evidence and errors as invalidations. Matching status flags alone cannot detect rewritten bytes.

## Process lifetime and diagnostics

On Windows, Git detection and commands wait on the process handle so exit wakes the worker immediately. Commands check for cancellation at most 40 ms apart while waiting. Other platforms retain bounded polling.

The workspace starts read-only. The background Git version probe waits up to two seconds for a response and enables writes for Git 2.30 or newer. Local repository inspection proceeds independently. Configuration such as hooks, signing, filters, credential helpers and SSH agents still applies. `GIT_TERMINAL_PROMPT=0` disables Git's terminal prompts. A helper may need separate configuration.

The runner drains stdout and stderr concurrently, retains up to 64 KiB per stream and limits pending progress lines to 4 KiB. The post-exit wait for readers is bounded at two seconds. Cancellation requests stop the immediate Git process. Independent helpers and already completed writes can survive. Verify status, history and remote state before retrying.

Log the operation category without arguments, raw stderr, URLs or environment values. Classify failures into authentication, network, synchronization, local conflict, invalid input, stale data, cancellation and command errors. Filter URL and authentication markers before displaying details. Hook text can contain other private information. Review details before sharing a report.
