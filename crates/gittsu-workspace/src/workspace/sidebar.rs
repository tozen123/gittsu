use super::*;

impl WorkspaceView {
    /// Thin draggable strip on the sidebar's right edge; double-click restores the default.
    pub(super) fn render_sidebar_resize_handle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;
        let active = self.sidebar_resizing;

        div()
            .id("sidebar-resize-handle")
            .debug_selector(|| "sidebar-resize-handle".to_owned())
            .role(Role::Splitter)
            .aria_label("Resize sidebar")
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .bottom_0()
            .left(px(self.sidebar_width - SIDEBAR_HANDLE_WIDTH / 2.0))
            .w(px(SIDEBAR_HANDLE_WIDTH))
            .cursor_col_resize()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(2.0))
                    .h_full()
                    .when(active, |this| this.bg(colors.accent))
                    .when(!active, |this| {
                        this.hover(move |style| style.bg(colors.border))
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        this.sidebar_resizing = false;
                        this.sidebar_width = ControlMetrics::SIDEBAR_WIDTH;
                    } else {
                        this.sidebar_resizing = true;
                    }
                    cx.notify();
                }),
            )
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let active_tab = self.state.active_tab();
        let changed_count = self
            .state
            .snapshot()
            .map_or(0, RepositorySnapshot::changed_file_count);

        let changes_segment = SegmentItem::new(
            "sidebar-tab-changes",
            "Changes",
            active_tab == SidebarTab::Changes,
            cx.listener(|this, _, _, cx| this.set_tab(SidebarTab::Changes, cx)),
        )
        .badge(changed_count.to_string());

        let history_segment = SegmentItem::new(
            "sidebar-tab-history",
            "History",
            active_tab == SidebarTab::History,
            cx.listener(|this, _, _, cx| this.set_tab(SidebarTab::History, cx)),
        );

        let list_section = match active_tab {
            SidebarTab::Changes => self.render_changes_list(cx).into_any_element(),
            SidebarTab::History => self.render_history_list(cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .w(px(self.sidebar_width))
            .flex_shrink_0()
            .h_full()
            .bg(colors.surface)
            .border_r_1()
            .border_color(colors.border)
            .child(
                div()
                    .p(px(Spacing::SM))
                    .border_b_1()
                    .border_color(colors.border_subtle)
                    .child(SegmentedControl::new(
                        "sidebar-tabs",
                        vec![changes_segment, history_segment],
                        theme,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(list_section),
            )
            .when(active_tab == SidebarTab::Changes, |this| {
                this.child(self.render_commit_panel(cx))
            })
    }

    fn render_changes_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new("Loading changes", "Inspecting repository statusâ€¦", theme)
                .into_any_element();
        }

        if self.state.load_state().error().is_some() {
            return EmptyState::new(
                "Status unavailable",
                "Resolve the repository error in the main pane to inspect changes.",
                theme,
            )
            .into_any_element();
        }

        let Some(snapshot) = self.state.snapshot() else {
            return EmptyState::new(
                "No repository open",
                "Open a local Git repository to inspect its working tree.",
                theme,
            )
            .into_any_element();
        };

        if snapshot.changes.is_empty() {
            return EmptyState::new(
                "Working tree clean",
                "No staged, unstaged, or untracked file changes detected.",
                theme,
            )
            .detail(format!("Branch: {}", snapshot.branch.display_name()))
            .into_any_element();
        }

        let count = snapshot.changes.len();
        let list = uniform_list(
            "changed-files-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let Some(snapshot) = this.state.snapshot() else {
                    return Vec::new();
                };
                let selected_path = this.state.selected_file();
                let theme = this.theme;
                let can_stage = this.mutation_blocker().is_none();

                range
                    .filter_map(|ix| {
                        let change = snapshot.changes.get(ix)?;
                        let is_selected = selected_path == Some(change.path.as_path());
                        Some(render_change_row(
                            ix,
                            change,
                            is_selected,
                            can_stage,
                            &theme,
                            cx,
                        ))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.files_scroll_handle)
        .flex_1()
        .min_h_0()
        .w_full();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_changes_header(snapshot, cx))
            .child(list)
            .into_any_element()
    }

    /// "N changed files" row with the stage-all checkbox and discard-all button.
    fn render_changes_header(
        &self,
        snapshot: &RepositorySnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let total = snapshot.changes.len();
        let counts = self.state.counts();
        let fully_staged = counts.fully_staged;
        let any_staged = counts.staged > 0;
        let state = match CheckState::from_counts(fully_staged, total) {
            CheckState::Unchecked if any_staged => CheckState::Indeterminate,
            state => state,
        };
        let blocked = self.mutation_blocker().is_some();
        let has_unstaged = fully_staged < total;

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::SM))
            .h(px(ControlMetrics::CONTROL_HEIGHT + Spacing::XS))
            .px(px(Spacing::MD))
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(
                Checkbox::new(
                    "changes-check-all",
                    state,
                    if state == CheckState::Checked {
                        "Unstage all changes"
                    } else {
                        "Stage all changes"
                    },
                    theme,
                )
                .disabled(blocked)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_all_staged(cx);
                })),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(theme.typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(format!(
                        "{total} changed file{}",
                        if total == 1 { "" } else { "s" }
                    )),
            )
            .child(
                IconButton::new(
                    "changes-discard-all",
                    Icon::Trash2,
                    "Discard all working-tree changesâ€¦",
                    theme,
                )
                .disabled(blocked || !has_unstaged)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.request_discard(None, cx);
                })),
            )
    }

    fn render_history_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new("Loading history", "Reading commit summariesâ€¦", theme)
                .into_any_element();
        }

        if self.state.load_state().error().is_some() {
            return EmptyState::new(
                "History unavailable",
                "Resolve the repository error in the main pane to inspect history.",
                theme,
            )
            .into_any_element();
        }

        let Some(snapshot) = self.state.snapshot() else {
            return EmptyState::new(
                "No repository open",
                "Open a local Git repository to inspect its commit history.",
                theme,
            )
            .into_any_element();
        };

        match &snapshot.history {
            CommitHistory::Unavailable { reason } => {
                EmptyState::new("Commit history unavailable", reason.clone(), theme)
                    .into_any_element()
            }
            CommitHistory::Available(commits) if commits.is_empty() => EmptyState::new(
                "No commits yet",
                "This branch does not have any commits recorded yet.",
                theme,
            )
            .into_any_element(),
            CommitHistory::Available(commits) => self
                .render_history_rows(commits.len(), None, cx)
                .into_any_element(),
            CommitHistory::Partial { commits, reason } => self
                .render_history_rows(commits.len(), Some(reason.clone()), cx)
                .into_any_element(),
        }
    }
    fn render_history_rows(
        &self,
        count: usize,
        reason: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let min_width = CommitGraphCell::column_width(self.cached_commit_graph.max_lanes()) + 160.0;
        let wide = min_width > self.sidebar_width - 1.0;
        let list = uniform_list(
            "commit-history-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let Some(snapshot) = this.state.snapshot() else {
                    return Vec::new();
                };
                let commits = snapshot.history.commits();
                let selected_id = this.state.selected_commit();
                let theme = this.theme;
                let max_lanes = this.cached_commit_graph.max_lanes();

                range
                    .filter_map(|ix| {
                        let commit = commits.get(ix)?;
                        let graph_row = this.cached_commit_graph.get(ix);
                        let is_selected = selected_id == Some(commit.id.as_str());
                        Some(render_commit_row(
                            ix,
                            commit,
                            graph_row,
                            max_lanes,
                            is_selected,
                            &theme,
                            cx,
                        ))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.commits_scroll_handle)
        .size_full()
        .min_w(px(min_width));
        // The sidebar slot is a block. Give the virtual list a definite viewport
        // and reserve space for the optional history limit notice.
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(reason, |el, reason| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(theme.typography.caption))
                        .p(px(Spacing::SM))
                        .debug_selector(|| "history-limit".to_owned())
                        .child(reason),
                )
            })
            .when(wide, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(theme.typography.caption))
                        .text_color(theme.colors.text_muted)
                        .px(px(Spacing::SM))
                        .child("Scroll sideways for more lanes"),
                )
            })
            .child(
                div()
                    .id("history-viewport")
                    .debug_selector(|| "history-viewport".to_owned())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_scroll()
                    .child(list),
            )
    }
    fn render_commit_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let branch_name = self
            .state
            .snapshot()
            .map_or_else(|| "branch".to_owned(), |snap| snap.branch.display_name());
        let staged = self.staged_file_count();
        let blocker = self.commit_blocker(cx);
        let committing = self.running_operation_kind() == Some(OperationKind::Commit);
        let label = if committing {
            "Committingâ€¦".to_owned()
        } else if staged == 0 {
            format!("Commit to {branch_name}")
        } else {
            format!(
                "Commit {staged} file{} to {branch_name}",
                if staged == 1 { "" } else { "s" }
            )
        };

        let button = Button::new("commit-submit", label, theme)
            .variant(ButtonVariant::Primary)
            .leading_icon(Icon::GitCommit)
            .full_width()
            .disabled(blocker.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                this.commit(cx);
            }));
        let button = match blocker {
            Some(reason) => button.disabled_reason(reason),
            None => button,
        };

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .p(px(Spacing::MD))
            .gap(px(Spacing::SM))
            .bg(colors.surface_elevated)
            .border_t_1()
            .border_color(colors.border)
            .child(self.inputs.commit_summary.clone())
            .child(self.inputs.commit_description.clone())
            .child(button)
            .child(
                div()
                    .text_size(px(typography.caption))
                    .text_color(colors.text_muted)
                    .child(match blocker {
                        Some(reason) if !committing => SharedString::from(reason),
                        _ => SharedString::from("Ctrl+Enter commits the staged changes."),
                    }),
            )
    }
}
