use super::{BranchListState, DialogState, NoticeState, OperationKind, WorkspaceView};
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
}
