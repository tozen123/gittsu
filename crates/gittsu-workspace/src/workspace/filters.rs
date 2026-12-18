//! Changed-file and history filter fields, kept per repository session.
use std::path::Path;

use gittsu_core::SidebarTab;
use gittsu_ui::{Icon, Spacing, TextInput};
use gpui::{App, Context, Div, Entity, ScrollStrategy, Window, div, prelude::*, px};

use super::WorkspaceView;
use crate::actions::{ClearFilter, LIST_FILTER_CONTEXT};

impl WorkspaceView {
    const fn filter_input(&self, tab: SidebarTab) -> &Entity<TextInput> {
        match tab {
            SidebarTab::Changes => &self.inputs.changes_filter,
            SidebarTab::History => &self.inputs.history_filter,
        }
    }

    /// Applies the text typed into the filter field of `tab`.
    pub(super) fn on_filter_edited(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        let text = self.filter_input(tab).read(cx).text().to_owned();
        self.apply_filter(tab, &text, cx);
    }

    /// Filters `tab`'s list and keeps the diff in step with a selection the filter hid.
    fn apply_filter(&mut self, tab: SidebarTab, text: &str, cx: &mut Context<Self>) {
        let before = (
            self.state.selected_file().map(Path::to_path_buf),
            self.state.selected_commit().map(str::to_owned),
        );
        let changed = match tab {
            SidebarTab::Changes => self.state.set_file_filter(text),
            SidebarTab::History => self.state.set_commit_filter(text),
        };
        if !changed {
            return;
        }
        match tab {
            SidebarTab::Changes => self
                .files_scroll_handle
                .scroll_to_item(0, ScrollStrategy::Top),
            SidebarTab::History => self
                .commits_scroll_handle
                .scroll_to_item(0, ScrollStrategy::Top),
        }
        let after = (
            self.state.selected_file().map(Path::to_path_buf),
            self.state.selected_commit().map(str::to_owned),
        );
        if before != after && self.state.active_tab() == tab {
            self.sync_selected_diff(cx);
        }
        cx.notify();
    }

    /// Escape in a filter field: clear it, or return focus to the list once it is empty.
    fn clear_filter(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.filter_input(tab).clone();
        if input.read(cx).text().is_empty() {
            window.focus(&self.focus_handle, cx);
            return;
        }
        input.update(cx, |input, cx| input.set_text("", cx));
        self.apply_filter(tab, "", cx);
    }

    /// Restores the filter text of the repository being activated.
    pub(super) fn restore_filters(&mut self, texts: (String, String), cx: &mut Context<Self>) {
        let (files, commits) = texts;
        self.inputs
            .changes_filter
            .update(cx, |input, cx| input.set_text(files.clone(), cx));
        self.inputs
            .history_filter
            .update(cx, |input, cx| input.set_text(commits.clone(), cx));
        self.state.set_file_filter(&files);
        self.state.set_commit_filter(&commits);
    }

    /// The filter text of the active repository, saved when switching away.
    pub(super) fn filter_texts(&self, cx: &App) -> (String, String) {
        (
            self.inputs.changes_filter.read(cx).text().to_owned(),
            self.inputs.history_filter.read(cx).text().to_owned(),
        )
    }

    /// Search field above the list of `tab`.
    pub(super) fn render_list_filter(&self, tab: SidebarTab, cx: &mut Context<Self>) -> Div {
        let colors = self.theme.colors;
        div()
            .key_context(LIST_FILTER_CONTEXT)
            .on_action(cx.listener(move |this, _: &ClearFilter, window, cx| {
                this.clear_filter(tab, window, cx);
            }))
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::XS))
            .px(px(Spacing::SM))
            .py(px(Spacing::XS))
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(Icon::Search.element(14.0, colors.text_muted))
            .child(
                div()
                    .debug_selector(move || match tab {
                        SidebarTab::Changes => "changes-filter".to_owned(),
                        SidebarTab::History => "history-filter".to_owned(),
                    })
                    .flex_1()
                    .min_w_0()
                    .child(self.filter_input(tab).clone()),
            )
    }

    /// Muted note under a filter field, such as `3 of 120 loaded commits`.
    pub(super) fn render_filter_note(&self, id: &'static str, text: String) -> Div {
        div()
            .debug_selector(move || id.to_owned())
            .flex_shrink_0()
            .px(px(Spacing::MD))
            .py(px(Spacing::XS))
            .text_size(px(self.theme.typography.caption))
            .text_color(self.theme.colors.text_muted)
            .child(text)
    }
}
