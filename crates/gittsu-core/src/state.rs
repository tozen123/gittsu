//! Pure domain state machine for repository loading, tab selection, and list navigation.

use std::path::Path;
use std::sync::Arc;

use crate::{CommitSummary, FileChange, GitError, RepositorySnapshot, TextQuery};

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
    file_filter: Option<TextQuery>,
    // Indices into `changes` that pass the filter; `None` while unfiltered.
    visible_files: Option<Arc<[usize]>>,
    visible_counts: ChangeCounts,
    commit_filter: Option<TextQuery>,
    // Indices into the loaded commits that pass the filter; `None` while unfiltered.
    visible_commits: Option<Arc<[usize]>>,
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

    /// Counts for the files the current filter shows; equal to [`Self::counts`] while
    /// unfiltered.
    #[must_use]
    pub const fn visible_counts(&self) -> ChangeCounts {
        self.visible_counts
    }

    /// The active changed-file filter, if any.
    #[must_use]
    pub const fn file_filter(&self) -> Option<&TextQuery> {
        self.file_filter.as_ref()
    }

    /// The active commit filter, if any.
    #[must_use]
    pub const fn commit_filter(&self) -> Option<&TextQuery> {
        self.commit_filter.as_ref()
    }

    /// Number of changed files the current filter shows.
    #[must_use]
    pub fn visible_file_count(&self) -> usize {
        match &self.visible_files {
            Some(visible) => visible.len(),
            None => self.snapshot().map_or(0, |s| s.changes.len()),
        }
    }

    /// The changed file shown in filtered list row `row`.
    #[must_use]
    pub fn visible_file(&self, row: usize) -> Option<&FileChange> {
        let changes = &self.snapshot()?.changes;
        match &self.visible_files {
            Some(visible) => changes.get(*visible.get(row)?),
            None => changes.get(row),
        }
    }

    /// The changed files the current filter shows, in list order.
    pub fn visible_files(&self) -> impl Iterator<Item = &FileChange> {
        (0..self.visible_file_count()).filter_map(|row| self.visible_file(row))
    }

    /// Number of loaded commits the current filter shows.
    #[must_use]
    pub fn visible_commit_count(&self) -> usize {
        match &self.visible_commits {
            Some(visible) => visible.len(),
            None => self.snapshot().map_or(0, |s| s.history.commits().len()),
        }
    }

    /// The commit shown in filtered history row `row`, with its index among the loaded
    /// commits.
    #[must_use]
    pub fn visible_commit(&self, row: usize) -> Option<(usize, &CommitSummary)> {
        let commits = self.snapshot()?.history.commits();
        let index = match &self.visible_commits {
            Some(visible) => *visible.get(row)?,
            None => row,
        };
        Some((index, commits.get(index)?))
    }

    /// Filters the changed-file list by repository-relative path. A blank `text` removes
    /// the filter. A selected file that the filter hides is deselected.
    ///
    /// Returns `true` if the filter changed.
    pub fn set_file_filter(&mut self, text: &str) -> bool {
        let query = TextQuery::new(text);
        if query == self.file_filter {
            return false;
        }
        self.file_filter = query;
        self.refilter_files();
        if self
            .selected_file
            .is_some_and(|index| !self.is_file_visible(index))
        {
            self.selected_file = None;
        }
        true
    }

    /// Filters the loaded commits by subject, author or commit ID prefix. A blank `text`
    /// removes the filter. A selected commit that the filter hides is deselected.
    ///
    /// Returns `true` if the filter changed.
    pub fn set_commit_filter(&mut self, text: &str) -> bool {
        let query = TextQuery::new(text);
        if query == self.commit_filter {
            return false;
        }
        self.commit_filter = query;
        self.refilter_commits();
        if self.selected_commit_row().is_none() {
            self.selected_commit = None;
        }
        true
    }

    /// Row of the selected file in the filtered list.
    #[must_use]
    pub fn selected_file_row(&self) -> Option<usize> {
        let index = self.selected_file?;
        match &self.visible_files {
            Some(visible) => visible.binary_search(&index).ok(),
            None => Some(index),
        }
    }

    /// Row of the selected commit in the filtered history list.
    #[must_use]
    pub fn selected_commit_row(&self) -> Option<usize> {
        let selected = self.selected_commit.as_deref()?;
        let commits = self.snapshot()?.history.commits();
        let index = commits.iter().position(|commit| commit.id == selected)?;
        match &self.visible_commits {
            Some(visible) => visible.binary_search(&index).ok(),
            None => Some(index),
        }
    }

    fn is_file_visible(&self, index: usize) -> bool {
        self.visible_files
            .as_ref()
            .is_none_or(|visible| visible.binary_search(&index).is_ok())
    }

    fn refilter_files(&mut self) {
        let Some(snapshot) = self.load_state.value() else {
            self.visible_files = None;
            self.visible_counts = ChangeCounts::default();
            return;
        };
        self.visible_files = self.file_filter.as_ref().map(|query| {
            (0..snapshot.changes.len())
                .filter(|&ix| query.matches_path(&snapshot.changes[ix].path))
                .collect()
        });
        self.visible_counts = match &self.visible_files {
            Some(visible) => count_changes(visible.iter().map(|&ix| &snapshot.changes[ix])),
            None => self.counts,
        };
    }

    fn refilter_commits(&mut self) {
        let commits = self.load_state.value().map(|s| s.history.commits());
        self.visible_commits = match (&self.commit_filter, commits) {
            (Some(query), Some(commits)) => Some(
                (0..commits.len())
                    .filter(|&ix| query.matches_commit(&commits[ix]))
                    .collect(),
            ),
            _ => None,
        };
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
            self.refilter_files();
            self.refilter_commits();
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

        let previous_file = self.selected_file().map(Path::to_path_buf);
        self.counts = count_changes(snapshot.changes.iter());
        let auto_select_file = previous_file.is_none() && (was_initial_load || was_clean);
        let history_arrived = self
            .snapshot()
            .is_some_and(|s| matches!(s.history, crate::CommitHistory::Loading));
        let auto_select_commit =
            self.selected_commit.is_none() && (was_initial_load || history_arrived);
        self.load_state = LoadState::Ready(snapshot);
        self.refilter_files();
        self.refilter_commits();

        // Selection follows path and commit identity, and only ever names a visible row.
        let Some(snapshot) = self.load_state.value() else {
            return;
        };
        self.selected_file = match previous_file {
            Some(path) => snapshot.changes.iter().position(|c| c.path == path),
            None if auto_select_file => match &self.visible_files {
                Some(visible) => visible.first().copied(),
                None => (!snapshot.changes.is_empty()).then_some(0),
            },
            None => None,
        };
        if self
            .selected_file
            .is_some_and(|index| !self.is_file_visible(index))
        {
            self.selected_file = None;
        }
        if auto_select_commit {
            self.selected_commit = self.visible_commit(0).map(|(_, c)| c.id.clone());
        } else if self.selected_commit_row().is_none() {
            self.selected_commit = None;
        }
    }

    /// Records a repository load failure, clearing any active snapshot and selection so
    /// a failed operation can never be displayed as a clean working tree.
    pub fn apply_failure(&mut self, error: GitError) {
        self.counts = ChangeCounts::default();
        self.load_state = LoadState::Failed(error);
        self.selected_file = None;
        self.selected_commit = None;
        self.refilter_files();
        self.refilter_commits();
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
        if !self.is_file_visible(index) {
            return false;
        }
        self.selected_file.replace(index) != Some(index)
    }

    /// Selects a commit by exact ID if present in the active snapshot.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_commit(&mut self, commit_id: &str) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        let Some(index) = snapshot
            .history
            .commits()
            .iter()
            .position(|commit| commit.id == commit_id)
        else {
            return false;
        };
        if self
            .visible_commits
            .as_ref()
            .is_some_and(|visible| visible.binary_search(&index).is_err())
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

    /// Moves selection to the next item in the active tab's filtered list.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_next(&mut self) -> bool {
        self.step_selection(|row, len| row.map_or(0, |r| (r + 1).min(len - 1)))
    }

    /// Moves selection to the previous item in the active tab's filtered list.
    ///
    /// Returns `true` if the selection changed.
    pub fn select_previous(&mut self) -> bool {
        self.step_selection(|row, len| row.map_or(len - 1, |r| r.saturating_sub(1)))
    }

    /// Moves the selection to the row `next(current_row, visible_len)` returns.
    fn step_selection(&mut self, next: impl Fn(Option<usize>, usize) -> usize) -> bool {
        match self.active_tab {
            SidebarTab::Changes => {
                let len = self.visible_file_count();
                if len == 0 {
                    return false;
                }
                let row = next(self.selected_file_row(), len);
                let index = match &self.visible_files {
                    Some(visible) => visible[row],
                    None => row,
                };
                self.selected_file.replace(index) != Some(index)
            }
            SidebarTab::History => {
                let len = self.visible_commit_count();
                if len == 0 {
                    return false;
                }
                let row = next(self.selected_commit_row(), len);
                let Some((_, commit)) = self.visible_commit(row) else {
                    return false;
                };
                if self.selected_commit.as_deref() == Some(commit.id.as_str()) {
                    return false;
                }
                self.selected_commit = Some(commit.id.clone());
                true
            }
        }
    }
}

fn count_changes<'a>(changes: impl Iterator<Item = &'a FileChange>) -> ChangeCounts {
    let mut counts = ChangeCounts::default();
    for change in changes {
        if change.is_conflicted() {
            counts.conflicts += 1;
            continue;
        }
        counts.staged += usize::from(change.has_staged());
        counts.fully_staged += usize::from(change.has_staged() && !change.has_unstaged());
    }
    counts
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

    fn sample_commit(id: &str, summary: &str) -> CommitSummary {
        CommitSummary {
            id: id.to_owned(),
            short_id: id.to_owned(),
            parents: Arc::from([]),
            refs: Arc::from([]),
            summary: summary.to_owned(),
            body: None,
            author_name: "Author".to_owned(),
            author_email: String::new(),
            timestamp_display: String::new(),
            changed_files: Arc::from([]),
            diff: FileDiff::Unavailable {
                reason: "test fixture".to_owned(),
            },
        }
    }

    fn filter_fixture() -> RepositorySnapshot {
        let mut snapshot = sample_snapshot(vec![
            sample_change("README.md", None, Some(FileStatus::Modified)),
            sample_change("src/ui/view.rs", Some(FileStatus::Modified), None),
            sample_change("src/core.rs", None, Some(FileStatus::Untracked)),
            sample_change("src/ui/theme.rs", Some(FileStatus::Added), None),
        ]);
        snapshot.history = CommitHistory::Available(Arc::from(vec![
            sample_commit("aaaa1111", "Add theme"),
            sample_commit("bbbb2222", "Fix staging"),
            sample_commit("cccc3333", "Theme contrast"),
        ]));
        snapshot
    }

    #[test]
    fn file_filter_limits_rows_counts_and_selection() {
        let mut state = RepositoryState::new();
        state.apply_snapshot(filter_fixture());
        assert_eq!(state.selected_file(), Some(Path::new("README.md")));

        assert!(state.set_file_filter("  SRC/UI "));
        assert!(!state.set_file_filter("src/ui"), "same trimmed query");
        assert_eq!(state.visible_file_count(), 2);
        let rows: Vec<_> = state.visible_files().map(|c| c.path.clone()).collect();
        assert_eq!(
            rows,
            [
                PathBuf::from("src/ui/view.rs"),
                PathBuf::from("src/ui/theme.rs")
            ]
        );
        assert_eq!(state.visible_counts().fully_staged, 2);
        assert_eq!(state.counts().fully_staged, 2);
        assert_eq!(state.counts().staged, 2);
        // The hidden selection is dropped rather than left off-screen.
        assert_eq!(state.selected_file(), None);
        assert!(
            !state.select_file(Path::new("README.md")),
            "hidden rows cannot be selected"
        );

        // Navigation walks visible rows only.
        assert!(state.select_next());
        assert_eq!(state.selected_file(), Some(Path::new("src/ui/view.rs")));
        assert_eq!(state.selected_file_row(), Some(0));
        assert!(state.select_next());
        assert_eq!(state.selected_file(), Some(Path::new("src/ui/theme.rs")));
        assert!(!state.select_next());
        assert!(state.select_previous());
        assert_eq!(state.selected_file(), Some(Path::new("src/ui/view.rs")));

        // The filter and the visible selection survive a refresh.
        state.begin_load(true);
        state.apply_snapshot(filter_fixture());
        assert_eq!(state.file_filter().map(TextQuery::as_str), Some("SRC/UI"));
        assert_eq!(state.visible_file_count(), 2);
        assert_eq!(state.selected_file(), Some(Path::new("src/ui/view.rs")));

        assert!(state.set_file_filter(""));
        assert_eq!(state.visible_file_count(), 4);
        assert_eq!(state.selected_file(), Some(Path::new("src/ui/view.rs")));
    }

    #[test]
    fn first_load_with_a_filter_selects_the_first_visible_file() {
        let mut state = RepositoryState::new();
        assert!(state.set_file_filter("core"));
        state.begin_load(false);
        assert_eq!(state.visible_file_count(), 0);
        state.apply_snapshot(filter_fixture());
        assert_eq!(state.selected_file(), Some(Path::new("src/core.rs")));
        assert_eq!(state.visible_counts().staged, 0);

        assert!(state.set_file_filter("nothing matches"));
        assert_eq!(state.visible_file_count(), 0);
        assert_eq!(state.visible_file(0), None);
        assert!(!state.select_next());
    }

    #[test]
    fn commit_filter_limits_history_rows_and_selection() {
        let mut state = RepositoryState::new();
        state.apply_snapshot(filter_fixture());
        state.set_tab(SidebarTab::History);
        assert!(state.select_commit("bbbb2222"));

        assert!(state.set_commit_filter("theme"));
        assert_eq!(state.visible_commit_count(), 2);
        assert_eq!(state.visible_commit(1).map(|(ix, _)| ix), Some(2));
        assert_eq!(state.selected_commit(), None);
        assert!(!state.select_commit("bbbb2222"));
        assert!(state.select_previous());
        assert_eq!(state.selected_commit(), Some("cccc3333"));
        assert_eq!(state.selected_commit_row(), Some(1));

        assert!(state.set_commit_filter("BBBB"));
        assert_eq!(
            state.visible_commit(0).map(|(_, c)| c.id.as_str()),
            Some("bbbb2222")
        );
        assert!(state.set_commit_filter(""));
        assert_eq!(state.visible_commit_count(), 3);
    }
}
