//! Own repository-scoped drafts and feedback across repository switches.
use super::status_bar::StatusActivity;
use super::{BranchListState, DialogState, NoticeState, WorkspaceView};
use gittsu_core::{CommitMessage, RepositoryId};
use gpui::{App, Context, Focusable, Window};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Sessions {
    drafts: HashMap<RepositoryId, (CommitMessage, (u64, u64))>,
    // Restoring input widgets advances their counters without editing the saved draft.
    restored: Option<((u64, u64), (u64, u64))>,
    pub(super) notices: HashMap<RepositoryId, NoticeState>,
    pub(super) activities: HashMap<RepositoryId, StatusActivity>,
    // Changed-file and history filter text.
    filters: HashMap<RepositoryId, (String, String)>,
}

impl WorkspaceView {
    pub(super) fn draft_revision(&self, cx: &App) -> (u64, u64) {
        let current = self.input_revision(cx);
        match self.sessions.restored {
            Some((restored, saved)) if current == restored => saved,
            _ => current,
        }
    }

    fn input_revision(&self, cx: &App) -> (u64, u64) {
        (
            self.inputs.commit_summary.read(cx).revision(),
            self.inputs.commit_description.read(cx).revision(),
        )
    }

    fn set_draft(&self, message: CommitMessage, cx: &mut Context<Self>) {
        self.inputs
            .commit_summary
            .update(cx, |input, cx| input.set_text(message.summary, cx));
        self.inputs
            .commit_description
            .update(cx, |input, cx| input.set_text(message.description, cx));
    }

    pub(super) fn clear_submitted_draft(
        &mut self,
        id: &RepositoryId,
        revision: (u64, u64),
        cx: &mut Context<Self>,
    ) {
        if self.active_repo_id.as_ref() == Some(id) {
            if self.draft_revision(cx) == revision {
                self.set_draft(CommitMessage::default(), cx);
            }
        } else if self
            .sessions
            .drafts
            .get(id)
            .is_some_and(|(_, v)| *v == revision)
        {
            self.sessions.drafts.remove(id);
        }
    }

    pub(super) fn activate_repository(&mut self, id: RepositoryId, cx: &mut Context<Self>) {
        self.dismiss_dialog(cx);
        self.open_menu = None;
        self.branch_task = None;
        self.branch_generation = self.branch_generation.wrapping_add(1);
        self.branches = BranchListState::Idle;
        if self.active_repo_id.as_ref() == Some(&id) {
            return;
        }
        if let Some(old) = self.active_repo_id.take() {
            let message = CommitMessage::new(
                self.inputs.commit_summary.read(cx).text(),
                self.inputs.commit_description.read(cx).text(),
            );
            self.sessions
                .drafts
                .insert(old.clone(), (message, self.draft_revision(cx)));
            let filters = self.filter_texts(cx);
            if filters != (String::new(), String::new()) {
                self.sessions.filters.insert(old.clone(), filters);
            }
            if let Some(notice) = self.notice.take() {
                self.sessions.notices.insert(old.clone(), notice);
            }
            if let Some(activity) = self.last_activity.take() {
                self.sessions.activities.insert(old, activity);
            }
        }
        let (draft, revision) = self.sessions.drafts.remove(&id).unwrap_or_default();
        self.set_draft(draft, cx);
        self.sessions.restored = Some((self.input_revision(cx), revision));
        let filters = self.sessions.filters.remove(&id).unwrap_or_default();
        self.restore_filters(filters, cx);
        self.notice = self.sessions.notices.remove(&id);
        self.last_activity = self.sessions.activities.remove(&id);
        if self.last_activity.is_some() {
            self.ensure_status_tick(cx);
        }
        self.active_repo_id = Some(id);
    }

    pub(super) fn dismiss_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.review_task = None;
        if self.dialog.take().is_some() {
            let handle = self.window;
            let focus = self
                .return_focus
                .take()
                .unwrap_or_else(|| self.focus_handle.clone());
            let generation = self.dialog_generation;
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.dialog_generation == generation && this.dialog.is_none() {
                        let _ = handle.update(cx, |_, window, cx| window.focus(&focus, cx));
                    }
                });
            });
        }
    }

    pub(super) fn modal_tab(&self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.dialog else {
            if back {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            return;
        };
        let mut stops = Vec::new();
        match dialog {
            DialogState::NewBranch { .. } => stops.push(self.inputs.branch_name.focus_handle(cx)),
            DialogState::AmendCommit { .. } => {
                stops.push(self.inputs.amend_summary.focus_handle(cx));
                stops.push(self.inputs.amend_description.focus_handle(cx));
            }
            DialogState::CreateTag { .. } => stops.push(self.inputs.tag_name.focus_handle(cx)),
            DialogState::Clone { .. } if !self.is_operation_running() => {
                stops.extend(self.github_filter_focus(cx));
                stops.push(self.inputs.clone_url.focus_handle(cx));
                stops.push(self.inputs.clone_path.focus_handle(cx));
                if self.services.pick_folder.is_some() {
                    stops.push(self.choose_focus.clone());
                }
            }
            DialogState::GitHubSignIn => stops.push(self.choose_focus.clone()),
            _ => {}
        }
        stops.push(self.cancel_focus.clone());
        if !self.is_operation_running() {
            stops.push(self.confirm_focus.clone());
        }
        let index = stops
            .iter()
            .position(|f| f.is_focused(window))
            .map_or(0, |i| {
                if back {
                    (i + stops.len() - 1) % stops.len()
                } else {
                    (i + 1) % stops.len()
                }
            });
        window.focus(&stops[index], cx);
    }
}
