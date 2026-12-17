//! History viewport, ref badges and graph presentation.
use super::*;

impl WorkspaceView {
    pub(super) fn render_history_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new(
                "Loading history",
                "Reading commit summariesÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦",
                theme,
            )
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
}

// GraphRow clones only shared slice handles. Convert segments on demand during paint.
struct RowPaths(GraphRow);

fn cell_edge(edge: &gittsu_core::GraphEdge) -> GraphCellEdge {
    GraphCellEdge {
        from_lane: edge.from_lane,
        to_lane: edge.to_lane,
        color_index: edge.color_index,
    }
}

impl gittsu_ui::GraphCellPaths for RowPaths {
    fn rails(&self) -> impl Iterator<Item = GraphCellLane> {
        self.0.pass_through.iter().map(|lane| GraphCellLane {
            lane: lane.lane,
            color_index: lane.color_index,
        })
    }

    fn incoming(&self) -> impl Iterator<Item = GraphCellEdge> {
        self.0.incoming.iter().map(cell_edge)
    }

    fn outgoing(&self) -> impl Iterator<Item = GraphCellEdge> {
        self.0.outgoing.iter().map(cell_edge)
    }
}

fn build_graph_cell(
    row: &GraphRow,
    max_lanes: usize,
    is_selected: bool,
    theme: &Theme,
) -> impl IntoElement + use<> {
    CommitGraphCell::new(
        row.lane,
        row.color_index,
        row.is_merge,
        is_selected,
        row.has_incoming,
        max_lanes,
        *theme,
    )
    .with_paths(RowPaths(row.clone()))
}

fn render_commit_row(
    index: usize,
    commit: &CommitSummary,
    graph_row: Option<&GraphRow>,
    max_lanes: usize,
    is_selected: bool,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> gpui::Stateful<gpui::Div> {
    let colors = theme.colors;
    let typography = theme.typography;
    let commit_id = commit.id.clone();
    let graph_cell = graph_row.map(|row| build_graph_cell(row, max_lanes, is_selected, theme));

    div()
        .id(("commit-row", index))
        .debug_selector(move || format!("commit-row-{index}"))
        .role(Role::ListItem)
        .aria_label(commit.summary.clone())
        .flex()
        .items_center()
        .w_full()
        .h(px(ControlMetrics::COMMIT_ROW_HEIGHT))
        .bg(if is_selected {
            colors.surface_selected
        } else {
            colors.surface
        })
        .cursor_pointer()
        .hover(move |style| {
            if is_selected {
                style.bg(colors.surface_selected)
            } else {
                style.bg(colors.surface_hover)
            }
        })
        .on_click(cx.listener(move |view, _, _, cx| {
            view.select_commit(&commit_id, cx);
        }))
        .children(graph_cell)
        .child(
            div()
                .debug_selector(move || format!("commit-text-{index}"))
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .pr(px(Spacing::MD))
                .gap(px(Spacing::XS))
                .border_b_1()
                .border_color(colors.border_subtle)
                .child(render_commit_summary_line(commit, is_selected, theme))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(Spacing::SM))
                        .text_size(px(typography.caption))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(Spacing::SM))
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_color(colors.accent_text)
                                        .child(commit.short_id.clone()),
                                )
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_color(colors.text_secondary)
                                        .child(commit.author_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(colors.text_muted)
                                .child(commit.timestamp_display.clone()),
                        ),
                ),
        )
}

fn render_commit_summary_line(commit: &CommitSummary, is_selected: bool, theme: &Theme) -> Div {
    let colors = theme.colors;
    let typography = theme.typography;
    let visible_refs = commit.refs.iter().take(2);
    let extra_refs = commit.refs.len().saturating_sub(2);

    div()
        .flex()
        .items_center()
        .gap(px(Spacing::XS))
        .w_full()
        .min_w_0()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(typography.body))
                .font_weight(if is_selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(colors.text_primary)
                .child(commit.summary.clone()),
        )
        .children(visible_refs.map(|commit_ref| {
            let tone = match commit_ref.kind {
                CommitRefKind::Head => StatusTone::Accent,
                CommitRefKind::LocalBranch => StatusTone::Success,
                CommitRefKind::Tag => StatusTone::Warning,
                CommitRefKind::RemoteBranch => StatusTone::Muted,
            };
            StatusBadge::new(commit_ref.name.clone(), tone, *theme)
        }))
        .when(extra_refs > 0, |el| {
            el.child(StatusBadge::new(
                format!("+{extra_refs}"),
                StatusTone::Muted,
                *theme,
            ))
        })
}
