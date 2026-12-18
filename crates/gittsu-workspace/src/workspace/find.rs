//! Find bar over the diff pane: worker matching, match navigation and highlights.
use std::sync::Arc;

use gittsu_core::{DiffMatches, RepositoryId, find_in_hunks};
use gittsu_ui::{ControlMetrics, Icon, IconButton, Spacing};
use gpui::{Context, Div, Focusable, ScrollStrategy, Task, Window, div, prelude::*, px};

use super::WorkspaceView;
use crate::actions::{CloseFind, FIND_BAR_CONTEXT, FindPrevious};
use crate::diff_viewer::{DiffViewMode, Mark};

/// Find bar state. Results belong to one query and one shared hunk allocation.
#[derive(Default)]
pub(super) struct FindState {
    pub(super) open: bool,
    generation: u64,
    task: Option<Task<()>>,
    matches: Option<Arc<DiffMatches>>,
    current: Option<usize>,
}

impl FindState {
    /// Drops results and any running search. The query text stays in the field.
    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.task = None;
        self.matches = None;
        self.current = None;
    }

    /// Whether a search for the current query is still running.
    pub(super) const fn searching(&self) -> bool {
        self.task.is_some()
    }

    /// Accepted matches, if a search finished for the current query and diff.
    pub(super) fn matches(&self) -> Option<&DiffMatches> {
        self.matches.as_deref()
    }

    /// Index of the match the bar points at.
    pub(super) const fn current(&self) -> Option<usize> {
        self.current
    }
}

impl WorkspaceView {
    /// `Ctrl+F`: opens the find bar over a textual diff and focuses its field.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cached_diff_rows.is_empty() || self.dialog.is_some() {
            return;
        }
        if !self.find.open {
            self.find.open = true;
            self.refresh_find(cx);
        }
        let focus = self.inputs.find_query.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Escape in the find bar: closes it and returns focus to the diff.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        self.find.open = false;
        self.find.invalidate();
        window.focus(&self.diff_focus_handle, cx);
        cx.notify();
    }

    /// Re-runs the search after the query or the displayed diff changed.
    pub(super) fn refresh_find(&mut self, cx: &mut Context<Self>) {
        self.find.invalidate();
        if !self.find.open {
            return;
        }
        let query = self.inputs.find_query.read(cx).text().to_owned();
        if query.is_empty() || self.cached_diff_rows.is_empty() {
            cx.notify();
            return;
        }
        let hunks = Arc::clone(self.cached_diff_rows.hunks());
        let source = Arc::clone(&hunks);
        let generation = self.find.generation;
        let diff_generation = self.diff_generation;
        let repo: Option<RepositoryId> = self.active_repo_id.clone();
        self.find.task = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { find_in_hunks(&hunks, &query) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                // A newer query, diff or repository makes this result stale.
                if ws.find.generation != generation
                    || ws.diff_generation != diff_generation
                    || ws.active_repo_id != repo
                    || !Arc::ptr_eq(ws.cached_diff_rows.hunks(), &source)
                {
                    return;
                }
                ws.find.task = None;
                ws.find.current = (!found.is_empty()).then_some(0);
                ws.find.matches = Some(Arc::new(found));
                ws.scroll_to_find_match();
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// `F3` / `Shift+F3`: steps through matches, or opens the bar when it is closed.
    pub(super) fn find_action(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find.open {
            self.find_step(forward, cx);
        } else {
            self.open_find(window, cx);
        }
    }

    /// Moves to the next or previous match, wrapping around, and scrolls it into view.
    pub(super) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        let Some(len) = self.find.matches().map(DiffMatches::len).filter(|&n| n > 0) else {
            return;
        };
        self.find.current = Some(match (self.find.current, forward) {
            (Some(at), true) => (at + 1) % len,
            (Some(at), false) => (at + len - 1) % len,
            (None, true) => 0,
            (None, false) => len - 1,
        });
        self.scroll_to_find_match();
        cx.notify();
    }

    /// Scrolls the current match into the middle of the active diff layout.
    pub(super) fn scroll_to_find_match(&self) {
        let Some(found) = self
            .find
            .current()
            .and_then(|at| self.find.matches()?.get(at))
        else {
            return;
        };
        let row = match self.diff_view_mode {
            DiffViewMode::Unified => self.cached_diff_rows.row_of(found.hunk, found.line),
            DiffViewMode::Split => self
                .split
                .rows()
                .and_then(|rows| rows.row_of(found.hunk, found.line)),
        };
        if let Some(row) = row {
            self.diff_scroll_handle
                .scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    /// Find highlights for one visible diff line.
    pub(super) fn line_marks(&self, position: Option<(usize, usize)>) -> Vec<Mark> {
        let (Some((hunk, line)), Some(found)) = (position, self.find.matches()) else {
            return Vec::new();
        };
        let (first, on_line) = found.on_line(hunk, line);
        on_line
            .iter()
            .enumerate()
            .map(|(offset, m)| Mark {
                range: m.range.clone(),
                current: self.find.current() == Some(first + offset),
            })
            .collect()
    }

    /// The bar above the diff rows: field, match count, previous, next and close.
    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let colors = theme.colors;
        let status = match self.find.matches() {
            _ if self.inputs.find_query.read(cx).text().is_empty() => String::new(),
            None if self.find.searching() => "Searching…".to_owned(),
            None => String::new(),
            Some(found) if found.is_empty() => "No matches".to_owned(),
            Some(found) => {
                let at = self.find.current().map_or(0, |at| at + 1);
                let more = if found.truncated() { "+" } else { "" };
                format!("{at} of {}{more}", found.len())
            }
        };
        let can_step = self.find.matches().is_some_and(|found| !found.is_empty());

        div()
            .key_context(FIND_BAR_CONTEXT)
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                this.close_find(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| {
                this.find_step(false, cx);
            }))
            .debug_selector(|| "find-bar".to_owned())
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::SM))
            .h(px(ControlMetrics::CONTROL_HEIGHT + Spacing::SM))
            .px(px(Spacing::LG))
            .bg(colors.surface_elevated)
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(Icon::Search.element(14.0, colors.text_muted))
            .child(
                div()
                    .debug_selector(|| "find-query".to_owned())
                    .flex_1()
                    .min_w(px(80.0))
                    .max_w(px(360.0))
                    .child(self.inputs.find_query.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "find-status".to_owned())
                    .min_w(px(72.0))
                    .flex_shrink_0()
                    .text_size(px(theme.typography.caption))
                    .text_color(colors.text_secondary)
                    .whitespace_nowrap()
                    .child(status),
            )
            .child(div().flex_1())
            .child(
                IconButton::new(
                    "find-previous",
                    Icon::ArrowUp,
                    "Previous match (Shift+F3)",
                    theme,
                )
                .disabled(!can_step)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.find_step(false, cx);
                })),
            )
            .child(
                IconButton::new("find-next", Icon::ArrowDown, "Next match (F3)", theme)
                    .disabled(!can_step)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.find_step(true, cx);
                    })),
            )
            .child(
                IconButton::new("find-close", Icon::X, "Close find (Escape)", theme).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.close_find(window, cx);
                    }),
                ),
            )
    }
}
