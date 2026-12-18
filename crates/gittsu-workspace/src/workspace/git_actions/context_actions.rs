//! Dialogs and repository mutations initiated from Changes and History context menus.

use gittsu_core::{CommitMessage, validate_branch_name, validate_gitignore_pattern};
use gpui::{Context, Focusable, SharedString, Window};
use std::path::PathBuf;

use super::{CommitContextAction, CommitTarget, DialogState, NoticeState, OperationKind};
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(in crate::workspace) fn show_checkout_path(
        &mut self,
        relative: PathBuf,
        open_file: bool,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        cx.notify();
        let Some(root) = self.active_repository().cloned() else {
            return;
        };
        let resolve = self.services.shell_target.clone();
        let generation = self.navigation_generation;
        cx.spawn(async move |this, cx| {
            let target = cx
                .background_executor()
                .spawn(async move { resolve.and_then(|resolve| resolve(&root.path, &relative)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.navigation_generation != generation
                    || view.active_repo_id.as_ref() != Some(&root.id)
                {
                    return;
                }
                match target {
                    Some((path, true)) if !open_file => cx.reveal_path(&path),
                    Some((path, is_file)) if !open_file || is_file => cx.open_with_system(&path),
                    _ => {
                        view.notice = Some(NoticeState::from_error(
                            &gittsu_core::GitError::InvalidInput {
                                reason: "The file or folder is unavailable in this checkout."
                                    .into(),
                            },
                        ));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Opens a confirmation prompt before appending `pattern` to `.gitignore`.
    pub(in crate::workspace) fn open_ignore_dialog(
        &mut self,
        pattern: String,
        description: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.close_menus(cx);
        self.return_focus = window.focused(cx);
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::ConfirmIgnore {
            pattern: pattern.into(),
            description: description.into(),
        });
        window.focus(&self.cancel_focus, cx);
        cx.notify();
    }

    /// Appends the confirmed pattern to `.gitignore`.
    pub fn confirm_ignore(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::ConfirmIgnore { pattern, .. }) = self.dialog.as_ref() else {
            return false;
        };
        let pattern = pattern.to_string();
        if let Err(error) = validate_gitignore_pattern(&pattern) {
            self.notice = Some(NoticeState::from_error(&error));
            self.dismiss_dialog(cx);
            cx.notify();
            return false;
        }
        self.dismiss_dialog(cx);
        let success = NoticeState::success(format!("Added `{pattern}` to .gitignore"));
        self.start_repository_operation(
            OperationKind::Ignore,
            "Updating .gitignore",
            Some(success),
            move |ops, repo, ctx| ops.add_to_gitignore(repo, &pattern, ctx),
            cx,
        )
    }

    /// Opens the Amend Commit dialog pre-filled with the commit's current message.
    pub(in crate::workspace) fn open_amend_dialog(
        &mut self,
        commit: CommitTarget,
        body: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.close_menus(cx);
        let summary = commit.summary.clone();
        let description = body.unwrap_or_default();
        self.inputs
            .amend_summary
            .update(cx, |input, cx| input.set_text(summary, cx));
        self.inputs
            .amend_description
            .update(cx, |input, cx| input.set_text(description, cx));
        self.return_focus = window.focused(cx);
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::AmendCommit {
            commit,
            error: None,
        });
        let focus = self.inputs.amend_summary.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Executes `git commit --amend` with the edited summary and description.
    pub fn confirm_amend_commit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::AmendCommit { commit, .. }) = self.dialog.as_ref() else {
            return false;
        };
        let commit = commit.clone();
        let message = CommitMessage::new(
            self.inputs.amend_summary.read(cx).text(),
            self.inputs.amend_description.read(cx).text(),
        );
        if let Err(error) = message.to_message_text() {
            self.dialog = Some(DialogState::AmendCommit {
                commit,
                error: Some(error.user_message().into()),
            });
            cx.notify();
            return false;
        }
        let Some(summary) = self.state.snapshot().map(|snap| snap.summary.clone()) else {
            return false;
        };
        let repo_id = summary.id.clone();
        self.dismiss_dialog(cx);
        self.start_operation(
            OperationKind::AmendCommit,
            "Amending commit",
            move |ops, ctx| ops.amend_commit(&summary, &message, ctx),
            move |view, result, cx| {
                let success = result.as_ref().ok().map(|outcome| {
                    if outcome.short_id.is_empty() {
                        NoticeState::success("Amended HEAD commit")
                    } else {
                        NoticeState::success(format!(
                            "Amended commit. HEAD at {}",
                            outcome.short_id
                        ))
                    }
                });
                view.finish_repository_operation(
                    &repo_id,
                    OperationKind::AmendCommit,
                    result.map(drop),
                    success,
                    cx,
                );
            },
            cx,
        )
    }

    /// Opens the Create Tag dialog targeting `commit`.
    pub(in crate::workspace) fn open_create_tag_dialog(
        &mut self,
        commit: CommitTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.close_menus(cx);
        self.inputs
            .tag_name
            .update(cx, |input, cx| input.set_text("", cx));
        self.return_focus = window.focused(cx);
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::CreateTag {
            commit,
            error: None,
        });
        let focus = self.inputs.tag_name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Creates the tag named in the Create Tag dialog.
    pub fn confirm_create_tag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::CreateTag { commit, .. }) = self.dialog.as_ref() else {
            return false;
        };
        let commit = commit.clone();
        let name = self.inputs.tag_name.read(cx).text().trim().to_owned();
        if let Err(error) = validate_branch_name(&name) {
            self.dialog = Some(DialogState::CreateTag {
                commit,
                error: Some(
                    error
                        .user_message()
                        .replace("Branch", "Tag")
                        .replace("branch", "tag")
                        .into(),
                ),
            });
            cx.notify();
            return false;
        }
        self.dismiss_dialog(cx);
        let commit_id = commit.id;
        let success = NoticeState::success(format!("Created tag {name} at {}", commit.short_id));
        self.start_repository_operation(
            OperationKind::CreateTag,
            format!("Creating tag {name}"),
            Some(success),
            move |ops, repo, ctx| ops.create_tag(repo, &name, &commit_id, ctx),
            cx,
        )
    }

    /// Opens a confirmation dialog for Undo, Revert, Cherry-pick, or Checkout Commit.
    pub(in crate::workspace) fn open_commit_action_dialog(
        &mut self,
        action: CommitContextAction,
        commit: CommitTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_none() || self.mutation_blocker().is_some() {
            return;
        }
        self.close_menus(cx);
        self.return_focus = window.focused(cx);
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::ConfirmCommitAction { action, commit });
        window.focus(&self.cancel_focus, cx);
        cx.notify();
    }

    /// Executes the confirmed commit action.
    pub fn confirm_commit_action(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(DialogState::ConfirmCommitAction { action, commit }) = self.dialog.as_ref() else {
            return false;
        };
        let action = *action;
        let commit = commit.clone();
        self.dismiss_dialog(cx);
        let commit_id = commit.id;
        let short_id = commit.short_id;
        match action {
            CommitContextAction::UndoLastCommit => self.start_repository_operation(
                OperationKind::UndoCommit,
                "Undoing commit",
                Some(NoticeState::success(format!(
                    "Undid commit {short_id}. Its changes are staged."
                ))),
                move |ops, repo, ctx| ops.undo_last_commit(repo, ctx),
                cx,
            ),
            CommitContextAction::RevertCommit => self.start_repository_operation(
                OperationKind::RevertCommit,
                format!("Reverting {short_id}"),
                Some(NoticeState::success(format!("Reverted commit {short_id}"))),
                move |ops, repo, ctx| ops.revert_commit(repo, &commit_id, ctx),
                cx,
            ),
            CommitContextAction::CherryPick => self.start_repository_operation(
                OperationKind::CherryPick,
                format!("Cherry-picking {short_id}"),
                Some(NoticeState::success(format!(
                    "Cherry-picked commit {short_id}"
                ))),
                move |ops, repo, ctx| ops.cherry_pick(repo, &commit_id, ctx),
                cx,
            ),
            CommitContextAction::CheckoutCommit => self.start_repository_operation(
                OperationKind::CheckoutCommit,
                format!("Checking out {short_id}"),
                Some(NoticeState::success(format!(
                    "Checked out {short_id} (detached HEAD)"
                ))),
                move |ops, repo, ctx| ops.checkout_commit(repo, &commit_id, ctx),
                cx,
            ),
        }
    }
}

/// Computes the `.gitignore` pattern for ignoring all files with the same extension as `path`.
pub(in crate::workspace) fn extension_ignore_pattern(
    path: &std::path::Path,
) -> Option<SharedString> {
    let ext = path.extension()?.to_str()?;
    (!ext.is_empty() && !ext.contains(['/', '\\', '*', '?', '[', ']']))
        .then(|| SharedString::from(format!("*.{ext}")))
}
