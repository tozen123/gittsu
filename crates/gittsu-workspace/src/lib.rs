//! Application-level GPUI views, entities, and background task orchestration for gittsu.
//!
//! Communicates with Git exclusively through the [`gittsu_core::GitBackend`] (reads) and
//! [`gittsu_core::GitOperations`] (mutations) contracts injected by the composition root
//! (`gittsu-app`).

pub mod actions;
pub mod diff_viewer;
pub mod workspace;

pub use actions::{
    ClearSelection, CloneRepository, CommitChanges, FocusNextControl, FocusPreviousControl,
    NewBranch, OpenRepository, OpenSettings, RefreshRepository, SelectNextItem, SelectPreviousItem,
    ShowChanges, ShowHistory, ToggleDiffView, ToggleTheme, default_keybindings,
};
pub use diff_viewer::DiffViewMode;
pub use workspace::{
    FolderPickerFn, ForgeServices, OperationKind, RecentRepoRecorderFn, SettingSaverFn,
    SettingsSection, ShellTargetFn, ThemePreferenceSaverFn, WorkspaceServices, WorkspaceView,
};
