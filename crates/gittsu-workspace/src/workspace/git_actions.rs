//! Repository mutations driven from the workspace: staging, hunks, discard, commit,
//! branches, remote sync, and clone.
//!
//! Every operation runs the injected [`GitOperations`] on GPUI's background executor.
//! Operations are serialized (one at a time), tagged with a generation so a late result
//! can never be applied to a newer operation, and followed by a repository refresh so
//! the UI always reflects Git's real state, including after failures.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gittsu_core::{
    BranchSummary, CancellationToken, CommitMessage, DiffSide, FileChange, FileDiff, FileStatus,
    GitError, GitOperations, HunkSelection, OperationContext, OperationProgress, RepositoryId,
    RepositorySummary, SyncAction, clone_directory_name, validate_branch_name,
};
use gittsu_ui::{NoticeTone, TextInput, TextInputEvent, Theme};
use gpui::{AppContext as _, Context, Entity, Focusable, SharedString, Subscription, Window};

use super::{OpenMenu, WorkspaceView};

/// How often progress from a running remote operation is copied into the view.
const PROGRESS_POLL_INTERVAL: Duration = Duration::from_millis(120);

/// Kind of repository mutation in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    /// Staging whole files.
    Stage,
    /// Unstaging whole files.
    Unstage,
    /// Staging or unstaging one hunk.
    Hunk,
    /// Discarding working-tree changes.
    Discard,
    /// Creating a commit.
    Commit,
    /// Creating and switching to a branch.
    CreateBranch,
    /// Switching branches.
    SwitchBranch,
    /// `git fetch`.
    Fetch,
    /// Fast-forward `git pull`.
    Pull,
    /// `git push` (including publishing a branch).
    Push,
    /// `git clone`.
    Clone,
}

impl OperationKind {
    /// Network operations report progress and can be cancelled.
    #[must_use]
    pub const fn is_remote(self) -> bool {
        matches!(self, Self::Fetch | Self::Pull | Self::Push | Self::Clone)
    }
}

/// The operation currently running, shown in the toolbar or dialog.
pub(super) struct RunningOperation {
    pub(super) kind: OperationKind,
    pub(super) label: SharedString,
    pub(super) cancel: Option<CancellationToken>,
    pub(super) progress: Option<OperationProgress>,
}

/// Repository-scoped outcome shown in the status bar.
pub(super) struct NoticeState {
    pub(super) tone: NoticeTone,
    pub(super) title: SharedString,
    pub(super) message: Option<SharedString>,
    pub(super) detail: Option<SharedString>,
    pub(super) show_detail: bool,
}

impl NoticeState {
    pub(super) fn success(title: impl Into<SharedString>) -> Self {
        Self {
            tone: NoticeTone::Success,
            title: title.into(),
            message: None,
            detail: None,
            show_detail: false,
        }
    }

    pub(super) fn from_error(error: &GitError) -> Self {
        if matches!(error, GitError::OperationCancelled) {
            return Self {
                tone: NoticeTone::Info,
                title: error.user_title().into(),
                message: Some("Refresh and verify the result before retrying. Git may already have applied changes.".into()),
                detail: None,
                show_detail: false,
            };
        }
        Self {
            tone: NoticeTone::Error,
            title: error.user_title().into(),
            message: Some(error.user_message().into()),
            detail: error
                .technical_detail()
                .filter(|detail| !detail.trim().is_empty())
                .map(Into::into),
            show_detail: false,
        }
    }
}

/// Modal dialog currently open.
pub(super) enum DialogState {
    /// Confirm discarding the working-tree changes of `changes`.
    ConfirmDiscard {
        changes: Arc<[FileChange]>,
        repo: RepositoryId,
        generation: u64,
        review: Option<[u8; 32]>,
    },
    /// Name a new branch created from `HEAD`.
    NewBranch { error: Option<SharedString> },
    /// Clone a remote repository.
    Clone {
        error: Option<SharedString>,
        /// `true` once the user typed a destination (stop deriving it from the URL).
        path_edited: bool,
    },
}

/// Branch list shown in the branch dropdown.
pub(super) enum BranchListState {
    Idle,
    Loading,
    Loaded(Arc<[BranchSummary]>),
    Failed(GitError),
}

/// Text inputs owned by the workspace.
pub(super) struct WorkspaceInputs {
    pub(super) commit_summary: Entity<TextInput>,
    pub(super) commit_description: Entity<TextInput>,
    pub(super) branch_name: Entity<TextInput>,
    pub(super) clone_url: Entity<TextInput>,
    pub(super) clone_path: Entity<TextInput>,
}

impl WorkspaceInputs {
    /// Creates every editable field of the workspace with the current theme.
    pub(super) fn new(theme: &Theme, cx: &mut Context<WorkspaceView>) -> Self {
        Self {
            commit_summary: cx
                .new(|cx| TextInput::new(*theme, cx).placeholder("Summary (required)")),
            commit_description: cx.new(|cx| {
                TextInput::new(*theme, cx)
                    .multiline(3)
                    .placeholder("Description")
            }),
            branch_name: cx.new(|cx| TextInput::new(*theme, cx).placeholder("feature/my-change")),
            clone_url: cx.new(|cx| {
                TextInput::new(*theme, cx).placeholder("https://github.com/owner/repository.git")
            }),
            clone_path: cx.new(|cx| TextInput::new(*theme, cx).placeholder("Local folder")),
        }
    }

    /// Wires input events (typing, Enter) and OS appearance changes to the view.
    pub(super) fn subscribe(
        &self,
        window: &mut Window,
        cx: &mut Context<WorkspaceView>,
    ) -> Vec<Subscription> {
        vec![
            cx.subscribe(&self.commit_summary, |_, _, _: &TextInputEvent, cx| {
                cx.notify();
            }),
            cx.subscribe(
                &self.branch_name,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => {
                        this.create_branch_from_dialog(cx);
                    }
                    TextInputEvent::Changed => {
                        if let Some(DialogState::NewBranch { error }) = this.dialog.as_mut() {
                            *error = None;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &self.clone_url,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => {
                        this.start_clone(cx);
                    }
                    TextInputEvent::Changed => this.on_clone_url_changed(cx),
                },
            ),
            cx.subscribe(
                &self.clone_path,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => {
                        this.start_clone(cx);
                    }
                    TextInputEvent::Changed => this.on_clone_path_changed(cx),
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.system_appearance = super::mode_for_appearance(window.appearance());
                this.apply_theme(cx);
            }),
        ]
    }

    pub(super) fn all(&self) -> [&Entity<TextInput>; 5] {
        [
            &self.commit_summary,
            &self.commit_description,
            &self.branch_name,
            &self.clone_url,
            &self.clone_path,
        ]
    }
}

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
    /// Returns `true` when a [`GitOperations`] implementation was injected.
    #[must_use]
    pub fn git_operations_available(&self) -> bool {
        self.services.git_operations.is_some()
    }

    /// Returns `true` while a repository operation runs.
    #[must_use]
    pub const fn is_operation_running(&self) -> bool {
        self.operation.is_some()
    }

    /// Kind of the running operation, if any.
    #[must_use]
    pub fn running_operation_kind(&self) -> Option<OperationKind> {
        self.operation.as_ref().map(|operation| operation.kind)
    }

    /// Latest progress reported by the running operation.
    #[must_use]
    pub fn operation_progress(&self) -> Option<&OperationProgress> {
        self.operation.as_ref()?.progress.as_ref()
    }

    /// Title of the notice currently shown, if any.
    #[must_use]
    pub fn notice_title(&self) -> Option<&str> {
        self.notice.as_ref().map(|notice| notice.title.as_ref())
    }

    /// Reason mutations are unavailable, for disabled-control tooltips.
    pub(super) fn mutation_blocker(&self) -> Option<&'static str> {
        if self.services.git_operations.is_none() {
            Some("Install Git 2.30 or newer to stage, commit, and sync")
        } else if self.operation.is_some() {
            Some("Another Git operation is running")
        } else if self.state.load_state().is_loading() {
            Some("Waiting for current repository status")
        } else {
            None
        }
    }

    /// Starts `work` on the background executor unless another operation is running.
    ///
    /// `on_done` runs on the UI thread with the result; it is skipped if a newer
    /// operation replaced this one.
    fn start_operation<T, W, D>(
        &mut self,
        kind: OperationKind,
        label: impl Into<SharedString>,
        work: W,
        on_done: D,
        cx: &mut Context<Self>,
    ) -> bool
    where
        T: Send + 'static,
        W: FnOnce(&dyn GitOperations, &OperationContext) -> Result<T, GitError> + Send + 'static,
        D: FnOnce(&mut Self, Result<T, GitError>, &mut Context<Self>) + 'static,
    {
        let Some(ops) = self.services.git_operations.clone() else {
            self.notice = Some(NoticeState::from_error(&GitError::GitUnavailable {
                detail: String::new(),
            }));
            cx.notify();
            return false;
        };
        if self.operation.is_some()
            || (kind != OperationKind::Clone
                && (self.state.load_state().is_loading() || self.dialog.is_some()))
        {
            return false;
        }

        self.operation_generation = self.operation_generation.wrapping_add(1);
        let generation = self.operation_generation;
        let cancel = CancellationToken::new();
        let latest_progress: Arc<Mutex<Option<OperationProgress>>> = Arc::default();
        let sink = Arc::clone(&latest_progress);
        let ctx = OperationContext::new(
            cancel.clone(),
            Arc::new(move |progress| {
                *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
            }),
        );
        let label = label.into();
        tracing::debug!(?kind, generation, "starting git operation");
        self.operation = Some(RunningOperation {
            kind,
            label,
            cancel: Some(cancel.clone()),
            progress: None,
        });
        self.notice = None;

        self.operation_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(ops.as_ref(), &ctx) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.operation_generation != generation {
                    return;
                }
                view.operation = None;
                view.progress_task = None;
                on_done(view, result, cx);
                view.drain_changes(cx);
                cx.notify();
            });
        }));

        if kind.is_remote() {
            self.progress_task = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(PROGRESS_POLL_INTERVAL).await;
                    let latest = latest_progress
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone();
                    let still_running = this
                        .update(cx, |view, cx| {
                            if view.operation_generation != generation {
                                return false;
                            }
                            let Some(operation) = view.operation.as_mut() else {
                                return false;
                            };
                            if operation.progress != latest {
                                operation.progress = latest;
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !still_running {
                        break;
                    }
                }
            }));
        }
        cx.notify();
        true
    }

    /// Shows the outcome of a repository-scoped operation and refreshes that repository.
    fn finish_repository_operation(
        &mut self,
        repo_id: &RepositoryId,
        kind: OperationKind,
        result: Result<(), GitError>,
        success: Option<NoticeState>,
        cx: &mut Context<Self>,
    ) {
        let notice = match result {
            Ok(()) => {
                self.record_activity(
                    repo_id,
                    success.as_ref().map_or_else(
                        || super::status_bar::activity_verb_for_operation(kind).into(),
                        |notice| notice.title.clone(),
                    ),
                    cx,
                );
                success
            }
            Err(error) => Some(NoticeState::from_error(&error)),
        };
        if self.active_repo_id.as_ref() == Some(repo_id) {
            self.notice = notice;
            self.manual_refresh_generation = None;
            self.load_active_repository(true, cx);
        } else if let Some(notice) = notice {
            self.sessions.notices.insert(repo_id.clone(), notice);
        }
    }

    /// Runs a repository-scoped operation returning `()` and refreshes afterwards.
    fn start_repository_operation<W>(
        &mut self,
        kind: OperationKind,
        label: impl Into<SharedString>,
        success: Option<NoticeState>,
        work: W,
        cx: &mut Context<Self>,
    ) -> bool
    where
        W: FnOnce(
                &dyn GitOperations,
                &RepositorySummary,
                &OperationContext,
            ) -> Result<(), GitError>
            + Send
            + 'static,
    {
        let Some(summary) = self.state.snapshot().map(|snap| snap.summary.clone()) else {
            return false;
        };
        let repo_id = summary.id.clone();
        self.start_operation(
            kind,
            label,
            move |ops, ctx| work(ops, &summary, ctx),
            move |view, result, cx| {
                view.finish_repository_operation(&repo_id, kind, result, success, cx);
            },
            cx,
        )
    }

    /// Requests cancellation of the current local or remote operation.
    pub fn cancel_operation(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.operation.as_ref().and_then(|op| op.cancel.as_ref()) {
            cancel.cancel();
            self.progress_task = None;
            if let Some(operation) = &mut self.operation {
                operation.progress = None;
                operation.label = "Cancelling…".into();
            }
            cx.notify();
        }
    }

    /// Dismisses the status message and its details.
    pub fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        if self.notice.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn toggle_notice_detail(&mut self, cx: &mut Context<Self>) {
        if let Some(notice) = self.notice.as_mut() {
            notice.show_detail = !notice.show_detail;
            cx.notify();
        }
    }

    /// Stages the working-tree state of `paths`.
    pub fn stage_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        if paths.is_empty() {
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
        if paths.is_empty() {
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

    /// Header checkbox: unstages everything when every file is fully staged, otherwise
    /// stages every file.
    pub fn toggle_all_staged(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(snapshot) = self.state.snapshot() else {
            return false;
        };
        let all_staged = !snapshot.changes.is_empty() && snapshot.changes.iter().all(fully_staged);
        let paths: Vec<PathBuf> = snapshot
            .changes
            .iter()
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

    /// Opens the discard confirmation for `paths` (all files with unstaged changes when
    /// `None`). Nothing is discarded until [`Self::confirm_discard`].
    pub fn request_discard(&mut self, paths: Option<&[PathBuf]>, cx: &mut Context<Self>) {
        let Some(snapshot) = self.state.snapshot() else {
            return;
        };
        let changes: Vec<FileChange> = snapshot
            .changes
            .iter()
            .filter(|change| change.has_unstaged())
            .filter(|change| {
                paths.is_none_or(|paths| paths.iter().any(|path| path == &change.path))
            })
            .cloned()
            .collect();
        if changes.is_empty() || self.mutation_blocker().is_some() {
            return;
        }
        let Some(ops) = self.services.git_operations.clone() else {
            return;
        };
        if self.dialog.is_some() {
            return;
        }
        let summary = snapshot.summary.clone();
        let changes: Arc<[FileChange]> = changes.into();
        self.open_menu = None;
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        let dialog = self.dialog_generation;
        self.dialog = Some(DialogState::ConfirmDiscard {
            changes: Arc::clone(&changes),
            repo: summary.id.clone(),
            generation: self.request_generation,
            review: None,
        });
        let window = self.window;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |view, cx| {
                if view.dialog_generation == dialog {
                    let _ = window.update(cx, |_, window, cx| {
                        view.return_focus = window.focused(cx);
                        window.focus(&view.cancel_focus, cx);
                    });
                }
            });
        });
        self.review_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { ops.review_discard(&summary, &changes) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.dialog_generation != dialog {
                    return;
                }
                match result {
                    Ok(token) => {
                        if let Some(DialogState::ConfirmDiscard { review, .. }) = &mut view.dialog {
                            *review = Some(token);
                        }
                    }
                    Err(error) => {
                        view.dismiss_dialog(cx);
                        view.notice = Some(NoticeState::from_error(&error));
                        view.load_active_repository(true, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Discards only a fully reviewed selection from the current snapshot.
    pub fn confirm_discard(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::ConfirmDiscard {
            changes,
            repo,
            generation,
            review: Some(review),
        }) = &self.dialog
        else {
            return false;
        };
        if self.mutation_blocker().is_some()
            || self.active_repo_id.as_ref() != Some(repo)
            || *generation != self.request_generation
            || self.state.snapshot().is_none_or(|s| s.summary.id != *repo)
        {
            self.dismiss_dialog(cx);
            cx.notify();
            return false;
        }
        let changes = Arc::clone(changes);
        let review = *review;
        self.dismiss_dialog(cx);
        let count = changes.len();
        self.start_repository_operation(
            OperationKind::Discard,
            "Discarding changes",
            Some(NoticeState::success(format!(
                "Discarded changes in {count} file{}",
                if count == 1 { "" } else { "s" }
            ))),
            move |ops, repo, ctx| ops.discard_changes(repo, &changes, review, ctx),
            cx,
        )
    }

    /// Number of files with staged changes.
    #[must_use]
    pub fn staged_file_count(&self) -> usize {
        self.state.counts().staged
    }

    /// Why the commit button is disabled, if it is.
    pub(super) fn commit_blocker(&self, cx: &gpui::App) -> Option<&'static str> {
        if let Some(blocker) = self.mutation_blocker() {
            return Some(blocker);
        }
        if self.state.snapshot().is_none() {
            return Some("Open a repository first");
        }
        if self.dialog.is_some() {
            return Some("Close the dialog first");
        }
        if self.state.counts().conflicts > 0 {
            return Some("Resolve all conflicts before committing");
        }
        if self.staged_file_count() == 0 {
            return Some("Stage the changes you want to commit");
        }
        if self.inputs.commit_summary.read(cx).text().trim().is_empty() {
            return Some("Enter a commit summary");
        }
        None
    }

    /// Commits the staged changes with the summary and description inputs.
    pub fn commit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.commit_blocker(cx).is_some() {
            return false;
        }
        let message = CommitMessage::new(
            self.inputs.commit_summary.read(cx).text(),
            self.inputs.commit_description.read(cx).text(),
        );
        if let Err(error) = message.to_message_text() {
            self.notice = Some(NoticeState::from_error(&error));
            cx.notify();
            return false;
        }
        let Some(snapshot) = self.state.snapshot() else {
            return false;
        };
        let summary = snapshot.summary.clone();
        let branch = snapshot.branch.display_name();
        let repo_id = summary.id.clone();
        let revision = self.draft_revision(cx);
        self.start_operation(
            OperationKind::Commit,
            "Committing",
            move |ops, ctx| ops.commit(&summary, &message, ctx),
            move |view, result, cx| {
                if result.is_ok() {
                    view.clear_submitted_draft(&repo_id, revision, cx);
                }
                let success = result.as_ref().ok().map(|outcome| {
                    if outcome.short_id.is_empty() {
                        NoticeState::success("Commit created. Refresh History to verify its ID.")
                    } else {
                        NoticeState::success(format!("Committed {} to {branch}", outcome.short_id))
                    }
                });
                view.finish_repository_operation(
                    &repo_id,
                    OperationKind::Commit,
                    result.map(drop),
                    success,
                    cx,
                );
            },
            cx,
        )
    }

    /// Opens or closes the branch dropdown, loading the branch list when opening.
    pub fn toggle_branch_menu(&mut self, cx: &mut Context<Self>) {
        if self.is_menu_open(OpenMenu::Branch) {
            self.close_menus(cx);
            return;
        }
        let Some(summary) = self.state.snapshot().map(|snap| snap.summary.clone()) else {
            return;
        };
        let repo_id = summary.id.clone();
        self.open_menu = Some(OpenMenu::Branch);
        self.branch_generation = self.branch_generation.wrapping_add(1);
        let generation = self.branch_generation;
        self.branches = BranchListState::Loading;
        let backend = Arc::clone(&self.backend);
        self.branch_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.load_branches(&summary) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.branch_generation != generation
                    || view.active_repo_id.as_ref() != Some(&repo_id)
                {
                    return;
                }
                view.branches = match result {
                    Ok(branches) => BranchListState::Loaded(Arc::from(branches)),
                    Err(error) => BranchListState::Failed(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Switches to a specific local or remote branch.
    pub fn switch_branch(&mut self, branch: BranchSummary, cx: &mut Context<Self>) -> bool {
        self.open_menu = None;
        let label = format!("Switching to {}", branch.name);
        let success = NoticeState::success(format!("Switched to {}", branch.name));
        self.start_repository_operation(
            OperationKind::SwitchBranch,
            label,
            Some(success),
            move |ops, repo, ctx| ops.switch_branch(repo, &branch, ctx),
            cx,
        )
    }

    /// Opens the new-branch dialog and focuses its name field.
    pub fn open_new_branch_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.open_menu = None;
        self.inputs
            .branch_name
            .update(cx, |input, cx| input.set_text("", cx));
        self.return_focus = window.focused(cx);
        self.dialog = Some(DialogState::NewBranch { error: None });
        let focus = self.inputs.branch_name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Creates the branch named in the new-branch dialog and switches to it.
    pub fn create_branch_from_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.dialog, Some(DialogState::NewBranch { .. })) {
            return false;
        }
        let name = self.inputs.branch_name.read(cx).text().trim().to_owned();
        if let Err(error) = validate_branch_name(&name) {
            self.dialog = Some(DialogState::NewBranch {
                error: Some(error.user_message().into()),
            });
            cx.notify();
            return false;
        }
        self.dismiss_dialog(cx);
        let success = NoticeState::success(format!("Created and switched to {name}"));
        self.start_repository_operation(
            OperationKind::CreateBranch,
            format!("Creating {name}"),
            Some(success),
            move |ops, repo, ctx| ops.create_branch(repo, &name, ctx),
            cx,
        )
    }

    /// Runs the toolbar's sync action (publish / fetch / pull / push).
    pub fn run_sync_action(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(branch) = self.state.snapshot().map(|snap| snap.branch.clone()) else {
            return false;
        };
        match branch.sync_action() {
            SyncAction::Fetch { remote } => self.start_repository_operation(
                OperationKind::Fetch,
                format!("Fetching {remote}"),
                Some(NoticeState::success(format!("Fetched {remote}"))),
                |ops, repo, ctx| ops.fetch(repo, ctx),
                cx,
            ),
            SyncAction::Pull { remote, .. } => self.start_repository_operation(
                OperationKind::Pull,
                format!("Pulling {remote}"),
                Some(NoticeState::success(format!("Pulled from {remote}"))),
                |ops, repo, ctx| ops.pull(repo, ctx),
                cx,
            ),
            SyncAction::Push { remote, .. } => self.start_repository_operation(
                OperationKind::Push,
                format!("Pushing to {remote}"),
                Some(NoticeState::success(format!("Pushed to {remote}"))),
                move |ops, repo, ctx| ops.push(repo, &branch, ctx),
                cx,
            ),
            SyncAction::PublishBranch => self.start_repository_operation(
                OperationKind::Push,
                "Publishing branch",
                Some(NoticeState::success("Published branch")),
                move |ops, repo, ctx| ops.push(repo, &branch, ctx),
                cx,
            ),
            SyncAction::PublishRepository | SyncAction::Unavailable => false,
        }
    }

    /// Fetches the current branch's remote regardless of the toolbar action.
    pub fn fetch(&mut self, cx: &mut Context<Self>) -> bool {
        self.start_repository_operation(
            OperationKind::Fetch,
            "Fetching",
            Some(NoticeState::success("Fetched")),
            |ops, repo, ctx| ops.fetch(repo, ctx),
            cx,
        )
    }

    /// Opens the clone dialog and focuses the URL field.
    pub fn open_clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.is_some() {
            return;
        }
        self.open_menu = None;
        let default_dir = self
            .services
            .default_clone_dir
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        self.inputs
            .clone_url
            .update(cx, |input, cx| input.set_text("", cx));
        self.inputs
            .clone_path
            .update(cx, |input, cx| input.set_text(default_dir, cx));
        self.return_focus = window.focused(cx);
        self.dialog = Some(DialogState::Clone {
            error: None,
            path_edited: false,
        });
        let focus = self.inputs.clone_url.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Derives the destination from the URL until the user edits the destination.
    pub(super) fn on_clone_url_changed(&mut self, cx: &mut Context<Self>) {
        let Some(DialogState::Clone { path_edited, error }) = self.dialog.as_mut() else {
            return;
        };
        *error = None;
        if *path_edited {
            cx.notify();
            return;
        }
        let url = self.inputs.clone_url.read(cx).text().to_owned();
        let Some(base) = self.services.default_clone_dir.clone() else {
            cx.notify();
            return;
        };
        let destination = clone_directory_name(&url).map_or(base.clone(), |name| base.join(name));
        self.inputs.clone_path.update(cx, |input, cx| {
            input.set_text(destination.display().to_string(), cx);
        });
        cx.notify();
    }

    pub(super) fn on_clone_path_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(DialogState::Clone { path_edited, error }) = self.dialog.as_mut() {
            *path_edited = true;
            *error = None;
            cx.notify();
        }
    }

    /// Lets the user pick the folder the repository is cloned into.
    pub fn choose_clone_parent(&mut self, cx: &mut Context<Self>) {
        let Some(pick_folder) = self.services.pick_folder.clone() else {
            return;
        };
        let generation = self.dialog_generation;
        let initial = self.services.default_clone_dir.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { pick_folder(initial.as_deref()) })
                .await;
            if let Some(parent) = picked {
                let _ = this.update(cx, |view, cx| {
                    if view.dialog_generation != generation || view.operation.is_some() {
                        return;
                    }
                    let url = view.inputs.clone_url.read(cx).text().to_owned();
                    let destination =
                        clone_directory_name(&url).map_or(parent.clone(), |name| parent.join(name));
                    view.inputs.clone_path.update(cx, |input, cx| {
                        input.set_text(destination.display().to_string(), cx);
                    });
                    if let Some(DialogState::Clone { path_edited, .. }) = view.dialog.as_mut() {
                        *path_edited = true;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Clones the URL from the clone dialog, then opens the new repository.
    pub fn start_clone(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.dialog, Some(DialogState::Clone { .. })) {
            return false;
        }
        let url = self.inputs.clone_url.read(cx).text().trim().to_owned();
        let destination = PathBuf::from(self.inputs.clone_path.read(cx).text().trim());
        let problem = if url.is_empty() {
            Some("Enter the URL of the repository to clone.")
        } else if !destination.has_root() {
            Some("Choose a full local path to clone into.")
        } else {
            None
        };
        if let Some(problem) = problem {
            if let Some(DialogState::Clone { error, .. }) = self.dialog.as_mut() {
                *error = Some(problem.into());
            }
            cx.notify();
            return false;
        }
        let name = clone_directory_name(&url).unwrap_or_else(|| "repository".to_owned());
        let generation = self.dialog_generation;
        self.start_operation(
            OperationKind::Clone,
            format!("Cloning {name}"),
            move |ops, ctx| ops.clone_repository(&url, &destination, ctx),
            move |view, result, cx| {
                if generation != view.dialog_generation
                    || !matches!(view.dialog, Some(DialogState::Clone { .. }))
                {
                    return;
                }
                match result {
                    Ok(path) => {
                        view.dismiss_dialog(cx);
                        view.open_repository_path(path, cx);
                        if let Some(id) = view.active_repo_id.clone() {
                            view.record_activity(&id, format!("Cloned {name}"), cx);
                        }
                        view.notice = Some(NoticeState::success(format!("Cloned {name}")));
                    }
                    Err(error) => {
                        tracing::warn!("clone failed");
                        if let Some(DialogState::Clone { error: slot, .. }) = view.dialog.as_mut() {
                            *slot = Some(error.user_message().into());
                        } else {
                            view.notice = Some(NoticeState::from_error(&error));
                        }
                    }
                }
            },
            cx,
        )
    }

    /// Closes the open dialog unless its operation is still running.
    pub fn close_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        if self.dialog.is_none() {
            return false;
        }
        if self.running_operation_kind() == Some(OperationKind::Clone) {
            return false;
        }
        self.dismiss_dialog(cx);
        self.drain_changes(cx);
        cx.notify();
        true
    }
}
