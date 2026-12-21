//! Repository mutations driven from the workspace: staging, hunks, discard, commit,
//! branches, remote sync, and clone.
//!
//! Every operation runs the injected [`GitOperations`] on GPUI's background executor.
//! Operations are serialized (one at a time), tagged with a generation so a late result
//! can never be applied to a newer operation, and followed by a repository refresh so
//! the UI always reflects Git's real state, including after failures.

mod branches;
mod clone;
mod commit;
pub(super) mod conflicts;
pub(super) mod context_actions;
mod discard;
mod staging;
mod sync;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gittsu_core::{
    BranchSummary, CancellationToken, FileChange, GitError, GitOperations, OperationContext,
    OperationProgress, RepositoryId, RepositorySummary, SidebarTab,
};
use gittsu_ui::{NoticeTone, TextInput, TextInputEvent, Theme};
use gpui::{AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::WorkspaceView;

/// How often progress from a running remote operation is copied into the view.
const PROGRESS_POLL_INTERVAL: Duration = Duration::from_millis(120);

/// Kind of repository mutation in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    /// Opening the working copy in an IDE.
    OpenConflict,
    /// Staging a reviewed resolution.
    ResolveConflict,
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
    /// Appending a pattern to `.gitignore`.
    Ignore,
    /// Amending `HEAD`.
    AmendCommit,
    /// Reverting a commit.
    RevertCommit,
    /// Cherry-picking a commit.
    CherryPick,
    /// Soft-resetting `HEAD` to `HEAD~1`.
    UndoCommit,
    /// Creating a tag at a commit.
    CreateTag,
    /// Checking out a commit in detached `HEAD`.
    CheckoutCommit,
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

/// Commit metadata captured when opening a commit-scoped dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CommitTarget {
    pub(super) id: String,
    pub(super) short_id: String,
    pub(super) summary: String,
}

/// Mutating commit action requiring a confirmation prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommitContextAction {
    UndoLastCommit,
    RevertCommit,
    CherryPick,
    CheckoutCommit,
}

#[derive(Clone)]
pub(super) enum BranchDestination {
    Existing(BranchSummary),
    New {
        name: String,
        start_point: Option<CommitTarget>,
    },
}

impl BranchDestination {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Existing(branch) => &branch.name,
            Self::New { name, .. } => name,
        }
    }
}

/// Modal dialog currently open.
pub(super) enum DialogState {
    ConfirmSwitch {
        destination: BranchDestination,
        repo: RepositoryId,
        generation: u64,
        review: gittsu_core::CommitReview,
    },
    /// Confirm discarding the working-tree changes of `changes`.
    ConfirmDiscard {
        changes: Arc<[FileChange]>,
        repo: RepositoryId,
        generation: u64,
        review: Option<[u8; 32]>,
    },
    /// Confirm appending a pattern to `.gitignore`.
    ConfirmIgnore {
        pattern: SharedString,
        description: SharedString,
    },
    /// Name a new branch created from `HEAD` or from `start_point`.
    NewBranch {
        start_point: Option<CommitTarget>,
        error: Option<SharedString>,
    },
    /// Amend the current `HEAD` commit message (and include any staged changes).
    AmendCommit {
        commit: CommitTarget,
        error: Option<SharedString>,
    },
    /// Name a new tag on `commit`.
    CreateTag {
        commit: CommitTarget,
        error: Option<SharedString>,
    },
    /// Confirm a commit action (undo, revert, cherry-pick, or detached checkout).
    ConfirmCommitAction {
        action: CommitContextAction,
        commit: CommitTarget,
    },
    /// Clone a remote repository.
    Clone {
        error: Option<SharedString>,
        /// `true` once the user typed a destination (stop deriving it from the URL).
        path_edited: bool,
    },
    /// GitHub device-flow sign-in. Its progress lives in the GitHub state.
    GitHubSignIn,
    /// Confirm signing out of GitHub and removing the saved token.
    ConfirmGitHubSignOut,
    /// Two-pane application settings modal.
    Settings {
        section: super::settings::SettingsSection,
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
    pub(super) amend_summary: Entity<TextInput>,
    pub(super) amend_description: Entity<TextInput>,
    pub(super) branch_name: Entity<TextInput>,
    pub(super) tag_name: Entity<TextInput>,
    pub(super) clone_url: Entity<TextInput>,
    pub(super) clone_path: Entity<TextInput>,
    pub(super) changes_filter: Entity<TextInput>,
    pub(super) history_filter: Entity<TextInput>,
    pub(super) find_query: Entity<TextInput>,
    pub(super) repository_filter: Entity<TextInput>,
    pub(super) github_filter: Entity<TextInput>,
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
            amend_summary: cx
                .new(|cx| TextInput::new(*theme, cx).placeholder("Summary (required)")),
            amend_description: cx.new(|cx| {
                TextInput::new(*theme, cx)
                    .multiline(3)
                    .placeholder("Description")
            }),
            branch_name: cx.new(|cx| TextInput::new(*theme, cx).placeholder("feature/my-change")),
            tag_name: cx.new(|cx| TextInput::new(*theme, cx).placeholder("v1.0.0")),
            clone_url: cx.new(|cx| {
                TextInput::new(*theme, cx).placeholder("https://github.com/owner/repository.git")
            }),
            clone_path: cx.new(|cx| TextInput::new(*theme, cx).placeholder("Local folder")),
            changes_filter: cx.new(|cx| TextInput::new(*theme, cx).placeholder("Filter files")),
            history_filter: cx
                .new(|cx| TextInput::new(*theme, cx).placeholder("Filter subject, author or SHA")),
            find_query: cx.new(|cx| TextInput::new(*theme, cx).placeholder("Find in diff")),
            repository_filter: cx
                .new(|cx| TextInput::new(*theme, cx).placeholder("Filter repositories")),
            github_filter: cx
                .new(|cx| TextInput::new(*theme, cx).placeholder("Filter by name or description")),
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
                        if let Some(DialogState::NewBranch { error, .. }) = this.dialog.as_mut() {
                            *error = None;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &self.amend_summary,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => {
                        this.confirm_amend_commit(cx);
                    }
                    TextInputEvent::Changed => {
                        if let Some(DialogState::AmendCommit { error, .. }) = this.dialog.as_mut() {
                            *error = None;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &self.tag_name,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => {
                        this.confirm_create_tag(cx);
                    }
                    TextInputEvent::Changed => {
                        if let Some(DialogState::CreateTag { error, .. }) = this.dialog.as_mut() {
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
            cx.subscribe(&self.changes_filter, |this, _, _: &TextInputEvent, cx| {
                this.on_filter_edited(SidebarTab::Changes, cx);
            }),
            cx.subscribe(&self.history_filter, |this, _, _: &TextInputEvent, cx| {
                this.on_filter_edited(SidebarTab::History, cx);
            }),
            cx.subscribe(
                &self.find_query,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => this.find_step(true, cx),
                    TextInputEvent::Changed => this.refresh_find(cx),
                },
            ),
            cx.subscribe(
                &self.repository_filter,
                |this, _, event: &TextInputEvent, cx| {
                    this.on_repository_filter(*event, cx);
                },
            ),
            cx.subscribe(&self.github_filter, |this, _, _: &TextInputEvent, cx| {
                this.refilter_github_repositories(cx);
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.system_appearance = super::mode_for_appearance(window.appearance());
                this.apply_theme(cx);
            }),
        ]
    }

    pub(super) fn all(&self) -> [&Entity<TextInput>; 13] {
        [
            &self.commit_summary,
            &self.commit_description,
            &self.amend_summary,
            &self.amend_description,
            &self.branch_name,
            &self.tag_name,
            &self.clone_url,
            &self.clone_path,
            &self.changes_filter,
            &self.history_filter,
            &self.find_query,
            &self.github_filter,
            &self.repository_filter,
        ]
    }
}

impl WorkspaceView {
    /// Returns `true` when a [`GitOperations`] implementation was injected.
    #[must_use]
    pub fn git_operations_available(&self) -> bool {
        self.services.git_operations.is_some()
    }

    /// Enable writes after the startup probe succeeds without reloading the checkout.
    pub fn enable_git_operations(
        &mut self,
        operations: Arc<dyn GitOperations>,
        version: String,
        cx: &mut Context<Self>,
    ) {
        self.services.git_operations = Some(operations);
        self.services.git_version = Some(version);
        cx.notify();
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
        } else if self.state.load_state().error().is_some() {
            Some("Refresh the repository before making changes")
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
                && (self.state.load_state().is_loading()
                    || self.state.load_state().error().is_some()
                    || self.dialog.is_some()))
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
