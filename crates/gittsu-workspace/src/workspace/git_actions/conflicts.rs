//! Resolve one selected conflict without implicit staging or committing.
use crate::workspace::*;
use gittsu_core::CommitReview;

#[derive(Default)]
pub(in crate::workspace) struct EditorState {
    executable: Option<PathBuf>,
    pub(in crate::workspace) choosing: bool,
}

impl WorkspaceView {
    pub(in crate::workspace) fn render_conflict(
        &self,
        change: &FileChange,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let blocked = self
            .mutation_blocker()
            .or_else(|| {
                self.conflict_editor
                    .choosing
                    .then_some("Choose an editor or cancel")
            })
            .or_else(|| {
                self.state
                    .snapshot()?
                    .commit_review
                    .is_none()
                    .then_some("Refresh to review this conflict")
            });
        let picker_block = blocked.or_else(|| {
            self.services
                .pick_editor
                .is_none()
                .then_some("Editor picker unavailable")
        });
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(Spacing::SM))
            .child(
                Button::new("conflict-open", "Open in IDE", theme)
                    .blocked_by(picker_block)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_conflict_editor(false, cx))),
            )
            .when(self.conflict_editor.executable.is_some(), |row| {
                row.child(
                    Button::new("conflict-choose", "Change IDE", theme)
                        .blocked_by(picker_block)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.choose_conflict_editor(true, cx)),
                        ),
                )
            })
            .child(
                Button::new("conflict-resolve", "Mark resolved", theme)
                    .variant(ButtonVariant::Primary)
                    .blocked_by(blocked)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mark_resolved(cx);
                    })),
            );
        let paragraph = |text: &'static str| div().max_w(px(450.)).text_center().child(text);
        div().size_full().flex().flex_col().items_center().justify_center()
            .p(px(Spacing::MD)).gap(px(Spacing::MD))
            .text_size(px(theme.typography.secondary)).text_color(theme.colors.text_secondary)
            .child(div().text_color(theme.colors.danger).font_weight(gpui::FontWeight::SEMIBOLD).child("Merge conflict"))
            .child(div().max_w_full().truncate().text_color(theme.colors.text_primary).child(change.display_path()))
            .child(paragraph("Edit the working copy in your IDE. Keep the changes you want, remove conflict markers and save. Mark resolved stages this file only."))
            .child(actions)
            .child(paragraph("For deletions, binary files or other unsupported conflicts, resolve with Git and refresh with Ctrl+R."))
    }

    fn selected_conflict(&self) -> Option<(PathBuf, CommitReview)> {
        if self.mutation_blocker().is_some() || self.state.active_tab() != SidebarTab::Changes {
            return None;
        }
        let change = self.state.selected_file_change()?;
        if !change.is_conflicted() {
            return None;
        }
        Some((change.path.clone(), self.state.snapshot()?.commit_review?))
    }

    pub(in crate::workspace) fn choose_conflict_editor(
        &mut self,
        change_editor: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.selected_conflict() else {
            return;
        };
        if self.conflict_editor.choosing {
            return;
        }
        if !change_editor && let Some(editor) = self.conflict_editor.executable.clone() {
            self.launch_conflict_editor(target, editor, cx);
            return;
        }
        let Some(pick) = self.services.pick_editor.clone() else {
            return;
        };
        self.conflict_editor.choosing = true;
        let generation = self.navigation_generation;
        let id = self.active_repo_id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let editor = cx.background_executor().spawn(async move { pick() }).await;
            let _ = this.update(cx, |view, cx| {
                view.conflict_editor.choosing = false;
                cx.notify();
                if view.navigation_generation == generation
                    && view.active_repo_id == id
                    && view.selected_conflict().as_ref() == Some(&target)
                    && let Some(editor) = editor
                {
                    view.launch_conflict_editor(target, editor, cx);
                }
                view.drain_changes(cx);
            });
        })
        .detach();
    }

    fn launch_conflict_editor(
        &mut self,
        (path, review): (PathBuf, CommitReview),
        editor: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(summary) = self
            .state
            .snapshot()
            .map(|snapshot| snapshot.summary.clone())
        else {
            return;
        };
        let id = summary.id.clone();
        let selected = editor.clone();
        self.start_operation(
            OperationKind::OpenConflict,
            "Opening in IDE",
            move |ops, ctx| ops.open_conflict(&summary, &path, review, &editor, ctx),
            move |view, result, cx| {
                if result.is_ok() && view.active_repo_id.as_ref() == Some(&id) {
                    view.conflict_editor.executable = Some(selected);
                }
                view.finish_repository_operation(
                    &id,
                    OperationKind::OpenConflict,
                    result,
                    None,
                    cx,
                );
            },
            cx,
        );
    }

    /// Check and stage the selected working copy as a conflict resolution.
    pub fn mark_resolved(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((path, review)) = self.selected_conflict() else {
            return false;
        };
        self.start_repository_operation(
            OperationKind::ResolveConflict,
            "Checking resolution",
            Some(NoticeState::success(
                "Resolution staged. Review changes before continuing.",
            )),
            move |ops, repo, ctx| ops.resolve_conflict(repo, &path, review, ctx),
            cx,
        )
    }
}
