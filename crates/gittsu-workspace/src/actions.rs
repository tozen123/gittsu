//! GPUI keyboard actions and platform-appropriate default keybindings for gittsu.

use gpui::{KeyBinding, actions};

actions!(
    gittsu,
    [
        /// Switch sidebar to the Changes view.
        ShowChanges,
        /// Switch sidebar to the History view.
        ShowHistory,
        /// Refresh the active repository snapshot in the background.
        RefreshRepository,
        /// Move selection to the next file or commit in the active list.
        SelectNextItem,
        /// Move selection to the previous file or commit in the active list.
        SelectPreviousItem,
        /// Clear the active selection or dismiss an open popover.
        ClearSelection,
        /// Advance keyboard focus to the next focusable control.
        FocusNextControl,
        /// Move keyboard focus to the previous focusable control.
        FocusPreviousControl,
        /// Toggle between the warm dark and warm light themes.
        ToggleTheme,
        /// Toggle between unified and split diff presentation modes.
        ToggleDiffView,
        /// Open a local Git repository via the native folder picker.
        OpenRepository,
        /// Commit the staged changes with the entered message.
        CommitChanges,
        /// Create a new branch from the current commit.
        NewBranch,
        /// Clone a remote repository.
        CloneRepository,
    ]
);

/// Returns platform-appropriate keyboard shortcuts for the workspace actions.
#[must_use]
pub fn default_keybindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    let (changes_key, history_key, refresh_key, theme_key, open_key) =
        ("cmd-1", "cmd-2", "cmd-r", "cmd-shift-t", "cmd-o");
    #[cfg(not(target_os = "macos"))]
    let (changes_key, history_key, refresh_key, theme_key, open_key) =
        ("ctrl-1", "ctrl-2", "ctrl-r", "ctrl-shift-t", "ctrl-o");
    #[cfg(target_os = "macos")]
    let (commit_key, branch_key, clone_key, diff_view_key) =
        ("cmd-enter", "cmd-shift-n", "cmd-shift-o", "cmd-shift-d");
    #[cfg(not(target_os = "macos"))]
    let (commit_key, branch_key, clone_key, diff_view_key) =
        ("ctrl-enter", "ctrl-shift-n", "ctrl-shift-o", "ctrl-shift-d");

    vec![
        KeyBinding::new(changes_key, ShowChanges, Some("Workspace")),
        KeyBinding::new(history_key, ShowHistory, Some("Workspace")),
        KeyBinding::new(refresh_key, RefreshRepository, Some("Workspace")),
        KeyBinding::new("down", SelectNextItem, Some("Workspace")),
        KeyBinding::new("up", SelectPreviousItem, Some("Workspace")),
        KeyBinding::new("escape", ClearSelection, Some("Workspace")),
        KeyBinding::new("tab", FocusNextControl, Some("Workspace")),
        KeyBinding::new("shift-tab", FocusPreviousControl, Some("Workspace")),
        KeyBinding::new(theme_key, ToggleTheme, Some("Workspace")),
        KeyBinding::new(diff_view_key, ToggleDiffView, Some("Workspace")),
        KeyBinding::new(open_key, OpenRepository, Some("Workspace")),
        KeyBinding::new(commit_key, CommitChanges, Some("Workspace")),
        KeyBinding::new(branch_key, NewBranch, Some("Workspace")),
        KeyBinding::new(clone_key, CloneRepository, Some("Workspace")),
    ]
}
