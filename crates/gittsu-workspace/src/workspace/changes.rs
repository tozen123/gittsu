//! Changes list, staging controls and commit panel.
use super::*;

impl WorkspaceView {
    pub(super) fn render_changes_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;

        if self.state.load_state().is_loading() && self.state.snapshot().is_none() {
            return LoadingState::new(
                "Loading changes",
                "Inspecting repository statusÃ¢â‚¬Â¦",
                theme,
            )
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
                    "Discard all working-tree changesÃ¢â‚¬Â¦",
                    theme,
                )
                .disabled(blocked || !has_unstaged)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.request_discard(None, cx);
                })),
            )
    }

    pub(super) fn render_commit_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            "CommittingÃ¢â‚¬Â¦".to_owned()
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
        .disabled(!can_stage)
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_file_staged(&path_for_check, cx);
        })),
    )
    .on_click(cx.listener(move |view, _, window, cx| {
        window.focus(&view.focus_handle, cx);
        view.select_file(&path_for_click, cx);
    }));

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
