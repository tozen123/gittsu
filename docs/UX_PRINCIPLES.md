# UX principles

Keep the repository, branch, selected side and intended action visible together. A new repository with staged files and an empty commit summary must still allow repository switching.

## Immediate feedback

Apply the selected file, tab or diff mode immediately. A moving indicator must never defer an action, obscure text, steal focus or restart when the watcher updates a file. Preserve drafts, focus restoration and the current selection across background refreshes. Respect reduced motion and keep percentages and progress labels readable without movement. Reserve the rotating ring for active work. Keep Cancel adjacent to the running action, disable repeat cancellation and wait for Git to confirm the outcome. Never invent a percentage for an unknown phase.

## Predictable actions

- Show real repository data. Distinguish a failed read, an empty history, unknown tracking and a clean checkout. Keep browsing available during refresh and explain why writes are waiting.
- Show independent staged and unstaged status. Pair status icons such as plus and minus with accessible names. Preserve selection when toggling a checkbox.
- Require a reviewable list for discard and invalidate it when the target changes. Indicate progress, partial completion, cancellation requests and recovery. Keep operation results with the repository that initiated the action.
- Keep each repository's draft during switches. Avoid losing text typed while an earlier commit completes. Make the fetch upstream and push destination distinguishable.
- Maintain visible focus and a predictable tab order. Modal dialogs capture navigation and restore focus on dismissal. Test with a screen reader on a desktop.

## Keyboard reference

| Keys on Windows | Action |
| --- | --- |
| Ctrl+O / Ctrl+Shift+O | Open a repository / clone |
| Ctrl+1 / Ctrl+2 | Changes / History |
| Up / Down | Move list selection outside an editor |
| Ctrl+R | Refresh |
| Ctrl+Enter | Commit eligible staged changes |
| Ctrl+Shift+N | New branch |
| Ctrl+Shift+T | Toggle light and dark |
| Ctrl+Shift+D | Toggle Unified and Split diff views |
| Ctrl+F | Find in the displayed diff |
| Enter or F3 / Shift+Enter or Shift+F3 | Next / previous find match |
| Tab / Shift+Tab | Move focus within the active context |
| Escape | Dismiss a dialog or menu, close the find bar, clear a list filter, or clear selection |

See [design system](DESIGN_SYSTEM.md) for component states, spacing, typography and theme tokens.

## Reviewing a commit

Start with the first changed file. Keep the selected path and layout through a refresh of the same commit. Distinguish the selected file’s line counts from the commit totals and identify partial results. Keep commit details read-only and give the message, file list and diff independent scrolling.

## Compact workspace

Keep the toolbar directly above Changes and History. Reserve the bottom bar for branch and working-tree status, progress and repository-specific results. Show failures before previous success and provide Details and Dismiss for errors and cancellations. Expanding details must preserve the viewport. Keep the status bar free of diff controls.

Use the shared 10 px captions, 11 px controls and 12 px body scale. Keep primary actions readable at the minimum sidebar width. Preserve the full branch name for accessibility and truncate the visible suffix before it can wrap. The sync count measures commits, independently of uncommitted files. Prefer Fetch on an up-to-date tracked branch. Default to unified diffs. Keep the Unified/Split control in both file and commit diff headers and support keyboard switching.
