//! Rendering of the branch dropdown, modal dialogs, and the operation notice banner.

use gittsu_core::{BranchSummary, OperationProgress};
use gittsu_ui::{
    Button, ButtonVariant, ControlMetrics, Dialog, Icon, Notice, ProgressBar, Spacing,
};
use gpui::{AnyElement, Context, IntoElement, Role, SharedString, div, prelude::*, px};

use super::WorkspaceView;
use super::git_actions::{BranchListState, DialogState, OperationKind};

/// Width of the branch dropdown.
const BRANCH_MENU_WIDTH: f32 = 320.0;
/// Tallest the branch dropdown grows before scrolling.
const BRANCH_MENU_MAX_HEIGHT: f32 = 420.0;
/// Progress caption such as `Receiving objects 45%`.
pub(super) fn progress_caption(progress: Option<&OperationProgress>) -> SharedString {
    progress.map_or_else(|| "Starting…".into(), |p| p.to_string().into())
}

/// Fraction for a [`ProgressBar`] from Git's progress percentage.
pub(super) fn progress_fraction(progress: Option<&OperationProgress>) -> Option<f32> {
    progress
        .and_then(|p| p.percent)
        .map(|percent| f32::from(percent) / 100.0)
}

impl WorkspaceView {
    pub(super) fn render_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let notice = self.notice.as_ref()?;
        let mut element = Notice::new(
            "operation-notice",
            notice.tone,
            notice.title.clone(),
            self.theme,
        )
        .on_dismiss(cx.listener(|this, _, _, cx| this.dismiss_notice(cx)));
        if let Some(message) = notice.message.clone() {
            element = element.message(message);
        }
        if notice.detail.is_some() {
            element = element.detail(
                notice.detail.clone(),
                notice.show_detail,
                cx.listener(|this, _, _, cx| this.toggle_notice_detail(cx)),
            );
        }
        Some(element)
    }

    pub(super) fn render_branch_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        let body: AnyElement = match &self.branches {
            BranchListState::Idle | BranchListState::Loading => div()
                .p(px(Spacing::SM))
                .text_size(px(typography.secondary))
                .text_color(colors.text_secondary)
                .child("Loading branches…")
                .into_any_element(),
            BranchListState::Failed(error) => div()
                .p(px(Spacing::SM))
                .text_size(px(typography.secondary))
                .text_color(colors.danger)
                .child(error.user_message())
                .into_any_element(),
            BranchListState::Loaded(branches) => {
                let count = branches.len();
                let rows = u16::try_from(count.clamp(1, 10)).unwrap_or(10);
                gpui::uniform_list(
                    "branches",
                    count,
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        let BranchListState::Loaded(branches) = &view.branches else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|ix| {
                                branches
                                    .get(ix)
                                    .map(|branch| view.render_branch_item(ix, branch, cx))
                            })
                            .collect()
                    }),
                )
                .h(px(f32::from(rows) * ControlMetrics::CONTROL_HEIGHT))
                .w_full()
                .into_any_element()
            }
        };

        let blocker = self.mutation_blocker();
        div()
            .id("branch-menu-popover")
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .left(px(self.sidebar_width))
            .w(px(BRANCH_MENU_WIDTH))
            .max_h(px(BRANCH_MENU_MAX_HEIGHT))
            .overflow_y_scroll()
            .p(px(Spacing::XS))
            .rounded(px(ControlMetrics::RADIUS_MD))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .occlude()
            .child(
                Button::new("branch-menu-new", "New Branch…", theme)
                    .leading_icon(Icon::Plus)
                    .variant(ButtonVariant::Primary)
                    .full_width()
                    .disabled(blocker.is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_new_branch_dialog(window, cx);
                    })),
            )
            .child(body)
    }

    fn render_branch_item(
        &self,
        index: usize,
        branch: &BranchSummary,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let selected = branch.clone();
        let is_current = branch.is_current;
        let enabled = !is_current && self.mutation_blocker().is_none();
        let id = format!("branch-item-{index}");
        let debug_id = id.clone();

        div()
            .id(SharedString::from(id))
            .debug_selector(move || debug_id.clone())
            .role(Role::MenuItem)
            .aria_label(branch.name.clone())
            .flex()
            .items_center()
            .gap(px(Spacing::SM))
            .h(px(ControlMetrics::CONTROL_HEIGHT))
            .px(px(Spacing::SM))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .when(is_current, |this| this.bg(colors.surface_selected))
            .when(enabled, |this| {
                this.cursor_pointer()
                    .hover(move |style| style.bg(colors.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switch_branch(selected.clone(), cx);
                    }))
            })
            .child(
                match branch.kind {
                    gittsu_core::BranchKind::Remote => Icon::Download,
                    gittsu_core::BranchKind::Local => Icon::GitBranch,
                }
                .element(14.0, colors.text_secondary),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(typography.body))
                    .text_color(colors.text_primary)
                    .child(branch.name.clone()),
            )
            .when(is_current, |this| {
                this.child(Icon::Check.element(14.0, colors.accent_text))
            })
    }

    pub(super) fn render_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.dialog.as_ref()?;
        Some(match dialog {
            DialogState::ConfirmDiscard {
                changes, review, ..
            } => self
                .render_discard_dialog(changes, review.is_some(), cx)
                .into_any_element(),
            DialogState::NewBranch { error } => self
                .render_new_branch_dialog(error.clone(), cx)
                .into_any_element(),
            DialogState::Clone { error, .. } => self
                .render_clone_dialog(error.clone(), cx)
                .into_any_element(),
        })
    }

    fn render_discard_dialog(
        &self,
        changes: &std::sync::Arc<[gittsu_core::FileChange]>,
        ready: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let count = changes.len();
        let title = if count == 1 {
            "Discard changes?".to_owned()
        } else {
            format!("Discard changes in {count} files?")
        };
        let changes = std::sync::Arc::clone(changes);

        Dialog::new("discard-dialog", title, theme)
            .description(
                "Working-tree changes in these files will be permanently lost, and new \
                 untracked files will be deleted. Staged changes are kept. This cannot be undone.",
            )
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }))
            .body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(Spacing::SM))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border_subtle)
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_primary)
                    .child(
                        gpui::uniform_list("discard-files", count, move |range, _, _| {
                            range
                                .map(|i| div().h(px(22.)).child(changes[i].display_path()))
                                .collect()
                        })
                        .h(px(f32::from(u16::try_from(count.min(8)).unwrap_or(8)) * 22.)),
                    ),
            )
            .action(
                Button::new("discard-cancel", "Cancel", theme)
                    .focus_handle(self.cancel_focus.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_dialog(cx);
                    })),
            )
            .action(
                Button::new(
                    "discard-confirm",
                    if ready {
                        "Discard Changes"
                    } else {
                        "Reviewing…"
                    },
                    theme,
                )
                .disabled(!ready)
                .focus_handle(self.confirm_focus.clone())
                .variant(ButtonVariant::Danger)
                .leading_icon(Icon::Trash2)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_discard(cx);
                })),
            )
    }

    fn render_field_label(&self, label: &'static str) -> impl IntoElement {
        div()
            .text_size(px(self.theme.typography.caption))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(self.theme.colors.text_secondary)
            .child(label)
    }

    fn render_dialog_error(&self, error: Option<SharedString>) -> Option<impl IntoElement> {
        error.map(|error| {
            div()
                .id("dialog-error")
                .debug_selector(|| "dialog-error".to_owned())
                .text_size(px(self.theme.typography.secondary))
                .text_color(self.theme.colors.danger)
                .child(error)
        })
    }

    fn render_new_branch_dialog(
        &self,
        error: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let base = self
            .state
            .snapshot()
            .map_or_else(String::new, |snap| snap.branch.display_name());

        Dialog::new("new-branch-dialog", "Create a branch", theme)
            .description(format!(
                "The new branch starts at the current commit of {base} and is checked out. \
                 Uncommitted changes come along."
            ))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }))
            .body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Spacing::XS))
                    .child(self.render_field_label("Name"))
                    .child(self.inputs.branch_name.clone()),
            )
            .body(div().children(self.render_dialog_error(error)))
            .action(
                Button::new("new-branch-cancel", "Cancel", theme)
                    .focus_handle(self.cancel_focus.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_dialog(cx);
                    })),
            )
            .action(
                Button::new("new-branch-create", "Create Branch", theme)
                    .focus_handle(self.confirm_focus.clone())
                    .variant(ButtonVariant::Primary)
                    .leading_icon(Icon::GitBranch)
                    .disabled(self.inputs.branch_name.read(cx).text().trim().is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.create_branch_from_dialog(cx);
                    })),
            )
    }

    fn render_clone_dialog(
        &self,
        error: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let cloning = self.running_operation_kind() == Some(OperationKind::Clone);
        let progress = self.operation.as_ref().and_then(|op| op.progress.as_ref());

        let mut dialog = Dialog::new("clone-dialog", "Clone a repository", theme)
            .width(520.0)
            .description(
                "Enter an HTTPS or SSH URL. Git's credential manager or your SSH agent \
                 handles sign-in.",
            )
            .body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Spacing::XS))
                    .child(self.render_field_label("Repository URL"))
                    .child(self.inputs.clone_url.clone()),
            )
            .body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Spacing::XS))
                    .child(self.render_field_label("Local path"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(Spacing::SM))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.inputs.clone_path.clone()),
                            )
                            .child(
                                Button::new("clone-choose-folder", "Choose…", theme)
                                    .focus_handle(self.choose_focus.clone())
                                    .disabled(cloning || self.services.pick_folder.is_none())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.choose_clone_parent(cx);
                                    })),
                            ),
                    ),
            );
        if cloning {
            dialog = dialog.body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Spacing::XS))
                    .child(ProgressBar::new(progress_fraction(progress), theme))
                    .child(
                        div()
                            .text_size(px(theme.typography.caption))
                            .text_color(theme.colors.text_secondary)
                            .child(progress_caption(progress)),
                    ),
            );
        } else {
            dialog = dialog.on_dismiss(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }));
        }
        dialog = dialog.body(div().children(self.render_dialog_error(error)));

        if cloning {
            dialog.action(
                Button::new("clone-cancel-operation", "Cancel Clone", theme)
                    .focus_handle(self.cancel_focus.clone())
                    .leading_icon(Icon::X)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_operation(cx))),
            )
        } else {
            dialog
                .action(
                    Button::new("clone-cancel", "Cancel", theme)
                        .focus_handle(self.cancel_focus.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_dialog(cx);
                        })),
                )
                .action(
                    Button::new("clone-start", "Clone", theme)
                        .focus_handle(self.confirm_focus.clone())
                        .variant(ButtonVariant::Primary)
                        .leading_icon(Icon::Download)
                        .disabled(
                            self.mutation_blocker().is_some()
                                || self.inputs.clone_url.read(cx).text().trim().is_empty(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_clone(cx);
                        })),
                )
        }
    }
}
