# Git backend architecture

## Contracts

`gittsu-core` defines two thread-safe contracts injected by `gittsu-app`. The workspace uses those contracts for both production and recording mocks.

| Interface | Methods | Owner |
| --- | --- | --- |
| `GitBackend` | `discover_repository`, `load_snapshot`, `load_file_diff`, `load_commit_detail`, `load_branches` | `GixGitBackend` |
| `GitOperations` | `stage_paths`, `unstage_paths`, `apply_hunk`, `review_discard`, `discard_changes`, `commit`, `create_branch`, `switch_branch`, `fetch`, `pull`, `push`, `clone_repository` | `CliGitOperations` |

The snapshot includes recent history. Each read opens a worker-local `gix::Repository`. Only immutable results and a mutex-protected single-entry history cache are shared. The cache key includes the worktree root, full HEAD object ID, symbolic HEAD name and sorted branch, remote and tag targets. A failed ref scan bypasses the cache and reports incomplete labels alongside usable history. Failures remain retryable. An external change to history behind an unchanged tip, such as deepening a shallow clone, may require reopening the app.

## Reading status and previews

- Discover a non-bare worktree and distinguish named, unborn and detached HEAD. Preserve the separate `staged` and `unstaged` fields, including conflicts. A failed read yields an error. Never substitute an empty snapshot.
- `DiffSide::Staged` compares HEAD with the index. `Unstaged` compares the index with clean-filtered working bytes. Use Git attributes and line-ending conversion, symlink targets and actual bytes including a missing final newline. External filters can run during conversion.
- Keep native paths throughout. Convert reversibly for Git, including literal backslashes and non-UTF-8 bytes on Unix. Reject invalid or unrepresentable paths before mutation. Use display strings solely for rendering.
- Cap each blob or converted file side at 1 MiB. The converter reader takes at most the limit plus one byte. Binary and oversized inputs produce explicit placeholders.
- Walk from HEAD and unique local tips, with remote refs and tags as labels. Sample up to 200 summaries and probe one more entry before reporting truncation. Show children before parents. Start with tips in walk order and follow newly available parents before unrelated tips, visiting merge sides before the first parent. End edges to parents outside the sample at the row boundary so their lanes can be reused. Inspect a merge against its first parent. Return all changed paths but preview only the first 50 files with aggregate input budgets of 8 MiB and 200,000 lines. Include an omission message when the preview is cut short.
- Read upstream tracking offline. Count commits separately in both directions with a 10,000-commit threshold. `Tracking::Unknown` covers unresolved refs and traversal failures. `Tracking::Capped` marks an exceeded threshold. Avoid presenting either case as an exact count.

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
