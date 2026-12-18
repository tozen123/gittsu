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
        /// Open the application settings dialog.
        OpenSettings,
        /// Open a local Git repository via the native folder picker.
        OpenRepository,
        /// Commit the staged changes with the entered message.
        CommitChanges,
        /// Create a new branch from the current commit.
        NewBranch,
        /// Clone a remote repository.
        CloneRepository,
        /// Clear the focused list filter, or leave the field when it is already empty.
        ClearFilter,
        /// Open the find bar over the diff, or focus it when it is open.
        FindInDiff,
        /// Go to the next match in the diff.
        FindNext,
        /// Go to the previous match in the diff.
        FindPrevious,
        /// Close the find bar and return focus to the diff.
        CloseFind,
    ]
);

/// Key context of a sidebar list filter field.
pub const LIST_FILTER_CONTEXT: &str = "ListFilter";

/// Key context of the diff find bar.
pub const FIND_BAR_CONTEXT: &str = "FindBar";

/// Returns the Windows keyboard shortcuts for the workspace actions.
#[must_use]
pub fn default_keybindings() -> Vec<KeyBinding> {
    let (changes_key, history_key, refresh_key, theme_key, open_key) =
        ("ctrl-1", "ctrl-2", "ctrl-r", "ctrl-shift-t", "ctrl-o");
    let (commit_key, branch_key, clone_key, diff_view_key) =
        ("ctrl-enter", "ctrl-shift-n", "ctrl-shift-o", "ctrl-shift-d");
    let (filter, find) = (Some(LIST_FILTER_CONTEXT), Some(FIND_BAR_CONTEXT));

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
        KeyBinding::new("ctrl-,", OpenSettings, Some("Workspace")),
        KeyBinding::new(open_key, OpenRepository, Some("Workspace")),
        KeyBinding::new(commit_key, CommitChanges, Some("Workspace")),
        KeyBinding::new(branch_key, NewBranch, Some("Workspace")),
        KeyBinding::new(clone_key, CloneRepository, Some("Workspace")),
        KeyBinding::new("ctrl-f", FindInDiff, Some("Workspace")),
        KeyBinding::new("f3", FindNext, Some("Workspace")),
        KeyBinding::new("shift-f3", FindPrevious, Some("Workspace")),
        KeyBinding::new("escape", ClearFilter, filter),
        KeyBinding::new("escape", CloseFind, find),
        KeyBinding::new("shift-enter", FindPrevious, find),
    ]
}
