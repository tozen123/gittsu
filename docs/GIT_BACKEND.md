# Git backend architecture

## Contracts

`gittsu-core` defines two thread-safe contracts injected by `gittsu-app`. The workspace uses those contracts for both production and recording mocks.

| Interface | Methods | Owner |
| --- | --- | --- |
| `GitBackend` | `discover_repository`, `watch_repository`, `load_snapshot`, `load_file_diff`, `load_commit_detail`, `load_branches` | `GixGitBackend` |
| `GitOperations` | `stage_paths`, `unstage_paths`, `apply_hunk`, `review_discard`, `discard_changes`, `commit`, `create_branch`, `switch_branch`, `fetch`, `pull`, `push`, `clone_repository` | `CliGitOperations` |

The snapshot includes recent history. Each read opens a worker-local `gix::Repository`. Only immutable results and a mutex-protected single-entry history cache are shared. The cache key includes the worktree root, full HEAD object ID, symbolic HEAD name and sorted branch, remote and tag targets. A failed ref scan bypasses the cache and reports incomplete labels alongside usable history. Failures remain retryable. An external change to history behind an unchanged tip, such as deepening a shallow clone, may require reopening the app.

## Reading status and previews

- Discover a non-bare worktree and distinguish named, unborn and detached HEAD. Preserve the separate `staged` and `unstaged` fields, including conflicts. A failed read yields an error. Never substitute an empty snapshot.
- `DiffSide::Staged` compares HEAD with the index. `Unstaged` compares the index with clean-filtered working bytes. Use Git attributes and line-ending conversion, symlink targets and actual bytes including a missing final newline. External filters can run during conversion.
- Keep native paths throughout. Convert reversibly for Git, including literal backslashes and non-UTF-8 bytes on Unix. Reject invalid or unrepresentable paths before mutation. Use display strings solely for rendering.
- Cap each blob or converted file side at 1 MiB. The converter reader takes at most the limit plus one byte. Binary and oversized inputs produce explicit placeholders.
- Walk from HEAD through every parent, preferring newer commits. Use local branches, remote branches and tags as labels. Starting at a single tip keeps every sampled commit connected to HEAD, even with many old local branches. Sample up to 200 summaries and probe one more entry before reporting truncation. Order children before parents, visiting ready merge sides before resuming the first parent. Inspect a merge against its first parent. Exclude directory tree entries before counting paths or applying limits. Return all changed file paths but preview only the first 50 files with aggregate input budgets of 8 MiB and 200,000 lines. Include an omission message when the preview is cut short. Keep change kinds aligned with the full path list and store per-file previews in that same order up to the budget. Share immutable line arrays with the combined preview. Never infer file boundaries from displayed hunk headers. Omitted files remain selectable and explain the limit. Aggregate line counts cover previewed text only.
- Read upstream tracking offline. Count commits separately in both directions with a 10,000-commit threshold. `Tracking::Unknown` covers unresolved refs and traversal failures. `Tracking::Capped` marks an exceeded threshold. Avoid presenting either case as an exact count. When a push would target a different remote or branch, compare HEAD against its local remote-tracking ref before offering Push. If that destination already contains HEAD, offer Fetch for the pull upstream. Suppress unverified destination counts. This requires no network read.

## Live local changes

The [GitHub Desktop app store](https://github.com/desktop/desktop/blob/development/app/src/lib/stores/app-store.ts) describes refreshing the selected repository on focus. Git's [filesystem monitor](https://git-scm.com/docs/git-fsmonitor--daemon) uses native notifications to track changes and reduce repeated scans. gittsu listens directly through [notify](https://docs.rs/notify/9.0.0/notify/) and leaves the user's Git configuration unchanged. No additional Git daemon, remote fetch or periodic status scan is required for a healthy local subscription.

Watch the worktree recursively, adding the Git directory and common directory when outside an already watched root. This covers a linked checkout's private index and shared refs. Disable symlink following and request change events only. Drop object-store writes, reflogs, temporary Git locks and commit-message scratch data. Do not ignore arbitrary working files by extension or directory name.

A worker waits for 150 ms of quiet, with a 900 ms deadline from the first event during continuous activity. It deduplicates up to 256 paths and uses Git's index and ignore rules to skip bursts of ignored, untracked files. Known tracked paths, Git metadata, ambiguity, overflow and rescan notifications request a new snapshot. [Windows documents that buffer overflow can invalidate the event list](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw). A one-slot channel carries only the latest timestamp across the UI boundary. Large batches trade an extra read for bounded memory.

If registration fails or the stream closes, retry with a refresh after 15 seconds. On window activation, reconcile when the last read started at least two seconds ago and no dialog is active. Network and virtual filesystems can silently omit notifications even after successful registration. Manual refresh remains available. External changes on a server require fetching the remote.

## Write policy

Every mutating method receives an `OperationContext`. A discard review is a separate read. Run the CLI from the intended worktree with literal pathspecs. Send native NUL-separated paths on stdin where supported. Pass arguments directly through `Command`. Clear inherited repository and index overrides before applying explicit adapter settings.

| Action | Preconditions and effects |
| --- | --- |
| Stage or unstage files | Use `git add` or path-limited `git reset`. Unstaging works on an unborn branch. Whole-file actions operate on current file contents |
| Stage or unstage one hunk | Require a review digest for the modified file. Bind path, repository, side, index ID and mode, and bytes on both sides. Match the hunk index and header too |
| Discard | Capture the approved paths and status, worktree identity, index contents and file bytes. Recheck before writing. Refuse conflicts, directories and unsupported paths. Restore tracked changes from the index and clean selected untracked paths in batches |
| Commit | Require staged entries, no unresolved conflicts and a nonempty summary. Send the message through stdin. If the commit succeeded but the ID lookup failed, direct the user to check history before retrying |
| Branches | Validate names. Preserve the remote prefix and switch with an explicit tracking ref. Avoid forced switches |
| Fetch and pull | Fetch updates remote-tracking refs. Pull uses fast-forward only with rebase disabled. Handle divergence outside the application |
| Push or publish | Resolve the push remote independently of fetch using Git configuration. Check the reviewed tip, branch, destination, URL fingerprint and policy again. Pass one full source and destination refspec and disable automatic tag following. Set upstream on publication |
| Clone | Clone to a new private sibling directory. Publish the completed worktree by rename only after checking the destination again. Cleanup is confined to the private staging area |

### Hunk publication

Create the standard `index.lock` exclusively and copy the existing index there. Reopen the reviewed sides while the lock is held. Compare the SHA-256 digest before reconstructing the selected hunk. Write the blob with `hash-object --no-filters` and update the private copy using `GIT_INDEX_FILE` and `update-index -z --index-info`. Publish by replacing the real index only after Git succeeds. A refused selection leaves the original index unchanged. Never remove someone else's lock.

### Limits of a review

The lock coordinates cooperative Git index writers. External editors can still change working files. Discard and remote commands cannot lock all files or configuration across separate processes. Avoid concurrent editing and refresh after interruption. A partial discard can leave some files already restored or removed. Inspect the refreshed list before retrying.

Push supports a single resolvable target for supported `simple`, `current` and upstream policies. Custom push refspecs, mirror mode, multiple URLs and ambiguous configurations require review in Git. For clone, an existing empty directory can be replaced at publication. On Windows publication may briefly remove that empty directory. A new file prevents its removal. Never use a user destination as a recursive cleanup target.

## Process lifetime and diagnostics

The startup probe expects Git 2.30 or newer and waits up to two seconds for detection before enabling read-only fallback. Configuration such as hooks, signing, filters, credential helpers and SSH agents still applies. `GIT_TERMINAL_PROMPT=0` disables Git's terminal prompts. A helper may need separate configuration.

The runner drains stdout and stderr concurrently, retains up to 64 KiB per stream and limits pending progress lines to 4 KiB. The post-exit wait for readers is bounded at two seconds. Cancellation requests stop the immediate Git process. Independent helpers and already completed writes can survive. Verify status, history and remote state before retrying.

Log the operation category without arguments, raw stderr, URLs or environment values. Classify failures into authentication, network, synchronization, local conflict, invalid input, stale data, cancellation and command errors. Filter URL and authentication markers before displaying details. Hook text can contain other private information. Review details before sharing a report.
