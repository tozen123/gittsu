use super::{DialogState, NoticeState, OperationKind, WorkspaceView};
use gittsu_core::clone_directory_name;
use gpui::{Context, Focusable, Window};
use std::path::PathBuf;

impl WorkspaceView {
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
        self.reset_github_picker(cx);
        let focus = self.inputs.clone_url.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Derives the destination from the URL until the user edits the destination.
    pub(in crate::workspace) fn on_clone_url_changed(&mut self, cx: &mut Context<Self>) {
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

    pub(in crate::workspace) fn on_clone_path_changed(&mut self, cx: &mut Context<Self>) {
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
}
