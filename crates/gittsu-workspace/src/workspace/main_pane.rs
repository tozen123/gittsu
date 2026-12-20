use super::*;
use crate::diff_viewer::LineDecor;

impl WorkspaceView {
    const fn load_message(&self) -> &'static str {
        use gittsu_core::LoadPhase;
        match self.load_phase {
            LoadPhase::Opening => "Opening the local checkout...",
            LoadPhase::Watching => "Starting filesystem monitoring...",
            LoadPhase::Index => "Reading staged files...",
            LoadPhase::Branch => "Checking branch and tracking information...",
            LoadPhase::Status => "Scanning the working tree for changes...",
            LoadPhase::Verifying => "Verifying the branch and index...",
            LoadPhase::History => "Loading recent commits and references...",
        }
    }

    pub(super) fn render_main_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            let message = self.load_message();
            return LoadingState::new("Inspecting repository", message, theme).into_any_element();
        }

        if let Some(error) = self.state.load_state().error() {
            let mut panel = ErrorState::new(error.user_title(), error.user_message(), theme)
                .technical_detail(
                    error.technical_detail().map(Into::into),
                    self.show_error_details,
                    cx.listener(|this, _, _, cx| {
                        this.show_error_details = !this.show_error_details;
                        cx.notify();
                    }),
                )
                .on_retry(cx.listener(|this, _, _, cx| {
                    this.refresh(cx);
                }));

            if self.services.pick_folder.is_some() {
                panel = panel.secondary_action(
                    "Open Another Folder…",
                    cx.listener(|this, _, _, cx| {
                        this.open_repository_dialog(cx);
                    }),
                );
            } else if let Some(fallback_repo) = self
                .repositories
                .iter()
                .find(|repo| Some(&repo.id) != self.active_repo_id.as_ref())
                .cloned()
            {
                let fallback_id = fallback_repo.id.clone();
                let fallback_label = format!("Switch to {}", fallback_repo.name);
                panel = panel.secondary_action(
                    fallback_label,
                    cx.listener(move |this, _, _, cx| {
                        this.select_repository(fallback_id.clone(), cx);
                    }),
                );
            }

            return panel.into_any_element();
        }

        let Some(snapshot) = self.state.snapshot() else {
            return self.render_welcome_empty_state(cx).into_any_element();
        };

        match self.state.active_tab() {
            SidebarTab::Changes => {
                if snapshot.is_clean() {
                    return EmptyState::new(
                        "No local changes",
                        "This working tree is clean. Modify files or switch to History to inspect commits.",
                        theme,
                    )
                    .detail(format!(
                        "{} · {}",
                        snapshot.summary.name,
                        snapshot.branch.display_name()
                    ))
                    .into_any_element();
                }

                let Some(change) = self.state.selected_file_change() else {
                    return EmptyState::new(
                        "No file selected",
                        "Choose a changed file from the sidebar or press Up / Down to inspect its diff.",
                        theme,
                    )
                    .into_any_element();
                };

                if change.is_conflicted() {
                    return self.render_conflict(change, cx).into_any_element();
                }
                self.render_file_diff_pane(change, cx).into_any_element()
            }
            SidebarTab::History => match &snapshot.history {
                CommitHistory::Loading => LoadingState::new(
                    "Loading history",
                    "Reading recent commits and references...",
                    theme,
                )
                .into_any_element(),
                CommitHistory::Unavailable { reason } => {
                    EmptyState::new("Repository history unavailable", reason.clone(), theme)
                        .into_any_element()
                }
                CommitHistory::Available(_) | CommitHistory::Partial { .. } => {
                    let Some(commit) = self.state.selected_commit_summary() else {
                        return EmptyState::new(
                            "No commit selected",
                            "Select a commit in the History sidebar to inspect its metadata and diff.",
                            theme,
                        )
                        .into_any_element();
                    };

                    self.render_commit_detail_pane(commit, cx)
                        .into_any_element()
                }
            },
        }
    }

    fn render_welcome_empty_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(Spacing::XXL))
            .gap(px(Spacing::MD))
            .child(GittsuMark::new().size(72.0))
            .child(
                div()
                    .text_size(px(typography.app_title))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child("Open a Git repository"),
            )
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child("Choose a local repository folder to inspect branches, changed files, unified diffs, and commit history."),
            )
            .child(
                Button::new("welcome-open-repo", "Open Repository… (Ctrl+O)", theme)
                    .variant(ButtonVariant::Primary)
                    .disabled(self.services.pick_folder.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_repository_dialog(cx);
                    })),
            )
    }

    fn render_file_diff_pane(
        &self,
        change: &FileChange,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        let path_heading = match &change.previous_path {
            Some(prev) => format!(
                "{} to {}",
                gittsu_core::model::format_display_path(prev),
                change.display_path()
            ),
            None => change.display_path(),
        };

        let resolved_diff = self.active_file_diff().unwrap_or(&change.diff);
        let stats = match resolved_diff {
            FileDiff::Unified {
                additions,
                deletions,
                ..
            } => Some((*additions, *deletions)),
            _ => None,
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::MD))
                    .px(px(Spacing::LG))
                    .py(px(Spacing::SM))
                    .bg(colors.surface_elevated)
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(Spacing::XS))
                            .child(
                                div()
                                    .text_size(px(typography.section_heading))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors.text_primary)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .id("change-path")
                                    .aria_label(path_heading.clone())
                                    .child(path_heading),
                            )
                            .child(
                                div()
                                    .text_size(px(typography.caption))
                                    .text_color(colors.text_secondary)
                                    .child(change.status_summary()),
                            ),
                    )
                    .when_some(stats, |this, (additions, deletions)| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(Spacing::SM))
                                .flex_shrink_0()
                                .text_size(px(typography.secondary))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(
                                    div()
                                        .text_color(colors.diff_added_foreground)
                                        .child(format!("+{additions}")),
                                )
                                .child(
                                    div()
                                        .text_color(colors.diff_removed_foreground)
                                        .child(format!("-{deletions}")),
                                ),
                        )
                    }),
            )
            .child(self.render_file_actions(change, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.render_diff_body(resolved_diff, cx)),
            )
    }

    /// Diff side toggle plus stage / unstage / discard actions for the selected file.
    fn render_file_actions(&self, change: &FileChange, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let side = self.diff_side;
        let blocked = self.mutation_blocker().is_some();
        let both_sides = change.has_staged() && change.has_unstaged();

        let side_control = if both_sides {
            SegmentedControl::new(
                "diff-side",
                vec![
                    SegmentItem::new(
                        "diff-side-unstaged",
                        DiffSide::Unstaged.label(),
                        side == DiffSide::Unstaged,
                        cx.listener(|this, _, _, cx| this.set_diff_side(DiffSide::Unstaged, cx)),
                    ),
                    SegmentItem::new(
                        "diff-side-staged",
                        DiffSide::Staged.label(),
                        side == DiffSide::Staged,
                        cx.listener(|this, _, _, cx| this.set_diff_side(DiffSide::Staged, cx)),
                    ),
                ],
                theme,
            )
            .into_any_element()
        } else {
            div()
                .text_size(px(theme.typography.caption))
                .text_color(colors.text_secondary)
                .child(format!("{} changes", side.label()))
                .into_any_element()
        };

        let paths = {
            let mut paths = vec![change.path.clone()];
            paths.extend(change.previous_path.clone());
            paths
        };
        let side_button = match side {
            DiffSide::Unstaged => {
                let paths = paths.clone();
                Button::new("diff-stage-file", "Stage File", theme)
                    .leading_icon(Icon::Plus)
                    .disabled(blocked)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stage_paths(paths.clone(), cx);
                    }))
            }
            DiffSide::Staged => Button::new("diff-unstage-file", "Unstage File", theme)
                .leading_icon(Icon::Minus)
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unstage_paths(paths.clone(), cx);
                })),
        };
        let discard_path = change.path.clone();

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::SM))
            .px(px(Spacing::LG))
            .py(px(Spacing::XS))
            .bg(colors.surface_elevated)
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(side_control)
            .child(self.render_diff_view_toggle("file-diff-view", cx))
            .child(div().flex_1())
            .child(side_button)
            .when(change.has_unstaged(), |this| {
                this.child(
                    Button::new("diff-discard-file", "Discard…", theme)
                        .leading_icon(Icon::Undo2)
                        .disabled(blocked)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.request_discard(Some(std::slice::from_ref(&discard_path)), cx);
                        })),
                )
            })
    }

    /// Segmented control switching between Unified and Split diff layouts.
    pub(super) fn render_diff_view_toggle(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> SegmentedControl {
        let mode = self.diff_view_mode;
        SegmentedControl::new(
            id,
            vec![
                SegmentItem::new(
                    SharedString::from(format!("{id}-unified")),
                    DiffViewMode::Unified.label(),
                    mode == DiffViewMode::Unified,
                    cx.listener(|this, _, _, cx| {
                        this.set_diff_view_mode(DiffViewMode::Unified, cx);
                    }),
                ),
                SegmentItem::new(
                    SharedString::from(format!("{id}-split")),
                    DiffViewMode::Split.label(),
                    mode == DiffViewMode::Split,
                    cx.listener(|this, _, _, cx| {
                        this.set_diff_view_mode(DiffViewMode::Split, cx);
                    }),
                ),
            ],
            self.theme,
        )
    }

    /// Virtualized unified diff rows, with per-hunk stage / unstage buttons on the Changes tab.
    fn render_unified_diff(&self, row_count: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .id("diff-scroll-container")
            .track_focus(&self.diff_focus_handle)
            .size_full()
            .overflow_x_scroll()
            .child(
                uniform_list(
                    "unified-diff-list",
                    row_count,
                    cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                        let theme = this.theme;
                        let hunk_action = (this.state.active_tab() == SidebarTab::Changes)
                            .then(|| this.hunk_action_label())
                            .flatten();
                        range
                            .filter_map(|ix| {
                                let row = this.cached_diff_rows.get(ix)?;
                                let position = this.cached_diff_rows.line_position(ix);
                                let tokens = match &row {
                                    DiffRow::Line { content, .. } => this
                                        .syntax
                                        .index()
                                        .map(|index| line_tokens(index, position, content)),
                                    DiffRow::HunkHeader { .. } => None,
                                };
                                let marks = this.line_marks(position);
                                let decor = LineDecor {
                                    tokens: tokens.as_deref(),
                                    marks: &marks,
                                };
                                let element = render_diff_row(ix, &row, &theme, decor);
                                Some(match (&row, hunk_action) {
                                    (DiffRow::HunkHeader { hunk_index, .. }, Some(label)) => {
                                        let hunk_index = *hunk_index;
                                        element.child(div().flex_1()).child(
                                            Button::new(
                                                SharedString::from(format!(
                                                    "hunk-action-{hunk_index}"
                                                )),
                                                label,
                                                theme,
                                            )
                                            .compact()
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.apply_hunk(hunk_index, cx);
                                                }),
                                            ),
                                        )
                                    }
                                    _ => element,
                                })
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.diff_scroll_handle)
                .size_full(),
            )
            .into_any_element()
    }

    /// Virtualized split (side-by-side) diff rows, with per-hunk stage / unstage buttons on Changes.
    fn render_split_diff(&self, row_count: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .id("split-diff-scroll-container")
            .track_focus(&self.diff_focus_handle)
            .size_full()
            .child(
                uniform_list(
                    "split-diff-list",
                    row_count,
                    cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                        let theme = this.theme;
                        let hunk_action = (this.state.active_tab() == SidebarTab::Changes)
                            .then(|| this.hunk_action_label())
                            .flatten();
                        range
                            .filter_map(|ix| {
                                let rows = this.split.rows()?;
                                let row = rows.get(ix)?;
                                let (left_at, right_at) = rows.line_positions(ix);
                                let tokens = match &row {
                                    SplitDiffRow::Pair { left, right } => {
                                        this.syntax.index().map(|index| {
                                            (
                                                left.as_ref().map_or_else(Vec::new, |cell| {
                                                    line_tokens(index, left_at, &cell.content)
                                                }),
                                                right.as_ref().map_or_else(Vec::new, |cell| {
                                                    line_tokens(index, right_at, &cell.content)
                                                }),
                                            )
                                        })
                                    }
                                    SplitDiffRow::HunkHeader { .. } => None,
                                };
                                let marks = (this.line_marks(left_at), this.line_marks(right_at));
                                let left = LineDecor {
                                    tokens: tokens.as_ref().map(|(left, _)| left.as_slice()),
                                    marks: &marks.0,
                                };
                                let right = LineDecor {
                                    tokens: tokens.as_ref().map(|(_, right)| right.as_slice()),
                                    marks: &marks.1,
                                };
                                let element =
                                    render_split_diff_row(ix, &row, &theme, (left, right));
                                Some(match (&row, hunk_action) {
                                    (SplitDiffRow::HunkHeader { hunk_index, .. }, Some(label)) => {
                                        let hunk_index = *hunk_index;
                                        element.child(div().flex_1()).child(
                                            Button::new(
                                                SharedString::from(format!(
                                                    "split-hunk-action-{hunk_index}"
                                                )),
                                                label,
                                                theme,
                                            )
                                            .compact()
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.apply_hunk(hunk_index, cx);
                                                }),
                                            ),
                                        )
                                    }
                                    _ => element,
                                })
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.diff_scroll_handle)
                .size_full(),
            )
            .into_any_element()
    }

    pub(super) fn render_diff_body(
        &self,
        diff: &FileDiff,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;

        if self.diff_loading {
            return LoadingState::new(
                "Computing diff",
                "Generating unified diff on a background worker…",
                theme,
            )
            .into_any_element();
        }

        if let Some(error) = &self.diff_error {
            return ErrorState::new(error.user_title(), error.user_message(), theme)
                .on_retry(cx.listener(|this, _, _, cx| {
                    this.sync_selected_diff(cx);
                    cx.notify();
                }))
                .into_any_element();
        }

        match diff {
            FileDiff::Pending => {
                LoadingState::new("Loading diff", "Preparing unified diff preview…", theme)
                    .into_any_element()
            }
            FileDiff::Unified { .. } => {
                let row_count = match self.diff_view_mode {
                    DiffViewMode::Unified => self.cached_diff_rows.len(),
                    DiffViewMode::Split => match self.split.rows() {
                        Some(rows) => rows.len(),
                        None if self.cached_diff_rows.is_empty() => 0,
                        None => {
                            return LoadingState::new(
                                "Preparing split diff",
                                "Pairing changed lines…",
                                theme,
                            )
                            .into_any_element();
                        }
                    },
                };
                if row_count == 0 {
                    return EmptyState::new(
                        "Empty diff",
                        "No textual line changes were recorded for this entry.",
                        theme,
                    )
                    .into_any_element();
                }

                let rows = match self.diff_view_mode {
                    DiffViewMode::Unified => self.render_unified_diff(row_count, cx),
                    DiffViewMode::Split => self.render_split_diff(row_count, cx),
                };
                if !self.find.open {
                    return rows;
                }
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_find_bar(cx))
                    .child(div().flex_1().min_h_0().child(rows))
                    .into_any_element()
            }
            FileDiff::Binary { size_bytes } => {
                let detail = size_bytes.map_or_else(
                    || "Binary contents cannot be displayed as line-based text.".to_owned(),
                    |size| format!("Binary file ({})", format_byte_size(size)),
                );
                EmptyState::new("Binary file changed", detail, theme).into_any_element()
            }
            FileDiff::TooLarge {
                size_bytes,
                limit_bytes,
            } => EmptyState::new(
                "Diff too large to preview",
                format!(
                    "This file is {}, exceeding the {} inline diff preview limit.",
                    format_byte_size(*size_bytes),
                    format_byte_size(*limit_bytes)
                ),
                theme,
            )
            .detail("Large files are guarded automatically to keep scrolling responsive.")
            .into_any_element(),
            FileDiff::Unavailable { reason } => {
                EmptyState::new("Diff preview unavailable", reason.clone(), theme)
                    .into_any_element()
            }
        }
    }
}

/// Syntax tokens for one visible diff line. Only visible rows are lexed.
pub(super) fn line_tokens(
    index: &SyntaxIndex,
    position: Option<(usize, usize)>,
    text: &str,
) -> Vec<Token> {
    position.map_or_else(Vec::new, |(hunk, line)| index.highlight(hunk, line, text))
}
