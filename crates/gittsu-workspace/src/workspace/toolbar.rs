use super::*;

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

    fn render_repo_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title: SharedString = self.active_repository().map_or_else(
            || "Open a repository".into(),
            |repo| repo.name.clone().into(),
        );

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

    fn running_sync_section(&self) -> Option<ToolbarSection> {
        let theme = self.theme;
        let operation = self
            .operation
            .as_ref()
            .filter(|operation| operation.kind != OperationKind::Clone)?;
        let icon = match operation.kind {
            OperationKind::Pull => Icon::ArrowDown,
            OperationKind::Push => Icon::ArrowUp,
            _ => Icon::RefreshCw,
        };
        Some(
            ToolbarSection::new(
                "toolbar-sync-action",
                icon,
                if operation.kind.is_remote() {
                    overlays::progress_caption(operation.progress.as_ref())
                } else {
                    "Git operation in progress".into()
                },
                operation.label.clone(),
                theme,
            )
            .width(ControlMetrics::TOOLBAR_SECTION_WIDTH)
            .active(true)
            .focus_handle(self.sync_focus_handle.clone()),
        )
    }

    fn render_sync_section(&self, cx: &mut Context<Self>) -> ToolbarSection {
        let theme = self.theme;
        if let Some(section) = self.running_sync_section() {
            return section;
        }
        let mut count = None;
        let (icon, title, caption, blocker): (Icon, SharedString, SharedString, Option<&str>) =
            match self.state.snapshot() {
                Some(snap) => {
                    let action = snap.branch.sync_action();
                    if snap.branch.tracking == gittsu_core::Tracking::Known {
                        count = match &action {
                            SyncAction::Push { .. } => snap
                                .branch
                                .push_target
                                .as_ref()
                                .and_then(|target| target.outgoing),
                            SyncAction::Pull { behind, .. } => Some(*behind),
                            _ => None,
                        };
                    }
                    let icon = match action {
                        SyncAction::PublishRepository | SyncAction::PublishBranch => Icon::Upload,
                        SyncAction::Pull { .. } => Icon::ArrowDown,
                        SyncAction::Push { .. } => Icon::ArrowUp,
                        SyncAction::Fetch { .. } | SyncAction::Unavailable => Icon::RefreshCw,
                    };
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
                            _ if snap.branch.tracking != gittsu_core::Tracking::Known => {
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
    }

    fn render_toolbar_utilities(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let is_loading = self.state.load_state().is_loading();

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::SM))
            .px(px(Spacing::MD))
            .when(is_loading, |this| {
                this.child(
                    div()
                        .text_size(px(typography.caption))
                        .text_color(colors.accent_text)
                        .child("Refreshing…"),
                )
            })
            .when(
                self.active_repository().is_some() && !self.git_operations_available(),
                |this| this.child(StatusBadge::new("READ-ONLY", StatusTone::Muted, theme)),
            )
            .when(
                self.operation
                    .as_ref()
                    .is_some_and(|op| op.cancel.is_some()),
                |this| {
                    this.child(
                        IconButton::new(
                            "toolbar-cancel-operation",
                            Icon::X,
                            "Cancel the running operation",
                            theme,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_operation(cx))),
                    )
                },
            )
            .child(
                IconButton::new(
                    "toolbar-refresh",
                    Icon::RefreshCw,
                    "Refresh repository (Ctrl+R)",
                    theme,
                )
                .disabled(self.active_repo_id.is_none())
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
            .gap(px(2.0))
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
                let path_display = gittsu_core::model::format_display_path(&repo.path);

                div()
                    .id(("repo-menu-item", idx))
                    .debug_selector(move || format!("repo-menu-item-{idx}"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::SM))
                    .px(px(Spacing::SM))
                    .py(px(6.0))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .bg(if is_active {
                        colors.surface_selected
                    } else {
                        colors.surface_elevated
                    })
                    .cursor_pointer()
                    .hover(move |style| style.bg(colors.surface_hover))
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
                                    .child(repo.name.clone()),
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
                    )
            }))
    }

    /// One radio row in the hamburger menu's appearance section.
    fn render_appearance_item(
        &self,
        preference: ThemePreference,
        icon: Icon,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let current = self.theme_preference;

        let selected = current == preference;
        let id = match preference {
            ThemePreference::System => "app-menu-theme-system",
            ThemePreference::Light => "app-menu-theme-light",
            ThemePreference::Dark => "app-menu-theme-dark",
        };
        div()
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
            .hover(move |style| style.bg(colors.surface_hover))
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
            })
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
                .pb(px(2.0))
                .text_size(px(typography.caption))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors.text_muted)
                .child(label)
        };

        div()
            .id("app-menu-popover")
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
            .gap(px(2.0))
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
            .child(
                Button::new("app-menu-settings", "Settings", theme)
                    .leading_icon(Icon::Settings)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .disabled(true)
                    .disabled_reason("Application settings are coming in a later milestone"),
            )
    }
}
