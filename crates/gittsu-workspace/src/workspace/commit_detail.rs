//! Read-only commit inspector. Selection indexes the immutable first-parent file list.
use super::*;
use gittsu_core::model::format_display_path;

fn line_counts(diff: &FileDiff, theme: &Theme) -> Div {
    let row = div()
        .flex()
        .flex_shrink_0()
        .gap(px(Spacing::SM))
        .text_size(px(theme.typography.secondary));
    match diff {
        FileDiff::Unified {
            additions,
            deletions,
            ..
        } => row
            .child(
                div()
                    .text_color(theme.colors.diff_added_foreground)
                    .child(format!("+{additions}")),
            )
            .child(
                div()
                    .text_color(theme.colors.diff_removed_foreground)
                    .child(format!("-{deletions}")),
            ),
        _ => row,
    }
}

impl WorkspaceView {
    fn select_commit_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(detail) = self.active_commit_detail() else {
            return;
        };
        if index == self.commit_file || index >= detail.changed_files.len() {
            return;
        }
        let diff = detail.file_preview(index).clone();
        self.commit_file = index;
        self.diff_generation = self.diff_generation.wrapping_add(1);
        self.set_cached_diff(&diff, cx);
        cx.notify();
    }

    fn file_menu(
        &mut self,
        index: usize,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .active_commit_detail()
            .and_then(|d| d.changed_files.get(index))
            .cloned()
        else {
            return;
        };
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        self.select_commit_file(index, cx);
        self.open_commit_file_menu(path, event.position, cx);
    }

    fn commit_metadata(
        &self,
        commit: &CommitSummary,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme;
        let colors = theme.colors;
        let id = commit.id.clone();
        let parents = commit
            .parents
            .iter()
            .take(4)
            .map(|p| p.chars().take(7).collect::<String>())
            .collect::<Vec<_>>()
            .join("  ");
        div()
            .id("commit-metadata")
            .debug_selector(|| "commit-metadata".into())
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    let Some(commit) = view.state.selected_commit_summary().cloned() else {
                        return;
                    };
                    let is_head = view
                        .state
                        .snapshot()
                        .and_then(|s| s.history.commits().first())
                        .is_some_and(|head| head.id == commit.id)
                        || commit
                            .refs
                            .iter()
                            .any(|r| r.kind == gittsu_core::CommitRefKind::Head);
                    cx.stop_propagation();
                    window.focus(&view.focus_handle, cx);
                    view.open_commit_context_menu(commit, is_head, event.position, cx);
                }),
            )
            .max_h(px(144.))
            .overflow_y_scroll()
            .flex_shrink_0()
            .px(px(Spacing::LG))
            .py(px(Spacing::SM))
            .bg(colors.surface_elevated)
            .text_size(px(theme.typography.secondary))
            .text_color(colors.text_secondary)
            .child(
                div()
                    .text_color(colors.text_primary)
                    .text_size(px(theme.typography.app_title))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(commit.summary.clone()),
            )
            .when_some(commit.body.clone(), |el, body| {
                el.child(div().mt(px(Spacing::XS)).child(body))
            })
            .child(
                div()
                    .mt(px(Spacing::SM))
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .child(div().text_color(colors.text_muted).child("Author"))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.text_primary)
                            .child(format!("{} <{}>", commit.author_name, commit.author_email)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(commit.timestamp_display.clone()),
                    ),
            )
            .child(
                div()
                    .mt(px(Spacing::XS))
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .child(div().text_color(colors.text_muted).child("Commit"))
                    .child(
                        div()
                            .text_color(colors.accent_text)
                            .child(commit.short_id.clone()),
                    )
                    .child(
                        Button::new("copy-commit-id", "Copy SHA", theme)
                            .compact()
                            .variant(ButtonVariant::Subtle)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.clone()));
                            }),
                    )
                    .when(!parents.is_empty(), |el| {
                        el.child(div().text_color(colors.text_muted).child("Parents"))
                            .child(div().min_w_0().truncate().child(parents))
                    })
                    .when(commit.parents.len() > 4, |el| {
                        el.child(format!("+{}", commit.parents.len() - 4))
                    }),
            )
    }

    fn commit_files(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .debug_selector(|| "commit-files".to_owned())
            .w(gpui::relative(0.28))
            .min_w(px(132.))
            .max_w(px(320.))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .border_r_1()
            .border_color(self.theme.colors.border)
            .child(
                uniform_list(
                    "commit-file-list",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let Some(detail) = this.active_commit_detail() else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|ix| {
                                let path = detail.changed_files.get(ix)?;
                                let name = path.file_name().map_or_else(
                                    || format_display_path(path),
                                    |s| format_display_path(Path::new(s)),
                                );
                                let parent = path
                                    .parent()
                                    .filter(|p| !p.as_os_str().is_empty())
                                    .map(|p| format_display_path(p).into());
                                let mut row = FileRow::new(
                                    ("commit-file", ix),
                                    name,
                                    parent,
                                    ix == this.commit_file,
                                    this.theme,
                                )
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.select_commit_file(ix, cx);
                                }))
                                .on_secondary_mouse_down(cx.listener(
                                    move |view, event, window, cx| {
                                        view.file_menu(ix, event, window, cx);
                                    },
                                ));
                                if let Some(status) = detail.statuses.get(ix) {
                                    let (icon, tone) = changes::file_badge(*status);
                                    row = row.unstaged_badge(icon, tone);
                                }
                                Some(
                                    div()
                                        .w_full()
                                        .debug_selector(move || format!("commit-file-{ix}"))
                                        .child(row),
                                )
                            })
                            .collect()
                    }),
                )
                .size_full(),
            )
    }

    fn commit_file_header(
        &self,
        path: String,
        diff: &FileDiff,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(Spacing::SM))
            .h(px(36.))
            .px(px(Spacing::SM))
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(
                div()
                    .id("commit-file-path")
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|view, event, window, cx| {
                            view.file_menu(view.commit_file, event, window, cx);
                        }),
                    )
                    .aria_label(path.clone())
                    .debug_selector(|| "commit-file-path".to_owned())
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(theme.typography.secondary))
                    .child(path),
            )
            .child(line_counts(diff, &theme))
            .child(
                div()
                    .w(px(144.))
                    .flex_shrink_0()
                    .child(self.render_diff_view_toggle("commit-diff-view", cx)),
            )
    }

    pub(super) fn render_commit_detail_pane(
        &self,
        commit: &CommitSummary,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let detail = self.active_commit_detail();
        let files = detail.map_or(commit.changed_files.as_ref(), |d| d.changed_files.as_ref());
        let total = detail.map_or(&commit.diff, |d| &d.diff);
        let diff = detail.map_or(total, |d| d.file_preview(self.commit_file));
        let partial = detail.is_some_and(|d| {
            d.previews.len() < files.len()
                || d.previews
                    .iter()
                    .any(|p| !matches!(p, FileDiff::Unified { .. }))
        });
        let title = if self.diff_loading {
            "Loading files…".to_owned()
        } else if self.diff_error.is_some() {
            "Files unavailable".to_owned()
        } else {
            format!(
                "{} changed file{}",
                files.len(),
                if files.len() == 1 { "" } else { "s" }
            )
        };
        let path = files
            .get(self.commit_file)
            .map_or_else(|| "Changes".to_owned(), |p| format_display_path(p));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.surface)
            .child(self.commit_metadata(commit, cx))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .px(px(Spacing::MD))
                    .h(px(30.))
                    .border_y_1()
                    .border_color(colors.border)
                    .text_size(px(theme.typography.secondary))
                    .child(title)
                    .child(line_counts(total, &theme))
                    .when(partial, |el| {
                        el.child(
                            div()
                                .text_color(colors.text_secondary)
                                .child("Partial preview"),
                        )
                    })
                    .when(commit.is_merge(), |el| {
                        el.child(div().text_color(colors.text_muted).child("First parent"))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(detail.is_some() && !files.is_empty(), |el| {
                        el.child(self.commit_files(files.len(), cx))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(self.commit_file_header(path, diff, cx))
                            .child(
                                div()
                                    .id(("commit-preview", self.commit_file))
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(self.render_diff_body(diff, cx)),
                            ),
                    ),
            )
    }
}
