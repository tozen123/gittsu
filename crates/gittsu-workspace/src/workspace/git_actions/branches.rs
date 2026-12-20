use super::{
    BranchDestination, BranchListState, CommitTarget, DialogState, NoticeState, OperationKind,
    WorkspaceView,
};
use crate::workspace::OpenMenu;
use gittsu_core::{BranchSummary, validate_branch_name};
use gpui::{Context, Focusable, Window};
use std::sync::Arc;

impl WorkspaceView {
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
        if branch.is_current || self.dialog.is_some() {
            return false;
        }
        self.open_menu = None;
        self.request_branch_change(BranchDestination::Existing(branch), cx)
    }

    fn request_branch_change(
        &mut self,
        destination: BranchDestination,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mutation_blocker().is_some() {
            return false;
        }
        let Some(snapshot) = self.state.snapshot() else {
            return false;
        };
        let Some(review) = snapshot.commit_review else {
            self.notice = Some(NoticeState::from_error(
                &gittsu_core::GitError::StaleContent {
                    reason: "Refresh before switching branches.".into(),
                },
            ));
            cx.notify();
            return false;
        };
        if self.staged_file_count() == 0 {
            self.dismiss_dialog(cx);
            return self.run_branch_change(destination, review, cx);
        }
        if self.dialog.is_none() {
            self.return_focus = Some(self.branch_selector_focus_handle.clone());
        }
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        let generation = self.dialog_generation;
        self.dialog = Some(DialogState::ConfirmSwitch {
            destination,
            repo: snapshot.summary.id.clone(),
            generation: self.request_generation,
            review,
        });
        let window = self.window;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |view, cx| {
                if view.dialog_generation == generation
                    && matches!(view.dialog, Some(DialogState::ConfirmSwitch { .. }))
                {
                    let _ = window.update(cx, |_, window, cx| window.focus(&view.cancel_focus, cx));
                }
            });
        });
        cx.notify();
        true
    }

    pub(in crate::workspace) fn confirm_branch_change(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::ConfirmSwitch {
            destination,
            repo,
            generation,
            review,
        }) = &self.dialog
        else {
            return false;
        };
        if self.active_repo_id.as_ref() != Some(repo)
            || self.request_generation != *generation
            || self.state.snapshot().and_then(|s| s.commit_review) != Some(*review)
            || self.mutation_blocker().is_some()
        {
            self.close_dialog(cx);
            return false;
        }
        let destination = destination.clone();
        let review = *review;
        self.dismiss_dialog(cx);
        self.run_branch_change(destination, review, cx)
    }

    fn run_branch_change(
        &mut self,
        destination: BranchDestination,
        review: gittsu_core::CommitReview,
        cx: &mut Context<Self>,
    ) -> bool {
        match destination {
            BranchDestination::Existing(branch) => self.start_repository_operation(
                OperationKind::SwitchBranch,
                format!("Switching to {}", branch.name),
                Some(NoticeState::success(format!("Switched to {}", branch.name))),
                move |ops, repo, ctx| ops.switch_branch(repo, &branch, review, ctx),
                cx,
            ),
            BranchDestination::New { name, start_point } => {
                let success = match &start_point {
                    Some(commit) => {
                        NoticeState::success(format!("Created {name} from {}", commit.short_id))
                    }
                    None => NoticeState::success(format!("Created and switched to {name}")),
                };
                self.start_repository_operation(
                    OperationKind::CreateBranch,
                    format!("Creating {name}"),
                    Some(success),
                    move |ops, repo, ctx| match &start_point {
                        Some(commit) => ops.create_branch_at(repo, &name, &commit.id, review, ctx),
                        None => ops.create_branch(repo, &name, review, ctx),
                    },
                    cx,
                )
            }
        }
    }

    /// Opens the new-branch dialog starting from `HEAD` and focuses its name field.
    pub fn open_new_branch_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_branch_dialog_with_base(None, window, cx);
    }

    /// Opens the new-branch dialog starting from a specific commit.
    pub(in crate::workspace) fn open_new_branch_at_dialog(
        &mut self,
        commit: CommitTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_new_branch_dialog_with_base(Some(commit), window, cx);
    }

    fn open_new_branch_dialog_with_base(
        &mut self,
        start_point: Option<CommitTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.close_menus(cx);
        self.inputs
            .branch_name
            .update(cx, |input, cx| input.set_text("", cx));
        self.return_focus = window.focused(cx);
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::NewBranch {
            start_point,
            error: None,
        });
        let focus = self.inputs.branch_name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Creates the branch named in the new-branch dialog and switches to it.
    pub fn create_branch_from_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::NewBranch { start_point, .. }) = self.dialog.as_ref() else {
            return false;
        };
        let start_point = start_point.clone();
        let name = self.inputs.branch_name.read(cx).text().trim().to_owned();
        if let Err(error) = validate_branch_name(&name) {
            self.dialog = Some(DialogState::NewBranch {
                start_point,
                error: Some(error.user_message().into()),
            });
            cx.notify();
            return false;
        }
        self.request_branch_change(BranchDestination::New { name, start_point }, cx)
    }
}
