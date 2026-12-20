use super::{DialogState, NoticeState, OperationKind, WorkspaceView};
use gittsu_core::FileChange;
use gpui::Context;
use std::path::PathBuf;
use std::sync::Arc;

impl WorkspaceView {
    /// Opens the discard confirmation for `paths` (all files with unstaged changes when
    /// `None`). Nothing is discarded until [`Self::confirm_discard`].
    pub fn request_discard(&mut self, paths: Option<&[PathBuf]>, cx: &mut Context<Self>) {
        let Some(snapshot) = self.state.snapshot() else {
            return;
        };
        if self.state.counts().conflicts > 0
            && snapshot.changes.iter().any(|change| {
                change.is_conflicted() && paths.is_none_or(|paths| paths.contains(&change.path))
            })
        {
            return;
        }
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

    /// Discard button in the Changes header: every file with unstaged changes, or only the
    /// shown files while a filter is active.
    pub fn discard_visible(&mut self, cx: &mut Context<Self>) {
        if self.state.file_filter().is_none() {
            self.request_discard(None, cx);
            return;
        }
        let paths: Vec<PathBuf> = self
            .state
            .visible_files()
            .map(|change| change.path.clone())
            .collect();
        if !paths.is_empty() {
            self.request_discard(Some(&paths), cx);
        }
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
}
