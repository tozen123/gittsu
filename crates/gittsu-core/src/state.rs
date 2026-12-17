//! Pure domain state machine for repository loading, tab selection, and list navigation.

use std::path::Path;

use crate::{CommitSummary, FileChange, GitError, RepositorySnapshot};

/// Active navigation view in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidebarTab {
    /// Working tree and staging index changes.
    #[default]
    Changes,
    /// Repository commit history.
    History,
}

/// Explicit loading lifecycle for asynchronous repository data.
///
/// Mutually exclusive states are modeled directly as enum variants so a failed
/// operation can never masquerade as a clean repository snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LoadState<T> {
    /// No repository load has started yet.
    #[default]
    Idle,
    /// Initial load or repository switch is in flight.
    Loading,
    /// Refreshing the currently loaded repository while keeping prior data visible.
    Refreshing(T),
    /// Repository data loaded successfully.
    Ready(T),
    /// The latest load failed with a typed error.
    Failed(GitError),
}

impl<T> LoadState<T> {
    /// Returns `true` while an asynchronous request is in flight.
    #[must_use]
    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading | Self::Refreshing(_))
    }

    /// Returns a reference to the loaded value if one is currently available for display.
    ///
    /// Returns `None` in [`Self::Failed`] so failed loads are never presented as valid snapshots.
    #[must_use]
    pub const fn value(&self) -> Option<&T> {
        match self {
            Self::Ready(value) | Self::Refreshing(value) => Some(value),
            Self::Idle | Self::Loading | Self::Failed(_) => None,
        }
    }

    /// Returns the current [`GitError`] if in the [`Self::Failed`] state.
    #[must_use]
    pub const fn error(&self) -> Option<&GitError> {
        match self {
            Self::Failed(err) => Some(err),
            Self::Idle | Self::Loading | Self::Refreshing(_) | Self::Ready(_) => None,
        }
    }
}

/// Counts derived once from the accepted status snapshot.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct ChangeCounts {
    /// All files with an index change.
    pub staged: usize,
    /// Index changes without additional worktree changes.
    pub fully_staged: usize,
    /// Paths with unresolved conflicts.
    pub conflicts: usize,
}

/// Authoritative domain state for the active repository session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepositoryState {
    active_tab: SidebarTab,
    load_state: LoadState<RepositorySnapshot>,
    selected_file: Option<usize>,
    counts: ChangeCounts,
    selected_commit: Option<String>,
}

impl RepositoryState {
    /// Creates an empty initial repository state in [`LoadState::Idle`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active sidebar tab.
    #[must_use]
    pub const fn active_tab(&self) -> SidebarTab {
        self.active_tab
    }

    /// Returns the current load state.
    #[must_use]
    pub const fn load_state(&self) -> &LoadState<RepositorySnapshot> {
        &self.load_state
    }

    /// Returns the active repository snapshot when available.
    #[must_use]
    pub const fn snapshot(&self) -> Option<&RepositorySnapshot> {
        self.load_state.value()
    }

    /// Counts for the visible snapshot.
    #[must_use]
    pub const fn counts(&self) -> ChangeCounts {
        self.counts
    }

    /// Returns the currently selected changed file path, if any.
    #[must_use]
    pub fn selected_file(&self) -> Option<&Path> {
        self.selected_file_change().map(|c| c.path.as_path())
    }

    /// Returns the currently selected commit identifier, if any.
    #[must_use]
    pub fn selected_commit(&self) -> Option<&str> {
        self.selected_commit.as_deref()
    }

    /// Returns the [`FileChange`] matching the current file selection, if present.
    #[must_use]
    pub fn selected_file_change(&self) -> Option<&FileChange> {
        self.snapshot()?.changes.get(self.selected_file?)
    }

    /// Returns the [`CommitSummary`] matching the current commit selection, if present.
    #[must_use]
    pub fn selected_commit_summary(&self) -> Option<&CommitSummary> {
        let selected = self.selected_commit.as_deref()?;
        let snapshot = self.snapshot()?;
        snapshot
            .history
            .commits()
            .iter()
            .find(|commit| commit.id == selected)
    }

    /// Switches the active sidebar tab.
    pub fn set_tab(&mut self, tab: SidebarTab) {
        self.active_tab = tab;
    }

    /// Transitions into a loading or refreshing state before spawning background work.
    ///
    /// When `same_repository` is `true` and a snapshot is already loaded, enters
    /// [`LoadState::Refreshing`] to avoid flashing an empty screen. When switching
    /// repositories, clears selection and enters [`LoadState::Loading`].
    pub fn begin_load(&mut self, same_repository: bool) {
        if same_repository {
            let previous = match std::mem::replace(&mut self.load_state, LoadState::Loading) {
                LoadState::Ready(snapshot) | LoadState::Refreshing(snapshot) => Some(snapshot),
                LoadState::Idle | LoadState::Loading | LoadState::Failed(_) => None,
            };
            if let Some(snapshot) = previous {
                self.load_state = LoadState::Refreshing(snapshot);
            }
        } else {
            self.counts = ChangeCounts::default();
            self.load_state = LoadState::Loading;
            self.selected_file = None;
            self.selected_commit = None;
        }
    }

    /// Applies a newly loaded [`RepositorySnapshot`].
    ///
    /// - If a file was already selected and still exists in `snapshot.changes`, selection is preserved.
    /// - If a previously selected file no longer exists in `snapshot.changes`, selection is cleared.
    /// - If no file was selected and this is an initial load of a non-empty changeset (from `Idle`
    ///   or `Loading` or `Failed`), the first changed file is selected automatically for immediate diff inspection.
    /// - The first edit after a clean snapshot also selects the newly changed file.
    /// - Commit selection follows the same preservation/invalidation rules.
    pub fn apply_snapshot(&mut self, snapshot: RepositorySnapshot) {
        let was_clean = self.snapshot().is_some_and(|s| s.changes.is_empty());
        let was_initial_load = matches!(
            self.load_state,
            LoadState::Idle | LoadState::Loading | LoadState::Failed(_)
        );

        self.selected_file = match self.selected_file() {
            Some(path) => snapshot.changes.iter().position(|c| c.path == path),
            None => ((was_initial_load || was_clean) && !snapshot.changes.is_empty()).then_some(0),
        };
        self.counts = ChangeCounts::default();
        for change in &snapshot.changes[..] {
            self.counts.staged += usize::from(change.has_staged());
            self.counts.fully_staged += usize::from(change.has_staged() && !change.has_unstaged());
            self.counts.conflicts += usize::from(
                change.staged == Some(crate::FileStatus::Conflicted)
                    || change.unstaged == Some(crate::FileStatus::Conflicted),
            );
        }
        let commits = snapshot.history.commits();
        match &self.selected_commit {
            Some(existing_id) => {
                let still_exists = commits.iter().any(|commit| commit.id == *existing_id);
                if !still_exists {
                    self.selected_commit = None;
                }
            }
            None => {
                if was_initial_load {
                    self.selected_commit = commits.first().map(|c| c.id.clone());
                }
            }
        }

        self.load_state = LoadState::Ready(snapshot);
    }

    /// Records a repository load failure, clearing any active snapshot and selection so
    /// a failed operation can never be displayed as a clean working tree.
    pub fn apply_failure(&mut self, error: GitError) {
        self.counts = ChangeCounts::default();
        self.load_state = LoadState::Failed(error);
        self.selected_file = None;
        self.selected_commit = None;
    }

    /// Selects a changed file by exact path identity if present in the active snapshot.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_file(&mut self, path: &Path) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        let Some(index) = snapshot
            .changes
            .iter()
            .position(|change| change.path == path)
        else {
            return false;
        };
        self.selected_file.replace(index) != Some(index)
    }

    /// Selects a commit by exact ID if present in the active snapshot.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_commit(&mut self, commit_id: &str) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        if !snapshot
            .history
            .commits()
            .iter()
            .any(|commit| commit.id == commit_id)
        {
            return false;
        }
        if self.selected_commit.as_deref() == Some(commit_id) {
            return false;
        }
        self.selected_commit = Some(commit_id.to_owned());
        true
    }

    /// Clears the selection for the currently active tab.
    ///
    /// Returns `true` if an existing selection was cleared.
    pub fn clear_selection(&mut self) -> bool {
        match self.active_tab {
            SidebarTab::Changes => self.selected_file.take().is_some(),
            SidebarTab::History => self.selected_commit.take().is_some(),
        }
    }

    /// Moves selection to the next item in the active tab's list.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_next(&mut self) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };

        match self.active_tab {
            SidebarTab::Changes => {
                let changes = &snapshot.changes;
                if changes.is_empty() {
                    return false;
                }
                let next = self
                    .selected_file
                    .map_or(0, |i| (i + 1).min(changes.len() - 1));
                self.selected_file.replace(next) != Some(next)
            }
            SidebarTab::History => {
                let commits = snapshot.history.commits();
                if commits.is_empty() {
                    return false;
                }
                let next_index = match self.selected_commit.as_deref() {
                    Some(current) => commits
                        .iter()
                        .position(|c| c.id == current)
                        .map_or(0, |idx| (idx + 1).min(commits.len() - 1)),
                    None => 0,
                };
                let next_id = commits[next_index].id.clone();
                if self.selected_commit.as_deref() == Some(next_id.as_str()) {
                    return false;
                }
                self.selected_commit = Some(next_id);
                true
            }
        }
    }

    /// Moves selection to the previous item in the active tab's list.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_previous(&mut self) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };

        match self.active_tab {
            SidebarTab::Changes => {
                let changes = &snapshot.changes;
                if changes.is_empty() {
                    return false;
                }
                let previous = self
                    .selected_file
                    .map_or(changes.len() - 1, |i| i.saturating_sub(1));
                self.selected_file.replace(previous) != Some(previous)
            }
            SidebarTab::History => {
                let commits = snapshot.history.commits();
                if commits.is_empty() {
                    return false;
                }
                let prev_index = match self.selected_commit.as_deref() {
                    Some(current) => commits
                        .iter()
                        .position(|c| c.id == current)
                        .map_or(commits.len() - 1, |idx| idx.saturating_sub(1)),
                    None => commits.len() - 1,
                };
                let prev_id = commits[prev_index].id.clone();
                if self.selected_commit.as_deref() == Some(prev_id.as_str()) {
                    return false;
                }
                self.selected_commit = Some(prev_id);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::mock::MockGitBackend;
    use crate::{
        BranchInfo, CommitHistory, FileDiff, FileStatus, GitBackend, RepositoryId,
        RepositorySummary,
    };

    fn sample_change(
        path: &str,
        staged: Option<FileStatus>,
        unstaged: Option<FileStatus>,
    ) -> FileChange {
        FileChange {
            path: PathBuf::from(path),
            previous_path: None,
            staged,
            unstaged,
            diff: FileDiff::Unavailable {
                reason: "test fixture".to_owned(),
            },
        }
    }

    fn sample_snapshot(changes: Vec<FileChange>) -> RepositorySnapshot {
        RepositorySnapshot {
            commit_review: Some(crate::CommitReview([0; 32])),
            summary: RepositorySummary {
                id: RepositoryId::new("test:repo"),
                name: "test-repo".to_owned(),
                path: PathBuf::from("/virtual/test-repo"),
            },
            branch: BranchInfo::named("main", Some("origin/main".to_owned()), 1, 0),
            changes: Arc::from(changes),
            history: CommitHistory::Available(Arc::from(Vec::new())),
        }
    }

    #[test]
    fn loading_repository_updates_domain_state() {
        let mut state = RepositoryState::new();
        assert_eq!(state.load_state(), &LoadState::Idle);

        state.begin_load(false);
        assert!(state.load_state().is_loading());

        let snapshot = sample_snapshot(vec![sample_change(
            "src/main.rs",
            None,
            Some(FileStatus::Modified),
        )]);
        state.apply_snapshot(snapshot.clone());

        assert_eq!(state.snapshot(), Some(&snapshot));
        assert_eq!(state.selected_file(), Some(Path::new("src/main.rs")));
    }

    #[test]
    fn clean_repository_has_zero_changed_files() {
        let mut state = RepositoryState::new();
        let snapshot = sample_snapshot(Vec::new());
        state.apply_snapshot(snapshot);

        let loaded = state.snapshot();
        assert!(loaded.is_some());
        if let Some(snap) = loaded {
            assert!(snap.is_clean());
            assert_eq!(snap.changed_file_count(), 0);
        }
        assert_eq!(state.selected_file(), None);
    }

    #[test]
    fn modified_file_is_represented_correctly() {
        let change = sample_change("crates/core/src/lib.rs", None, Some(FileStatus::Modified));
        assert!(!change.has_staged());
        assert!(change.has_unstaged());
        assert!(!change.is_partially_staged());
        assert_eq!(change.primary_status(), FileStatus::Modified);
        assert_eq!(change.file_name_display(), "lib.rs");
        assert_eq!(
            change.parent_dir_display().as_deref(),
            Some("crates/core/src")
        );
    }

    #[test]
    fn staged_and_unstaged_changes_coexist_independently() {
        let change = sample_change(
            "crates/workspace/src/view.rs",
            Some(FileStatus::Added),
            Some(FileStatus::Modified),
        );
        assert!(change.has_staged());
        assert!(change.has_unstaged());
        assert!(change.is_partially_staged());
        assert_eq!(change.staged, Some(FileStatus::Added));
        assert_eq!(change.unstaged, Some(FileStatus::Modified));
        assert_eq!(
            change.status_summary(),
            "Staged: Added · Unstaged: Modified"
        );
    }

    #[test]
    fn refresh_preserves_valid_selection() {
        let mut state = RepositoryState::new();
        let first = sample_snapshot(vec![
            sample_change("a.rs", None, Some(FileStatus::Modified)),
            sample_change("b.rs", Some(FileStatus::Added), None),
        ]);
        state.apply_snapshot(first);
        assert!(state.select_file(Path::new("b.rs")));

        state.begin_load(true);
        assert!(matches!(state.load_state(), LoadState::Refreshing(_)));

        let refreshed = sample_snapshot(vec![
            sample_change("c.rs", None, Some(FileStatus::Untracked)),
            sample_change("b.rs", Some(FileStatus::Added), Some(FileStatus::Modified)),
        ]);
        state.apply_snapshot(refreshed);

        assert_eq!(state.selected_file(), Some(Path::new("b.rs")));
    }

    #[test]
    fn removed_file_invalidates_obsolete_selection() {
        let mut state = RepositoryState::new();
        let first = sample_snapshot(vec![
            sample_change("a.rs", None, Some(FileStatus::Modified)),
            sample_change("b.rs", Some(FileStatus::Added), None),
        ]);
        state.apply_snapshot(first);
        assert!(state.select_file(Path::new("b.rs")));

        state.begin_load(true);
        let refreshed = sample_snapshot(vec![sample_change(
            "a.rs",
            None,
            Some(FileStatus::Modified),
        )]);
        state.apply_snapshot(refreshed);

        assert_eq!(state.selected_file(), None);
        assert_eq!(state.selected_file_change(), None);
    }

    #[test]
    fn failed_repository_load_never_produces_false_clean_status() {
        let mut state = RepositoryState::new();
        state.apply_snapshot(sample_snapshot(Vec::new()));
        assert!(state.snapshot().is_some_and(RepositorySnapshot::is_clean));

        state.apply_failure(GitError::InvalidRepository {
            path: PathBuf::from("/broken"),
            detail: "corrupt HEAD".to_owned(),
        });

        assert!(state.snapshot().is_none());
        assert!(state.load_state().error().is_some());
        assert_eq!(state.selected_file(), None);
    }

    #[test]
    fn mock_repository_operations_produce_deterministic_data() -> Result<(), GitError> {
        let backend_a = MockGitBackend::standard();
        let backend_b = MockGitBackend::standard();

        let repos_a = backend_a.repositories();
        let repos_b = backend_b.repositories();
        assert_eq!(repos_a, repos_b);
        assert_ne!(repos_a, []);

        let snap_a = backend_a.load_snapshot(&repos_a[0])?;
        let snap_b = backend_b.load_snapshot(&repos_b[0])?;
        assert_eq!(snap_a, snap_b);
        Ok(())
    }

    #[test]
    fn keyboard_navigation_moves_through_changes_and_clears() {
        let mut state = RepositoryState::new();
        state.apply_snapshot(sample_snapshot(vec![
            sample_change("a.rs", None, Some(FileStatus::Modified)),
            sample_change("b.rs", None, Some(FileStatus::Modified)),
            sample_change("c.rs", None, Some(FileStatus::Modified)),
        ]));

        assert_eq!(state.selected_file(), Some(Path::new("a.rs")));
        assert!(state.select_next());
        assert_eq!(state.selected_file(), Some(Path::new("b.rs")));
        assert!(state.select_next());
        assert_eq!(state.selected_file(), Some(Path::new("c.rs")));
        assert!(!state.select_next());
        assert!(state.select_previous());
        assert_eq!(state.selected_file(), Some(Path::new("b.rs")));
        assert!(state.clear_selection());
        assert_eq!(state.selected_file(), None);
    }
}
