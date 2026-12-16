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
    NewBranch, OpenRepository, RefreshRepository, SelectNextItem, SelectPreviousItem, ShowChanges,
    ShowHistory, ToggleTheme, default_keybindings,
};
pub use workspace::{
    FolderPickerFn, OperationKind, RecentRepoRecorderFn, ThemePreferenceSaverFn, WorkspaceServices,
    WorkspaceView,
};
