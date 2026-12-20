//! History viewport, ref badges and graph presentation.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HistoryLayout {
    Compact,
    Full,
}

#[derive(Clone, Copy)]
struct CommitRowFlags {
    selected: bool,
    is_head: bool,
}

#[derive(Clone, Copy)]
struct RowSpace {
    graph: f32,
    width: f32,
}

impl WorkspaceView {
    pub(super) fn render_history_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new("Loading history", "Reading commit summaries...", theme)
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
            CommitHistory::Loading => LoadingState::new(
                "Loading history",
                "Reading recent commits and references...",
                theme,
            )
            .into_any_element(),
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

    fn commit_list(
        &self,
        count: usize,
        space: RowSpace,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        uniform_list(
            "commit-history-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let selected_id = this.state.selected_commit();
                let theme = this.theme;
                // Lanes cannot be drawn faithfully for a subset of commits.
                let graph = this.state.commit_filter().is_none();

                range
                    .filter_map(|ix| {
                        let (index, commit) = this.state.visible_commit(ix)?;
                        let graph_row =
                            graph.then(|| this.cached_commit_graph.get(index)).flatten();
                        let flags = CommitRowFlags {
                            selected: selected_id == Some(commit.id.as_str()),
                            is_head: index == 0
                                || commit.refs.iter().any(|r| r.kind == CommitRefKind::Head),
                        };
                        Some(render_commit_row(
                            ix, commit, graph_row, space, flags, &theme, cx,
                        ))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.commits_scroll_handle)
        .size_full()
        .min_w(px(space.width))
    }

    fn render_history_rows(
        &self,
        loaded: usize,
        reason: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let filtered = self.state.commit_filter().is_some();
        let count = self.state.visible_commit_count();
        let available = self.sidebar_width - 1.0;
        let natural = if filtered {
            0.0
        } else {
            CommitGraphCell::column_width(self.cached_commit_graph.max_lanes())
        };
        // Clip between lane centers so the last visible node stays intact.
        let pitch = gittsu_ui::GRAPH_LANE_WIDTH;
        let padding = gittsu_ui::GRAPH_PADDING_X;
        let budget = padding + ((available * 0.4 - padding) / pitch).floor() * pitch;
        let wide = natural > budget;
        let full = wide && self.history_layout == HistoryLayout::Full;
        let space = RowSpace {
            graph: if full { natural } else { budget },
            width: if full {
                available.max(natural + 180.0)
            } else {
                available
            },
        };
        let list = self.commit_list(count, space, cx);
        // The sidebar slot is a block. Give the virtual list a definite viewport
        // and reserve space for the optional history limit notice.
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_list_filter(SidebarTab::History, cx))
            .when(filtered, |el| {
                el.child(self.render_filter_note(
                    "history-filter-note",
                    format!(
                        "{count} of {loaded} loaded commit{}. The graph is hidden while filtering.",
                        if loaded == 1 { "" } else { "s" }
                    ),
                ))
            })
            .when(reason.is_some() || wide, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .px(px(Spacing::XS))
                        .py(px(Spacing::XS))
                        .text_size(px(theme.typography.caption))
                        .text_color(theme.colors.text_muted)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .debug_selector(|| "history-limit".to_owned())
                                .child(reason.unwrap_or_default()),
                        )
                        .when(wide, |bar| {
                            bar.child(
                                Button::new(
                                    "history-layout",
                                    if full { "Compact" } else { "Full graph" },
                                    theme,
                                )
                                .compact()
                                .variant(ButtonVariant::Subtle)
                                .on_click(cx.listener(
                                    move |ws, _, _, cx| {
                                        ws.history_layout = if full {
                                            HistoryLayout::Compact
                                        } else {
                                            HistoryLayout::Full
                                        };
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                )
            })
            .when(count == 0, |el| {
                el.child(EmptyState::new(
                    "No matching commits",
                    "No loaded commit subject, author or ID matches the filter. Press Escape in the filter to clear it.",
                    theme,
                ))
            })
            .when(count > 0, |el| el.child(
                div()
                    .id(if full {
                        "history-expanded"
                    } else {
                        "history-viewport"
                    })
                    .debug_selector(|| "history-viewport".to_owned())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_scroll()
                    .child(list),
            ))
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

fn graph_width(row: &GraphRow, space: RowSpace) -> f32 {
    CommitGraphCell::column_width(row.lane_count).min(space.graph)
}

fn build_graph_cell(
    index: usize,
    row: &GraphRow,
    space: RowSpace,
    selected: bool,
    theme: &Theme,
) -> Div {
    let width = graph_width(row, space);
    let cell = CommitGraphCell::new(
        row.lane,
        row.color_index,
        row.is_merge,
        selected,
        row.has_incoming,
        row.lane_count,
        *theme,
    )
    .with_paths(RowPaths(row.clone()));
    // Keep rails aligned on the left. Label an off-screen node with its actual lane
    // instead of moving it onto another branch.
    let outside = CommitGraphCell::column_width(row.lane + 1) - gittsu_ui::GRAPH_PADDING_X > width;
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h_full()
        .child(
            div()
                .debug_selector(move || format!("commit-rails-{index}"))
                .w(px(width))
                .h_full()
                .flex_shrink_0()
                .overflow_x_hidden()
                .child(cell),
        )
        .when(outside, |el| {
            el.child(
                div()
                    .debug_selector(move || format!("commit-lane-label-{index}"))
                    .flex_shrink_0()
                    .px(px(Spacing::XS))
                    .text_size(px(theme.typography.caption))
                    .text_color(
                        theme.colors.graph_lanes[row.color_index % theme.colors.graph_lanes.len()],
                    )
                    .child(format!("L{}", row.lane + 1)),
            )
        })
}

fn render_commit_row(
    index: usize,
    commit: &CommitSummary,
    graph_row: Option<&GraphRow>,
    space: RowSpace,
    flags: CommitRowFlags,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> gittsu_ui::motion::HoverRow {
    let colors = theme.colors;
    let commit_id = commit.id.clone();
    let commit_for_menu = commit.clone();
    let is_head = flags.is_head;
    let text_width = space.width - graph_row.map_or(0.0, |row| graph_width(row, space));
    let row = div()
        .id(("commit-row", index))
        .debug_selector(move || format!("commit-row-{index}"))
        .role(Role::ListItem)
        .aria_label(format!(
            "{}, {}, {}",
            commit.summary, commit.author_name, commit.short_id
        ))
        .flex()
        .items_center()
        .w_full()
        .h(px(ControlMetrics::COMMIT_ROW_HEIGHT))
        .cursor_pointer()
        .on_click(cx.listener(move |view, _, _, cx| view.select_commit(&commit_id, cx)))
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&view.focus_handle, cx);
                view.open_commit_context_menu(commit_for_menu.clone(), is_head, event.position, cx);
            }),
        )
        .children(graph_row.map(|row| build_graph_cell(index, row, space, flags.selected, theme)))
        .child(render_commit_line(
            index,
            commit,
            flags.selected,
            text_width,
            theme,
        ));
    let (base, over) = if flags.selected {
        (colors.surface_selected, colors.surface_selected)
    } else {
        (colors.surface, colors.surface_hover)
    };
    gittsu_ui::motion::HoverRow::new(row, base, over)
}

fn render_commit_line(
    index: usize,
    commit: &CommitSummary,
    selected: bool,
    width: f32,
    theme: &Theme,
) -> Div {
    let colors = theme.colors;
    let label = commit.refs.first();
    let author = width >= if label.is_some() { 350. } else { 220. };
    div()
        .debug_selector(move || format!("commit-text-{index}"))
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .pr(px(Spacing::XS))
        .gap(px(Spacing::XS))
        .child(
            div()
                .debug_selector(move || format!("commit-subject-{index}"))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(theme.typography.body))
                .font_weight(if selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(colors.text_primary)
                .child(commit.summary.clone()),
        )
        .when(author, |line| {
            line.child(
                div()
                    .max_w(px(width * 0.23))
                    .flex_shrink_0()
                    .text_size(px(theme.typography.caption))
                    .text_color(colors.text_muted)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(commit.author_name.clone()),
            )
        })
        .child(div().flex_1().min_w_0())
        .when_some(label, |line, label| {
            let color = match label.kind {
                CommitRefKind::Head => colors.accent_text,
                CommitRefKind::LocalBranch => colors.diff_added_foreground,
                CommitRefKind::Tag => colors.text_primary,
                CommitRefKind::RemoteBranch => colors.text_secondary,
            };
            let extra = commit.refs.len() - 1;
            line.child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .max_w(px((width * 0.36).min(160.)))
                    .rounded_full()
                    .px(px(Spacing::XS))
                    .gap(px(Spacing::XS))
                    .bg(colors.surface_elevated)
                    .text_color(color)
                    .text_size(px(theme.typography.caption))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(label.name.clone()),
                    )
                    .when(extra > 0, |pill| {
                        pill.child(div().flex_shrink_0().child(format!("+{extra}")))
                    }),
            )
        })
}
