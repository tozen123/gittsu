use super::*;
use gittsu_ui::motion;
use gpui::AnimationExt;

impl WorkspaceView {
    /// Renders the header: *Current repository* | *Current branch* | sync call to action,
    /// followed by the read-only marker and utility controls on the right.
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .w_full()
            .h(px(ControlMetrics::TOOLBAR_HEIGHT))
            .bg(colors.background)
            .border_b_1()
            .border_color(colors.border)
            .child(self.render_repo_section(cx))
            .child(self.render_branch_section(cx))
            .child(self.render_sync_section(cx))
            .child(div().flex_1())
            .child(self.render_toolbar_utilities(cx))
    }

    /// Display name shown in the toolbar's Current Repository section (`owner/repo` when
    /// mapped to GitHub, otherwise the local repository folder name).
    #[must_use]
    pub fn displayed_repository_name(&self) -> String {
        self.active_github_link()
            .and_then(|link| link.repo.as_ref())
            .map(gittsu_core::GitHubRepo::slug)
            .or_else(|| {
                self.active_repo_id
                    .as_ref()
                    .and_then(|id| self.github.repo_slugs.get(id))
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| {
                self.active_repository()
                    .map_or_else(|| "Open a repository".to_owned(), |repo| repo.name.clone())
            })
    }

    fn render_repo_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title: SharedString = self.displayed_repository_name().into();

        ToolbarSection::new(
            "toolbar-repo-selector",
            Icon::Monitor,
            "Current repository",
            title,
            self.theme,
        )
        .width(self.sidebar_width)
        .dropdown(true)
        .active(self.is_menu_open(OpenMenu::Repository))
        .focus_handle(self.repo_selector_focus_handle.clone())
        .on_click(cx.listener(|this, _, _, cx| {
            if this.repositories.is_empty() && this.services.pick_folder.is_some() {
                this.open_repository_dialog(cx);
            } else {
                this.toggle_menu(OpenMenu::Repository, cx);
            }
        }))
    }

    fn render_branch_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.state.snapshot();
        let title: SharedString = snapshot.map_or_else(
            || "No branch".into(),
            |snap| snap.branch.display_name().into(),
        );
        let blocker = if snapshot.is_none() {
            Some("Open a repository first")
        } else {
            self.mutation_blocker()
        };

        let section = ToolbarSection::new(
            "toolbar-branch-selector",
            Icon::GitBranch,
            "Current branch",
            title,
            self.theme,
        )
        .width(ControlMetrics::TOOLBAR_SECTION_WIDTH)
        .dropdown(true)
        .active(self.is_menu_open(OpenMenu::Branch))
        .focus_handle(self.branch_selector_focus_handle.clone())
        .disabled(blocker.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.toggle_branch_menu(cx)));
        match blocker {
            Some(reason) => section.disabled_reason(reason),
            None => section,
        }
    }

    fn running_sync_section(
        &self,
        operation: &RunningOperation,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let colors = theme.colors;
        let progress = operation.progress.as_ref();
        let cancelling = operation
            .cancel
            .as_ref()
            .is_some_and(gittsu_core::CancellationToken::is_cancelled);
        let caption: SharedString = if cancelling {
            "Waiting for Git".into()
        } else if operation.kind.is_remote() {
            overlays::progress_caption(progress)
        } else {
            "Updating repository".into()
        };
        div()
            .id("toolbar-sync-action")
            .debug_selector(|| "toolbar-sync-action".to_owned())
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .w(px(ControlMetrics::TOOLBAR_SECTION_WIDTH))
            .h_full()
            .px(px(Spacing::SM))
            .gap(px(Spacing::SM))
            .bg(colors.surface_elevated)
            .border_r_1()
            .border_color(colors.border)
            .child(Icon::LoaderCircle.element(Spacing::LG, colors.accent_text))
            .child(
                div()
                    .id("sync-progress")
                    .debug_selector(|| "sync-progress".to_owned())
                    .role(Role::ProgressIndicator)
                    .aria_label(format!("{}, {caption}", operation.label))
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(Spacing::XS))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(theme.typography.caption))
                            .text_color(colors.text_secondary)
                            .child(caption),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(theme.typography.body))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text_primary)
                            .child(operation.label.clone()),
                    ),
            )
            .when_some(overlays::progress_fraction(progress), |el, fraction| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .debug_selector(|| "sync-progress-track".to_owned())
                        .child(gittsu_ui::ProgressBar::new(Some(fraction), theme)),
                )
            })
            .when(operation.cancel.is_some(), |el| {
                el.child(
                    IconButton::new(
                        "toolbar-cancel-operation",
                        Icon::X,
                        "Cancel the running operation",
                        theme,
                    )
                    .focus_handle(self.sync_focus_handle.clone())
                    .disabled(cancelling)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_operation(cx))),
                )
            })
            .with_animation("sync-start", motion::reveal(motion::SNAPPY), |el, t| {
                el.opacity(0.92 + 0.08 * t)
            })
            .into_any_element()
    }

    fn render_sync_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        if let Some(operation) = self
            .operation
            .as_ref()
            .filter(|op| op.kind != OperationKind::Clone)
        {
            return self.running_sync_section(operation, cx);
        }
        let mut count = None;
        let (icon, title, caption, blocker): (Icon, SharedString, SharedString, Option<&str>) =
            match self.state.snapshot() {
                Some(snap) => {
                    let action = snap.branch.sync_action();
                    count = match &action {
                        SyncAction::Push { ahead, .. } => *ahead,
                        SyncAction::Pull { behind, .. }
                            if snap.branch.tracking == gittsu_core::Tracking::Known =>
                        {
                            Some(*behind)
                        }
                        _ => None,
                    };
                    let icon = sync_icon(&action);
                    let blocker = match action {
                        SyncAction::PublishRepository => {
                            Some("Create the first commit before publishing")
                        }
                        SyncAction::Unavailable
                            if snap.branch.tracking == gittsu_core::Tracking::Unknown =>
                        {
                            Some("Refresh to resolve the upstream")
                        }
                        SyncAction::Unavailable if snap.branch.is_detached() => {
                            Some("Switch to a branch to sync with a remote")
                        }
                        SyncAction::Unavailable => {
                            Some("Check your push remote and branch configuration in Git")
                        }
                        _ => self.mutation_blocker(),
                    };
                    (
                        icon,
                        match (&action, &snap.branch.push_target) {
                            (SyncAction::PublishBranch, Some(target)) => {
                                format!("Publish to {}", target.remote)
                            }
                            _ => action.title(),
                        }
                        .into(),
                        match (&action, &snap.branch.push_target) {
                            (SyncAction::Push { ahead: None, .. }, Some(target)) => {
                                format!("To {}/{} (count capped)", target.remote, target.branch)
                            }
                            (SyncAction::Fetch { .. }, Some(target))
                                if target.tracking == gittsu_core::Tracking::Unknown
                                    && snap.branch.tracking == gittsu_core::Tracking::Known =>
                            {
                                format!("{}/{} unknown", target.remote, target.branch)
                            }
                            (
                                SyncAction::Pull { .. }
                                | SyncAction::Fetch { .. }
                                | SyncAction::Unavailable,
                                _,
                            ) if snap.branch.tracking != gittsu_core::Tracking::Known => {
                                snap.branch.sync_label()
                            }
                            (SyncAction::Push { .. } | SyncAction::PublishBranch, Some(target)) => {
                                format!("To {}/{}", target.remote, target.branch)
                            }
                            _ => action.description(),
                        }
                        .into(),
                        blocker,
                    )
                }
                None => (
                    Icon::ArrowDownUp,
                    "Sync unavailable".into(),
                    "Open a repository first".into(),
                    Some("Open a repository first"),
                ),
            };

        let section = ToolbarSection::new("toolbar-sync-action", icon, caption, title, theme)
            .count(count)
            .width(ControlMetrics::TOOLBAR_SECTION_WIDTH)
            .focus_handle(self.sync_focus_handle.clone())
            .disabled(blocker.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                this.run_sync_action(cx);
            }));
        match blocker {
            Some(reason) => section.disabled_reason(reason),
            None => section,
        }
        .into_any_element()
    }

    fn render_toolbar_utilities(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let is_loading = self.state.load_state().is_loading();

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::SM))
            .px(px(Spacing::MD))
            .children(self.render_pull_request_badge(cx))
            .when(
                self.active_repository().is_some() && !self.git_operations_available(),
                |this| this.child(StatusBadge::new("Read-only", StatusTone::Muted, theme)),
            )
            .child(
                IconButton::new(
                    "toolbar-refresh",
                    if is_loading {
                        Icon::LoaderCircle
                    } else {
                        Icon::RefreshCw
                    },
                    "Refresh repository (Ctrl+R)",
                    theme,
                )
                .disabled(is_loading || self.active_repo_id.is_none())
                .focus_handle(self.refresh_focus_handle.clone())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.refresh(cx);
                })),
            )
            .child(
                IconButton::new("toolbar-app-menu", Icon::Menu, "Application menu", theme)
                    .focus_handle(self.app_menu_focus_handle.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_menu(OpenMenu::App, cx);
                    })),
            )
    }

    pub(super) fn render_repo_dropdown(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        div()
            .id("repo-selector-popover")
            .max_h(gpui::relative(0.72))
            // Keep the backdrop from dismissing the menu before a row receives its click.
            .occlude()
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .left_0()
            .w(px(self.sidebar_width))
            .p(px(Spacing::XS))
            .rounded(px(ControlMetrics::RADIUS_MD))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .child(
                div()
                    .px(px(Spacing::SM))
                    .py(px(Spacing::XS))
                    .text_size(px(typography.caption))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_muted)
                    .child("Recent Repositories"),
            )
            .child(self.recent_repository_list(cx))
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(Spacing::XS))
                    .pt(px(Spacing::XS))
                    .border_t_1()
                    .border_color(colors.border_subtle)
                    .child(
                        Button::new("repo-menu-open-folder", "Open Repository… (Ctrl+O)", theme)
                            .variant(ButtonVariant::Primary)
                            .full_width()
                            .disabled(self.services.pick_folder.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_repository_dialog(cx);
                            })),
                    ),
            )
            .with_animation("recent-entry", motion::reveal(motion::SNAPPY), |el, t| {
                el.opacity(0.94 + 0.06 * t)
            })
    }

    fn recent_repository_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_id = self.active_repo_id.as_ref();
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        div()
            .id("repo-menu-list")
            .debug_selector(|| "repo-menu-list".to_owned())
            .min_h_0()
            .overflow_y_scroll()
            .children(self.repositories.iter().enumerate().map(|(idx, repo)| {
                let is_active = active_id == Some(&repo.id);
                let repo_id = repo.id.clone();
                let display_name: SharedString = self
                    .github
                    .repo_slugs
                    .get(&repo.id)
                    .cloned()
                    .unwrap_or_else(|| repo.name.clone().into());
                let path_display = gittsu_core::model::format_display_path(&repo.path);

                let row = div()
                    .id(("repo-menu-item", idx))
                    .aria_label(format!("{display_name}, {path_display}"))
                    .debug_selector(move || format!("repo-menu-item-{idx}"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::SM))
                    .px(px(Spacing::SM))
                    .py(px(Spacing::XS))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_repository(repo_id.clone(), cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(typography.body))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.text_primary)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(display_name),
                            )
                            .child(
                                div()
                                    .text_size(px(typography.caption))
                                    .text_color(colors.text_muted)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(path_display),
                            ),
                    );
                let base = if is_active {
                    colors.surface_selected
                } else {
                    colors.surface_elevated
                };
                motion::HoverRow::new(row, base, colors.surface_hover)
            }))
    }

    /// One radio row in the hamburger menu's appearance section.
    fn render_appearance_item(
        &self,
        preference: ThemePreference,
        icon: Icon,
        cx: &mut Context<Self>,
    ) -> motion::HoverRow {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let current = self.theme_preference;

        let selected = current == preference;
        let id = match preference {
            ThemePreference::System => "app-menu-theme-system",
            ThemePreference::Light => "app-menu-theme-light",
            ThemePreference::Dark => "app-menu-theme-dark",
        };
        let row = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::MenuItemRadio)
            .aria_label(format!("{} theme", preference.label()))
            .flex()
            .items_center()
            .gap(px(Spacing::SM))
            .h(px(ControlMetrics::CONTROL_HEIGHT))
            .px(px(Spacing::SM))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .when(selected, |this| this.bg(colors.surface_selected))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_menu = None;
                this.set_theme_preference(preference, cx);
            }))
            .child(icon.element(14.0, colors.text_secondary))
            .child(
                div()
                    .flex_1()
                    .text_size(px(typography.body))
                    .text_color(colors.text_primary)
                    .child(preference.label()),
            )
            .when(selected, |this| {
                this.child(Icon::Check.element(14.0, colors.accent_text))
            });
        let base = if selected {
            colors.surface_selected
        } else {
            colors.surface_elevated
        };
        motion::HoverRow::new(row, base, colors.surface_hover)
    }

    /// Hamburger menu: appearance (light / dark) now, room for application settings later.
    pub(super) fn render_app_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        let heading = |label: &'static str| {
            div()
                .px(px(Spacing::SM))
                .pt(px(Spacing::XS))
                .pb(px(Spacing::XS))
                .text_size(px(typography.caption))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors.text_muted)
                .child(label)
        };

        div()
            .id("app-menu-popover")
            .max_h(gpui::relative(0.8))
            .overflow_y_scroll()
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .right(px(Spacing::SM))
            .w(px(240.0))
            .p(px(Spacing::XS))
            .rounded(px(ControlMetrics::RADIUS_MD))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .occlude()
            .child(heading("Appearance"))
            .child(self.render_appearance_item(ThemePreference::System, Icon::Monitor, cx))
            .child(self.render_appearance_item(ThemePreference::Light, Icon::Sun, cx))
            .child(self.render_appearance_item(ThemePreference::Dark, Icon::Moon, cx))
            .child(
                div()
                    .my(px(Spacing::XS))
                    .h(px(1.0))
                    .bg(colors.border_subtle),
            )
            .child(
                Button::new("app-menu-clone-repo", "Clone Repository…", theme)
                    .leading_icon(Icon::Download)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .disabled(self.mutation_blocker().is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_clone_dialog(window, cx);
                    })),
            )
            .child(
                Button::new("app-menu-open-repo", "Open Repository…", theme)
                    .leading_icon(Icon::FolderOpen)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .disabled(self.services.pick_folder.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.open_repository_dialog(cx);
                    })),
            )
            .children(self.render_github_menu_items(cx))
            .child(
                Button::new("app-menu-settings", "Settings…", theme)
                    .leading_icon(Icon::Settings)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(
                        self.dialog
                            .is_some()
                            .then_some("Close the open dialog first"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_dialog(window, cx);
                    })),
            )
            .with_animation("app-entry", motion::reveal(motion::SNAPPY), |el, t| {
                el.opacity(0.94 + 0.06 * t)
            })
    }
}

fn sync_icon(action: &SyncAction) -> Icon {
    match action {
        SyncAction::PublishRepository | SyncAction::PublishBranch => Icon::Upload,
        SyncAction::Pull { .. } => Icon::ArrowDown,
        SyncAction::Push { .. } => Icon::ArrowUp,
        SyncAction::Fetch { .. } | SyncAction::Unavailable => Icon::RefreshCw,
    }
}
