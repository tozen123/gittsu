//! Right-click context menus for the Changes file list and Commit History list.

use std::path::PathBuf;

use gittsu_core::{CommitSummary, FileChange, FileStatus};
use gittsu_ui::{Button, ButtonVariant, ControlMetrics, Icon, Spacing, motion};
use gpui::{
    AnimationExt, AnyElement, ClipboardItem, Context, IntoElement, Pixels, Point, Role,
    SharedString, Window, div, prelude::*, px,
};

use super::WorkspaceView;
use super::git_actions::context_actions::extension_ignore_pattern;
use super::git_actions::{CommitContextAction, CommitTarget, NoticeState};

/// Fixed width of the floating context menu popover.
const CONTEXT_MENU_WIDTH: f32 = 256.0;
/// Estimated max height used for viewport clamping so menus stay visible near the bottom edge.
const CONTEXT_MENU_ESTIMATED_HEIGHT: f32 = 380.0;

/// Active right-click context menu state.
pub(super) struct ContextMenuState {
    pub(super) position: Point<Pixels>,
    pub(super) target: ContextMenuTarget,
}

/// Item targeted by the active context menu.
pub(super) enum ContextMenuTarget {
    CommitFile {
        path: PathBuf,
    },
    Change {
        change: FileChange,
    },
    Commit {
        commit: CommitSummary,
        is_head: bool,
    },
}

impl WorkspaceView {
    /// Opens the right-click context menu for a file in Changes and selects that file.
    pub(super) fn open_change_context_menu(
        &mut self,
        change: FileChange,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.select_file(&change.path, cx);
        self.context_menu = Some(ContextMenuState {
            position,
            target: ContextMenuTarget::Change { change },
        });
        cx.notify();
    }

    /// Opens the right-click context menu for a commit in History and selects that commit.
    pub(super) fn open_commit_context_menu(
        &mut self,
        commit: CommitSummary,
        is_head: bool,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.select_commit(&commit.id, cx);
        self.context_menu = Some(ContextMenuState {
            position,
            target: ContextMenuTarget::Commit { commit, is_head },
        });
        cx.notify();
    }

    /// Copies text to the clipboard, closes the context menu, and shows a brief confirmation notice.
    fn copy_text_with_notice(
        &mut self,
        text: String,
        notice: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notice = Some(NoticeState::success(notice));
        cx.notify();
    }

    pub(super) fn open_commit_file_menu(
        &mut self,
        path: PathBuf,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.context_menu = Some(ContextMenuState {
            position,
            target: ContextMenuTarget::CommitFile { path },
        });
        cx.notify();
    }

    /// Renders the active right-click context menu, clamped inside the window viewport.
    pub(super) fn render_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.context_menu.as_ref()?;
        let colors = self.theme.colors;
        let viewport = window.viewport_size();
        let max_x = (f32::from(viewport.width) - CONTEXT_MENU_WIDTH - Spacing::SM).max(Spacing::XS);
        let height = match menu.target {
            ContextMenuTarget::CommitFile { .. } => {
                4.0 * ControlMetrics::CONTROL_HEIGHT + Spacing::XXL
            }
            _ => CONTEXT_MENU_ESTIMATED_HEIGHT,
        };
        let max_y =
            (f32::from(viewport.height) - height - Spacing::SM).max(ControlMetrics::TOOLBAR_HEIGHT);
        let left = f32::from(menu.position.x).clamp(Spacing::XS, max_x);
        let top = f32::from(menu.position.y).clamp(ControlMetrics::TOOLBAR_HEIGHT, max_y);

        let items: AnyElement = match &menu.target {
            ContextMenuTarget::CommitFile { path } => {
                let full = self.active_repository()?.path.join(path);
                div()
                    .flex()
                    .flex_col()
                    .child(self.render_change_copy_section(
                        gittsu_core::model::format_display_path(&full),
                        gittsu_core::model::format_display_path(path),
                        cx,
                    ))
                    .child(self.context_menu_divider())
                    .child(self.render_change_system_section(path.clone(), false, cx))
                    .into_any_element()
            }
            ContextMenuTarget::Change { change } => self
                .render_change_context_items(change, cx)
                .into_any_element(),
            ContextMenuTarget::Commit { commit, is_head } => self
                .render_commit_context_items(commit, *is_head, cx)
                .into_any_element(),
        };

        Some(
            div()
                .id("context-menu-popover")
                .debug_selector(|| "context-menu-popover".to_owned())
                .role(Role::Menu)
                .max_h(px((f32::from(viewport.height) - top - Spacing::XS).max(0.)))
                .overflow_y_scroll()
                .occlude()
                .absolute()
                .top(px(top))
                .left(px(left))
                .w(px(CONTEXT_MENU_WIDTH))
                .p(px(Spacing::XS))
                .rounded(px(ControlMetrics::RADIUS_MD))
                .bg(colors.surface_elevated)
                .border_1()
                .border_color(colors.border)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(items)
                .with_animation(
                    "context-menu-entry",
                    motion::reveal(motion::SNAPPY),
                    |el, t| el.opacity(0.94 + 0.06 * t),
                )
                .into_any_element(),
        )
    }

    fn context_menu_divider(&self) -> impl IntoElement {
        div()
            .my(px(Spacing::XS))
            .h(px(1.0))
            .bg(self.theme.colors.border_subtle)
    }

    fn render_change_context_items(
        &self,
        change: &FileChange,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let blocker = self.mutation_blocker();
        let relative_display = change.display_path();
        let full_path = self
            .state
            .snapshot()
            .map(|snap| snap.summary.path.join(&change.path));
        let full_path_display = full_path.as_deref().map_or_else(
            || relative_display.clone(),
            gittsu_core::model::format_display_path,
        );
        let is_deleted = change.unstaged == Some(FileStatus::Deleted)
            || (change.unstaged.is_none() && change.staged == Some(FileStatus::Deleted));

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .when(!change.is_conflicted(), |menu| {
                menu.child(self.render_change_stage_section(change, blocker, cx))
                    .child(self.context_menu_divider())
                    .child(self.render_change_ignore_section(
                        change,
                        &relative_display,
                        blocker,
                        cx,
                    ))
                    .child(self.context_menu_divider())
            })
            .child(self.render_change_copy_section(full_path_display, relative_display, cx))
            .when(full_path.is_some() && !change.is_conflicted(), |el| {
                el.child(self.context_menu_divider())
                    .child(self.render_change_system_section(change.path.clone(), is_deleted, cx))
            })
    }

    fn render_change_stage_section(
        &self,
        change: &FileChange,
        blocker: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let mut section = div().flex().flex_col().gap(px(2.0));
        if change.has_unstaged() {
            let path = change.path.clone();
            section = section.child(
                Button::new("ctx-change-stage", "Stage File", theme)
                    .leading_icon(Icon::Plus)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(blocker)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.stage_paths(vec![path.clone()], cx);
                    })),
            );
        }
        if change.has_staged() {
            let path = change.path.clone();
            section = section.child(
                Button::new("ctx-change-unstage", "Unstage File", theme)
                    .leading_icon(Icon::Minus)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(blocker)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.unstage_paths(vec![path.clone()], cx);
                    })),
            );
        }
        let discard_path = change.path.clone();
        let discard_blocker = blocker.or_else(|| {
            (!change.has_unstaged()).then_some("No unstaged working-tree changes to discard")
        });
        section.child(
            Button::new("ctx-change-discard", "Discard Changes…", theme)
                .leading_icon(Icon::Trash2)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .blocked_by(discard_blocker)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.request_discard(Some(std::slice::from_ref(&discard_path)), cx);
                })),
        )
    }

    fn render_change_ignore_section(
        &self,
        change: &FileChange,
        relative_display: &str,
        blocker: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let file_pattern = relative_display.to_owned();
        let file_ignore_desc = format!(
            "Append `{file_pattern}` to .gitignore so Git stops tracking untracked changes for this path."
        );
        let mut section = div().flex().flex_col().gap(px(2.0)).child(
            Button::new(
                "ctx-change-ignore-file",
                "Ignore File (Add to .gitignore)…",
                theme,
            )
            .leading_icon(Icon::Minus)
            .variant(ButtonVariant::Subtle)
            .full_width()
            .blocked_by(blocker)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_ignore_dialog(file_pattern.clone(), file_ignore_desc.clone(), window, cx);
            })),
        );
        if let Some(ext_pattern) = extension_ignore_pattern(&change.path) {
            let ext_label = format!("Ignore All {ext_pattern} Files…");
            let pattern_str = ext_pattern.to_string();
            let desc = format!(
                "Append `{ext_pattern}` to .gitignore to ignore all files with this extension."
            );
            section = section.child(
                Button::new("ctx-change-ignore-ext", ext_label, theme)
                    .leading_icon(Icon::Minus)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_ignore_dialog(pattern_str.clone(), desc.clone(), window, cx);
                    })),
            );
        }
        section
    }

    fn render_change_copy_section(
        &self,
        copy_full: String,
        copy_rel: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new("ctx-change-copy-path", "Copy File Path", theme)
                    .leading_icon(Icon::Copy)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text_with_notice(copy_full.clone(), "Copied file path", cx);
                    })),
            )
            .child(
                Button::new("ctx-change-copy-rel-path", "Copy Relative File Path", theme)
                    .leading_icon(Icon::Copy)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text_with_notice(
                            copy_rel.clone(),
                            "Copied relative file path",
                            cx,
                        );
                    })),
            )
    }

    fn render_change_system_section(
        &self,
        target_path: PathBuf,
        is_deleted: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let reveal_path = target_path.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new("ctx-change-reveal", "Reveal in File Explorer", theme)
                    .leading_icon(Icon::FolderOpen)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_checkout_path(reveal_path.clone(), false, cx);
                    })),
            )
            .child(
                Button::new(
                    "ctx-change-open-default",
                    "Open with Default Program",
                    theme,
                )
                .leading_icon(Icon::ExternalLink)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .blocked_by(is_deleted.then_some("This file is deleted in the working tree"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_checkout_path(target_path.clone(), true, cx);
                })),
            )
    }

    fn render_commit_context_items(
        &self,
        commit: &CommitSummary,
        is_head: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let blocker = self.mutation_blocker();
        let target = CommitTarget {
            id: commit.id.clone(),
            short_id: commit.short_id.clone(),
            summary: commit.summary.clone(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(self.render_commit_history_actions(commit, &target, is_head, blocker, cx))
            .child(self.context_menu_divider())
            .child(self.render_commit_branch_actions(&target, is_head, blocker, cx))
            .child(self.context_menu_divider())
            .child(self.render_commit_copy_actions(commit, cx))
    }

    fn render_commit_history_actions(
        &self,
        commit: &CommitSummary,
        target: &CommitTarget,
        is_head: bool,
        blocker: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let has_parent = !commit.parents.is_empty();
        let body = commit.body.clone();
        let amend_target = target.clone();
        let undo_target = target.clone();
        let revert_target = target.clone();
        let cherry_target = target.clone();
        let amend_blocker = blocker
            .or_else(|| (!is_head).then_some("Only the latest (HEAD) commit can be amended"));
        let undo_blocker = blocker
            .or_else(|| (!is_head).then_some("Only the latest (HEAD) commit can be undone"))
            .or_else(|| (!has_parent).then_some("The initial commit cannot be undone"));
        let cherry_blocker = blocker.or_else(|| is_head.then_some("Commit is already at HEAD"));

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new("ctx-commit-amend", "Amend Commit…", theme)
                    .leading_icon(Icon::GitCommit)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(amend_blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_amend_dialog(amend_target.clone(), body.clone(), window, cx);
                    })),
            )
            .child(
                Button::new("ctx-commit-undo", "Undo Commit…", theme)
                    .leading_icon(Icon::Undo2)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(undo_blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_commit_action_dialog(
                            CommitContextAction::UndoLastCommit,
                            undo_target.clone(),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("ctx-commit-revert", "Revert Changes in Commit…", theme)
                    .leading_icon(Icon::Undo2)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_commit_action_dialog(
                            CommitContextAction::RevertCommit,
                            revert_target.clone(),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("ctx-commit-cherry-pick", "Cherry-pick Commit…", theme)
                    .leading_icon(Icon::GitCommit)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(cherry_blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_commit_action_dialog(
                            CommitContextAction::CherryPick,
                            cherry_target.clone(),
                            window,
                            cx,
                        );
                    })),
            )
    }

    fn render_commit_branch_actions(
        &self,
        target: &CommitTarget,
        is_head: bool,
        blocker: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let branch_target = target.clone();
        let tag_target = target.clone();
        let checkout_target = target.clone();
        let checkout_blocker =
            blocker.or_else(|| is_head.then_some("Commit is already checked out"));

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new(
                    "ctx-commit-create-branch",
                    "Create Branch from Commit…",
                    theme,
                )
                .leading_icon(Icon::GitBranch)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .blocked_by(blocker)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_new_branch_at_dialog(branch_target.clone(), window, cx);
                })),
            )
            .child(
                Button::new("ctx-commit-create-tag", "Create Tag…", theme)
                    .leading_icon(Icon::Plus)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_create_tag_dialog(tag_target.clone(), window, cx);
                    })),
            )
            .child(
                Button::new("ctx-commit-checkout", "Checkout Commit…", theme)
                    .leading_icon(Icon::ArrowRight)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(checkout_blocker)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_commit_action_dialog(
                            CommitContextAction::CheckoutCommit,
                            checkout_target.clone(),
                            window,
                            cx,
                        );
                    })),
            )
    }

    fn render_commit_copy_actions(
        &self,
        commit: &CommitSummary,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let sha = commit.id.clone();
        let short_sha = commit.short_id.clone();
        let summary_text = commit.summary.clone();
        let github_url = self
            .active_github_link()
            .and_then(|link| link.repo.as_ref())
            .zip(self.services.forge.as_ref())
            .map(|(repo, forge)| repo.commit_url(forge.client.web_base(), &commit.id));

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new("ctx-commit-copy-sha", "Copy SHA", theme)
                    .leading_icon(Icon::Copy)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text_with_notice(
                            sha.clone(),
                            format!("Copied commit SHA {short_sha}"),
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("ctx-commit-copy-message", "Copy Commit Message", theme)
                    .leading_icon(Icon::Copy)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text_with_notice(
                            summary_text.clone(),
                            "Copied commit message",
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("ctx-commit-reveal", "Reveal Repository Folder", theme)
                    .leading_icon(Icon::FolderOpen)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_checkout_path(PathBuf::new(), false, cx);
                    })),
            )
            .when_some(github_url, |el, url| {
                el.child(
                    Button::new("ctx-commit-view-github", "View on GitHub", theme)
                        .leading_icon(Icon::ExternalLink)
                        .variant(ButtonVariant::Subtle)
                        .full_width()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.context_menu = None;
                            this.open_in_browser(&url, cx);
                        })),
                )
            })
    }
}
