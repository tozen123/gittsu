use super::{OperationKind, WorkspaceView};
use gittsu_core::{DiffSide, FileChange, FileDiff, FileStatus, HunkSelection};
use gpui::Context;
use std::path::{Path, PathBuf};

/// Paths Git must see to stage or unstage `change` as a whole (both sides of a rename).
fn change_paths(change: &FileChange) -> Vec<PathBuf> {
    let mut paths = vec![change.path.clone()];
    if let Some(previous) = &change.previous_path {
        paths.push(previous.clone());
    }
    paths
}

/// `true` when every change of the file is staged.
const fn fully_staged(change: &FileChange) -> bool {
    change.has_staged() && !change.has_unstaged()
}

impl WorkspaceView {
    fn includes_conflict(&self, paths: &[PathBuf]) -> bool {
        self.state.counts().conflicts > 0
            && self.state.snapshot().is_some_and(|snap| {
                snap.changes
                    .iter()
                    .any(|change| change.is_conflicted() && paths.contains(&change.path))
            })
    }

    /// Stages the working-tree state of `paths`.
    pub fn stage_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        if paths.is_empty() || self.includes_conflict(&paths) {
            return false;
        }
        self.start_repository_operation(
            OperationKind::Stage,
            "Staging",
            None,
            move |ops, repo, ctx| ops.stage_paths(repo, &paths, ctx),
            cx,
        )
    }

    /// Unstages `paths`, keeping their working-tree content.
    pub fn unstage_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        if paths.is_empty() || self.includes_conflict(&paths) {
            return false;
        }
        self.start_repository_operation(
            OperationKind::Unstage,
            "Unstaging",
            None,
            move |ops, repo, ctx| ops.unstage_paths(repo, &paths, ctx),
            cx,
        )
    }

    /// Checkbox behaviour for one file: a fully staged file is unstaged, anything else
    /// (unstaged or partially staged) is staged completely.
    pub fn toggle_file_staged(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(change) = self
            .state
            .snapshot()
            .and_then(|snap| snap.changes.iter().find(|c| c.path == path))
            .cloned()
        else {
            return false;
        };
        if fully_staged(&change) {
            self.unstage_paths(change_paths(&change), cx)
        } else {
            self.stage_paths(change_paths(&change), cx)
        }
    }

    /// Header checkbox: unstages every shown file when all of them are fully staged,
    /// otherwise stages every shown file. Files hidden by the filter are left untouched.
    pub fn toggle_all_staged(&mut self, cx: &mut Context<Self>) -> bool {
        if self.state.visible_file_count() == 0 || self.state.visible_counts().conflicts > 0 {
            return false;
        }
        let all_staged = self.state.visible_files().all(fully_staged);
        let paths: Vec<PathBuf> = self
            .state
            .visible_files()
            .filter(|change| all_staged || change.has_unstaged())
            .flat_map(change_paths)
            .collect();
        if all_staged {
            self.unstage_paths(paths, cx)
        } else {
            self.stage_paths(paths, cx)
        }
    }

    /// The diff side shown for the selected file.
    #[must_use]
    pub const fn diff_side(&self) -> DiffSide {
        self.diff_side
    }

    /// Shows the staged or unstaged side of the selected file.
    pub fn set_diff_side(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        if self.diff_side == side {
            return;
        }
        self.diff_side = side;
        self.loaded_file_diff = None;
        self.sync_selected_diff(cx);
        cx.notify();
    }

    /// Label of the per-hunk action for the current diff, when hunks can be (un)staged.
    #[must_use]
    pub fn hunk_action_label(&self) -> Option<&'static str> {
        if self.mutation_blocker().is_some() || self.diff_loading || self.diff_error.is_some() {
            return None;
        }
        let change = self.state.selected_file_change()?;
        if change.is_conflicted() {
            return None;
        }
        let status = match self.diff_side {
            DiffSide::Unstaged => change.unstaged,
            DiffSide::Staged => change.staged,
        };
        if status != Some(FileStatus::Modified) {
            return None;
        }
        Some(match self.diff_side {
            DiffSide::Unstaged => "Stage hunk",
            DiffSide::Staged => "Unstage hunk",
        })
    }

    /// Stages (unstaged side) or unstages (staged side) hunk `hunk_index` of the selected
    /// file, as displayed.
    pub fn apply_hunk(&mut self, hunk_index: usize, cx: &mut Context<Self>) -> bool {
        if self.hunk_action_label().is_none() {
            return false;
        }
        let Some(change) = self.state.selected_file_change() else {
            return false;
        };
        let Some(FileDiff::Unified {
            hunks,
            review: Some(review),
            ..
        }) = self.active_file_diff()
        else {
            return false;
        };
        let Some(hunk) = hunks.get(hunk_index) else {
            return false;
        };
        let selection = HunkSelection {
            path: change.path.clone(),
            side: self.diff_side,
            hunk_index,
            expected_header: hunk.header.clone(),
            review: *review,
        };
        let label = match self.diff_side {
            DiffSide::Unstaged => "Staging hunk",
            DiffSide::Staged => "Unstaging hunk",
        };
        self.start_repository_operation(
            OperationKind::Hunk,
            label,
            None,
            move |ops, repo, ctx| ops.apply_hunk(repo, &selection, ctx),
            cx,
        )
    }
}
