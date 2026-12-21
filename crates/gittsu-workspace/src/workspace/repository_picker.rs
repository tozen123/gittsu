//! Header repository switcher. Keep filtering and grouping out of row rendering.
use super::*;
use gittsu_ui::{TextInputEvent, motion};
use gpui::{AnimationExt, Focusable, ScrollStrategy};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct RepositoryPicker {
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    add_open: bool,
}

enum Row {
    Heading(SharedString),
    Repository {
        index: usize,
        id: RepositoryId,
        name: SharedString,
        label: SharedString,
        remote: bool,
    },
}

impl WorkspaceView {
    pub(super) fn focus_repository_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.inputs.repository_filter.read(cx).focus_handle(cx), cx);
    }

    pub(super) fn reset_repository_picker(&mut self, cx: &mut Context<Self>) {
        self.picker.add_open = false;
        self.inputs
            .repository_filter
            .update(cx, |input, cx| input.set_text("", cx));
        self.update_repository_rows(cx);
    }

    pub(super) fn on_repository_filter(&mut self, event: TextInputEvent, cx: &mut Context<Self>) {
        if !self.is_menu_open(OpenMenu::Repository) {
            return;
        }
        match event {
            TextInputEvent::Changed => {
                self.picker.add_open = false;
                self.update_repository_rows(cx);
                cx.notify();
            }
            TextInputEvent::Submit => {
                if let Some(Row::Repository { id, .. }) = self.picker.rows.get(1) {
                    self.select_repository(id.clone(), cx);
                }
            }
        }
    }

    pub(super) fn update_repository_rows(&mut self, cx: &mut Context<Self>) {
        if !self.is_menu_open(OpenMenu::Repository) {
            return;
        }
        let query = self
            .inputs
            .repository_filter
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let mut groups = BTreeMap::<(u8, String), Vec<Row>>::new();
        for (index, repo) in self.repositories.iter().enumerate() {
            let slug = self.github.repo_slugs.get(&repo.id);
            let full = slug.map_or(repo.name.as_str(), |slug| slug.as_ref());
            let path = gittsu_core::model::format_display_path(&repo.path);
            if !query.is_empty()
                && ![full, &repo.name, &path]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            let (group, name) = if index < 3 {
                ((0, "Recent".to_owned()), full)
            } else if let Some((owner, name)) = slug.and_then(|slug| slug.split_once('/')) {
                ((1, owner.to_owned()), name)
            } else {
                ((2, "Local".to_owned()), full)
            };
            groups.entry(group).or_default().push(Row::Repository {
                index,
                id: repo.id.clone(),
                name: name.to_owned().into(),
                label: format!("{full}, {path}").into(),
                remote: slug.is_some(),
            });
        }
        self.picker.rows.clear();
        for ((_, heading), rows) in groups {
            self.picker.rows.push(Row::Heading(heading.into()));
            self.picker.rows.extend(rows);
        }
        self.picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub(super) fn render_repo_dropdown(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.theme.colors;
        let count = self.picker.rows.len();
        let height = f32::from(window.viewport_size().height)
            - ControlMetrics::TOOLBAR_HEIGHT
            - ControlMetrics::STATUS_BAR_HEIGHT;
        let controls = if self.picker.add_open { 3.0 } else { 1.0 };
        let available = height - controls * ControlMetrics::CONTROL_HEIGHT - Spacing::XL;
        let rows = f32::from(u16::try_from(count.max(1)).unwrap_or(u16::MAX));
        div()
            .id("repo-selector-popover")
            .occlude()
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .left_0()
            .w(px(self.sidebar_width))
            .bg(colors.surface)
            .border_r_1()
            .border_b_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .p(px(Spacing::SM))
                    .child(Icon::Search.element(14., colors.text_secondary))
                    .child(
                        div()
                            .debug_selector(|| "repo-menu-filter".into())
                            .flex_1()
                            .min_w_0()
                            .child(self.inputs.repository_filter.clone()),
                    )
                    .child(
                        Button::new("repo-menu-add", "Add", self.theme)
                            .leading_icon(Icon::ChevronDown)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.picker.add_open = !view.picker.add_open;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.picker.add_open, |el| {
                el.child(self.repository_add_actions(cx))
            })
            .child(
                div()
                    .id("repo-menu-list")
                    .debug_selector(|| "repo-menu-list".into())
                    .h(px(
                        (rows * ControlMetrics::CONTROL_HEIGHT).min(available.max(0.))
                    ))
                    .overflow_hidden()
                    .when(count == 0, |el| {
                        el.child(
                            div()
                                .px(px(Spacing::MD))
                                .debug_selector(|| "repo-menu-empty".into())
                                .text_size(px(self.theme.typography.secondary))
                                .text_color(colors.text_secondary)
                                .child("No matching repositories"),
                        )
                    })
                    .when(count > 0, |el| {
                        el.child(
                            uniform_list(
                                "repository-rows",
                                count,
                                cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                                    range
                                        .filter_map(|ix| {
                                            view.picker
                                                .rows
                                                .get(ix)
                                                .map(|row| view.repository_row(row, cx))
                                        })
                                        .collect()
                                }),
                            )
                            .track_scroll(&self.picker.scroll)
                            .size_full(),
                        )
                    }),
            )
            .with_animation("recent-entry", motion::reveal(motion::SNAPPY), |el, t| {
                el.opacity(0.94 + 0.06 * t)
            })
    }

    fn repository_add_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .px(px(Spacing::XS))
            .border_b_1()
            .border_color(self.theme.colors.border_subtle)
            .child(
                Button::new(
                    "repo-menu-open-folder",
                    "Open Local Repository…",
                    self.theme,
                )
                .leading_icon(Icon::FolderOpen)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .disabled(self.services.pick_folder.is_none())
                .on_click(cx.listener(|view, _, window, cx| {
                    window.focus(&view.repo_selector_focus_handle, cx);
                    view.open_repository_dialog(cx);
                })),
            )
            .child(
                Button::new("repo-menu-clone", "Clone Repository…", self.theme)
                    .leading_icon(Icon::Download)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .disabled(self.mutation_blocker().is_some())
                    .on_click(cx.listener(|view, _, window, cx| {
                        window.focus(&view.repo_selector_focus_handle, cx);
                        view.open_clone_dialog(window, cx);
                    })),
            )
    }

    fn repository_row(&self, row: &Row, cx: &mut Context<Self>) -> gpui::AnyElement {
        let colors = self.theme.colors;
        let base = div()
            .w_full()
            .h(px(ControlMetrics::CONTROL_HEIGHT))
            .flex()
            .items_center()
            .px(px(Spacing::SM))
            .gap(px(Spacing::SM))
            .text_size(px(self.theme.typography.secondary));
        match row {
            Row::Heading(title) => base
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors.text_secondary)
                .child(div().truncate().child(title.clone()))
                .into_any_element(),
            Row::Repository {
                index,
                id,
                name,
                label,
                remote,
            } => {
                let index = *index;
                let id = id.clone();
                let active = self.active_repo_id.as_ref() == Some(&id);
                let icon = if *remote {
                    Icon::GitBranch
                } else {
                    Icon::Monitor
                };
                let row = base
                    .id(("repo-menu-item", index))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .debug_selector(move || format!("repo-menu-item-{index}"))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        window.focus(&view.repo_selector_focus_handle, cx);
                        view.select_repository(id.clone(), cx);
                    }))
                    .child(icon.element(14., colors.text_primary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.text_primary)
                            .debug_selector(move || format!("repo-menu-name-{index}"))
                            .child(name.clone()),
                    )
                    .when(active, |el| {
                        let status = self.state.snapshot().and_then(|snap| {
                            match snap.branch.sync_action() {
                                SyncAction::Push { .. } => Some(Icon::ArrowUp),
                                SyncAction::Pull { .. } => Some(Icon::ArrowDown),
                                _ => None,
                            }
                        });
                        el.when_some(status, |el, icon| {
                            el.child(icon.element(14., colors.text_primary))
                        })
                        .child(Icon::Check.element(14., colors.accent_text))
                    });
                let bg = if active {
                    colors.surface_selected
                } else {
                    colors.surface
                };
                motion::HoverRow::new(row, bg, colors.surface_hover).into_any_element()
            }
        }
    }
}
