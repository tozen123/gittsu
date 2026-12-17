use super::{NoticeState, OperationKind, WorkspaceView};
use gittsu_core::SyncAction;
use gpui::Context;

impl WorkspaceView {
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
}
