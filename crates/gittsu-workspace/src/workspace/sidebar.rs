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
            .bottom(px(ControlMetrics::STATUS_BAR_HEIGHT))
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
}
