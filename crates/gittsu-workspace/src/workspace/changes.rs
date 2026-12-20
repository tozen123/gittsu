//! Changes list, staging controls and commit panel.
use super::*;

impl WorkspaceView {
    pub(super) fn render_changes_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new("Loading changes", "Inspecting repository status…", theme)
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

        let count = self.state.visible_file_count();
        let list = uniform_list(
            "changed-files-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let selected_path = this.state.selected_file();
                let theme = this.theme;
                let can_stage = this.mutation_blocker().is_none();

                range
                    .filter_map(|ix| {
                        let change = this.state.visible_file(ix)?;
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

        let empty = (count == 0).then(|| {
            EmptyState::new(
                "No matching files",
                "No changed file path contains the filter text. Press Escape in the filter to clear it.",
                theme,
            )
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_list_filter(SidebarTab::Changes, cx))
            .child(self.render_changes_header(snapshot, cx))
            .children(empty)
            .when(count > 0, |pane| pane.child(list))
            .into_any_element()
    }

    fn next_conflict(&mut self, cx: &mut Context<Self>) {
        let count = self.state.visible_file_count();
        let start = self.state.selected_file_row().map_or(0, |row| row + 1);
        let target = (start..count).chain(0..start).find_map(|row| {
            self.state
                .visible_file(row)
                .filter(|change| change.is_conflicted())
                .map(|change| (row, change.path.clone()))
        });
        if let Some((row, path)) = target {
            self.select_file(&path, cx);
            self.files_scroll_handle
                .scroll_to_item(row, gpui::ScrollStrategy::Center);
        }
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
        let visible = self.state.visible_file_count();
        let filtered = self.state.file_filter().is_some();
        let counts = self.state.visible_counts();
        let fully_staged = counts.fully_staged;
        let any_staged = counts.staged > 0;
        let state = match CheckState::from_counts(fully_staged, visible) {
            CheckState::Unchecked if any_staged => CheckState::Indeterminate,
            state => state,
        };
        let blocked = self.mutation_blocker().is_some() || counts.conflicts > 0;
        let has_unstaged = fully_staged < visible;
        let scope = if filtered { "shown" } else { "all" };
        let label = if filtered {
            format!("{visible} of {total} files shown")
        } else {
            format!("{total} changed file{}", if total == 1 { "" } else { "s" })
        };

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
                        format!("Unstage {scope} changes")
                    } else {
                        format!("Stage {scope} changes")
                    },
                    theme,
                )
                .disabled(blocked || visible == 0)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_all_staged(cx);
                })),
            )
            .child(
                div()
                    .debug_selector(|| "changes-count".to_owned())
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(theme.typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(label),
            )
            .when(counts.conflicts > 0, |header| {
                header.child(
                    IconButton::new(
                        "next-conflict",
                        Icon::CircleAlert,
                        "Select next conflict",
                        theme,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.next_conflict(cx))),
                )
            })
            .when(counts.conflicts == 0, |header| {
                header.child(
                    IconButton::new(
                        "changes-discard-all",
                        Icon::Trash2,
                        if filtered {
                            "Discard working-tree changes in shown files…"
                        } else {
                            "Discard all working-tree changes…"
                        },
                        theme,
                    )
                    .disabled(blocked || !has_unstaged)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.discard_visible(cx);
                    })),
                )
            })
    }

    pub(super) fn render_commit_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let branch_name = self
            .state
            .snapshot()
            .map_or_else(|| "branch".to_owned(), |snap| snap.branch.display_name());
        let blocker = self.commit_blocker(cx);
        let committing = self.running_operation_kind() == Some(OperationKind::Commit);
        let label = if committing {
            "Committing…".to_owned()
        } else {
            format!("Commit to {branch_name}")
        };

        let button = Button::new("commit-submit", label, theme)
            .variant(ButtonVariant::Primary)
            .leading_icon(Icon::GitCommit)
            .full_width()
            .blocked_by(blocker)
            .on_click(cx.listener(|this, _, _, cx| {
                this.commit(cx);
            }));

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
                        Some(_) if committing => {
                            SharedString::from("Waiting for Git to finish the commit.")
                        }
                        Some(reason) => SharedString::from(reason),
                        _ => SharedString::from("Ctrl+Enter commits the staged changes."),
                    }),
            )
    }
}

/// One row of the changes list: staging checkbox, path, and per-side status badges.
fn render_change_row(
    ix: usize,
    change: &FileChange,
    is_selected: bool,
    can_stage: bool,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> FileRow {
    let path_for_click = change.path.clone();
    let path_for_check = change.path.clone();
    let change_for_menu = change.clone();
    let check_state = match (change.has_staged(), change.has_unstaged()) {
        (true, false) => CheckState::Checked,
        (true, true) => CheckState::Indeterminate,
        _ => CheckState::Unchecked,
    };
    let check_label = if check_state == CheckState::Checked {
        format!("Unstage {}", change.display_path())
    } else {
        format!("Stage {}", change.display_path())
    };

    let mut row = FileRow::new(
        ("file-row", ix),
        change.file_name_display(),
        change.parent_dir_display().map(Into::into),
        is_selected,
        *theme,
    )
    .checkbox(
        Checkbox::new(
            SharedString::from(format!("file-check-{ix}")),
            check_state,
            check_label,
            *theme,
        )
        .disabled(!can_stage || change.is_conflicted())
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_file_staged(&path_for_check, cx);
        })),
    )
    .on_click(cx.listener(move |view, _, window, cx| {
        window.focus(&view.focus_handle, cx);
        view.select_file(&path_for_click, cx);
    }))
    .on_secondary_mouse_down(cx.listener(
        move |view, event: &gpui::MouseDownEvent, window, cx| {
            cx.stop_propagation();
            window.focus(&view.focus_handle, cx);
            view.open_change_context_menu(change_for_menu.clone(), event.position, cx);
        },
    ));

    if change.is_conflicted() {
        return row.unstaged_badge(Icon::CircleAlert, StatusTone::Danger);
    }
    if let Some(staged) = change.staged {
        let (icon, tone) = file_badge(staged);
        row = row.staged_badge(icon, tone);
    }
    if let Some(unstaged) = change.unstaged {
        let (icon, tone) = file_badge(unstaged);
        row = row.unstaged_badge(icon, tone);
    }
    row
}

pub(super) const fn file_badge(status: FileStatus) -> (Icon, StatusTone) {
    match status {
        FileStatus::Added | FileStatus::Untracked => (Icon::Plus, StatusTone::Success),
        FileStatus::Modified => (Icon::Dot, StatusTone::Warning),
        FileStatus::Deleted => (Icon::Minus, StatusTone::Danger),
        FileStatus::Conflicted => (Icon::CircleAlert, StatusTone::Danger),
        FileStatus::Renamed => (Icon::ArrowRight, StatusTone::Accent),
    }
}
