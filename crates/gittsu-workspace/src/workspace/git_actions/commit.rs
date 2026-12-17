use super::{NoticeState, OperationKind, WorkspaceView};
use gittsu_core::CommitMessage;
use gpui::Context;

impl WorkspaceView {
    /// Number of files with staged changes.
    #[must_use]
    pub fn staged_file_count(&self) -> usize {
        self.state.counts().staged
    }

    /// Why the commit button is disabled, if it is.
    pub(in crate::workspace) fn commit_blocker(&self, cx: &gpui::App) -> Option<&'static str> {
        if let Some(blocker) = self.mutation_blocker() {
            return Some(blocker);
        }
        if self.state.snapshot().is_none() {
            return Some("Open a repository first");
        }
        if self.dialog.is_some() {
            return Some("Close the dialog first");
        }
        if self
            .state
            .snapshot()
            .is_some_and(|s| s.commit_review.is_none())
        {
            return Some("Refresh to review the staged changes");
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
        let Some(review) = snapshot.commit_review else {
            return false;
        };
        let repo_id = summary.id.clone();
        let revision = self.draft_revision(cx);
        self.start_operation(
            OperationKind::Commit,
            "Committing",
            move |ops, ctx| ops.commit(&summary, review, &message, ctx),
            move |view, result, cx| {
                if result.is_ok() {
                    view.clear_submitted_draft(&repo_id, revision, cx);
                }
                let success = result.as_ref().ok().map(|outcome| {
                    if outcome.short_id.is_empty() {
                        NoticeState::success("Commit created. Refresh History to verify its ID.")
                    } else {
                        NoticeState::success(format!(
                            "Commit created. HEAD at {}",
                            outcome.short_id
                        ))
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
}
