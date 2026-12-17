# UX principles

Keep the repository, branch, selected side and intended action visible together. A new repository with staged files and an empty commit summary must still allow repository switching.

## Predictable actions

- Show real repository data. Distinguish a failed read, an empty history, unknown tracking and a clean checkout. Keep browsing available during refresh and explain why writes are waiting.
- Show independent staged and unstaged status. Pair status icons such as plus and minus with accessible names. Preserve selection when toggling a checkbox.
- Require a reviewable list for discard and invalidate it when the target changes. Indicate progress, partial completion, cancellation requests and recovery. A success notice belongs to the repository that initiated the action.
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
| Tab / Shift+Tab | Move focus within the active context |
| Escape | Dismiss a dialog or menu, or clear selection |

See [design system](DESIGN_SYSTEM.md) for component states, spacing, typography and theme tokens.

## Bottom status bar

Prioritize the running command, load failure, refresh, latest successful activity, then ready or no repository. A failure takes precedence over previous success. Keep completed activity with the originating repository and record a successful clone against the destination. A command's automatic refresh preserves its verb. The diff toggle and Ctrl+Shift+D switch the same mode in Changes and History.
