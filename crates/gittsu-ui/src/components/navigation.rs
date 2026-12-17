use super::*;

/// Individual segment inside a [`SegmentedControl`].
pub struct SegmentItem {
    /// Stable GPUI element ID for this tab.
    pub id: ElementId,
    /// Visible tab title.
    pub label: SharedString,
    /// Optional numeric badge (for example changed file count).
    pub badge: Option<SharedString>,
    /// Whether this segment is currently active.
    pub active: bool,
    /// Callback invoked when the segment is clicked.
    pub on_select: ClickHandler,
}

impl SegmentItem {
    /// Creates a new segment item.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        active: bool,
        on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            badge: None,
            active,
            on_select: Box::new(on_select),
        }
    }

    /// Attaches an optional compact count badge to the segment.
    #[must_use]
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

/// Horizontal segmented tab switcher (used for Changes / History navigation).
#[derive(IntoElement)]
pub struct SegmentedControl {
    id: ElementId,
    items: Vec<SegmentItem>,
    theme: Theme,
}

impl SegmentedControl {
    /// Creates a segmented control from an ordered list of [`SegmentItem`] entries.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, items: Vec<SegmentItem>, theme: Theme) -> Self {
        Self {
            id: id.into(),
            items,
            theme,
        }
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        let count = f32::from(u16::try_from(self.items.len()).unwrap_or(u16::MAX).max(1));
        let active = self.items.iter().position(|item| item.active);
        let position = motion::value(
            window,
            cx,
            format!("{}-indicator", self.id),
            f32::from(u16::try_from(active.unwrap_or_default()).unwrap_or_default()),
            motion::SNAPPY,
        );
        div()
            .id(self.id)
            .role(Role::TabList)
            .flex()
            .w_full()
            .relative()
            .overflow_hidden()
            .when(active.is_some(), |el| {
                el.child(
                    div()
                        .absolute()
                        .left(relative(position / count))
                        .w(relative(1.0 / count))
                        .h_full()
                        .bg(colors.surface_selected),
                )
            })
            .rounded(px(ControlMetrics::RADIUS_MD))
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .children(self.items.into_iter().map(|item| {
                let on_select = item.on_select;
                let text = if item.active {
                    colors.text_primary
                } else {
                    colors.text_secondary
                };
                let badge_bg = if item.active {
                    colors.accent
                } else {
                    colors.surface_elevated
                };
                let badge_text = if item.active {
                    colors.accent_foreground
                } else {
                    colors.text_secondary
                };

                let segment_debug_id = item.id.to_string();
                let key = segment_debug_id.clone();
                div()
                    .id(item.id)
                    .debug_selector(move || segment_debug_id.clone())
                    .role(Role::Tab)
                    .aria_label(item.label.clone())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(Spacing::XS))
                    .h(px(ControlMetrics::CONTROL_HEIGHT))
                    .px(px(Spacing::SM))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .min_w_0()
                    .text_size(px(typography.button))
                    .font_weight(if item.active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(text)
                    .cursor_pointer()
                    .when(!item.active, |el| {
                        motion::hover(
                            el,
                            window,
                            cx,
                            &key,
                            colors.background.opacity(0.),
                            colors.surface_hover,
                        )
                    })
                    .on_click(move |event, window, cx| on_select(event, window, cx))
                    .child(item.label)
                    .when_some(item.badge, |this, badge| {
                        this.child(
                            div()
                                .px(px(Spacing::XS))
                                .rounded_full()
                                .bg(badge_bg)
                                .text_color(badge_text)
                                .text_size(px(typography.caption))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(badge),
                        )
                    })
            }))
    }
}

/// Full-height two-line toolbar section (icon, small caption, bold title, optional caret).
///
/// Composes the application header in the style of desktop Git clients: a *Current
/// repository* selector, a *Current branch* selector, and a remote sync call to action,
/// separated by hairline dividers. Disabled sections stay legible but suppress clicks and
/// expose their reason to assistive technology.
#[derive(IntoElement)]
pub struct ToolbarSection {
    id: ElementId,
    icon: Icon,
    caption: SharedString,
    title: SharedString,
    theme: Theme,
    width: Option<f32>,
    dropdown: bool,
    count: Option<u32>,
    active: bool,
    disabled: bool,
    disabled_reason: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl ToolbarSection {
    fn accessible_label(&self) -> SharedString {
        let mut aria_label = format!("{}: {}", self.caption, self.title);
        if self.disabled
            && let Some(reason) = &self.disabled_reason
            && reason != &self.caption
            && reason != &self.title
        {
            aria_label.push_str(" (");
            aria_label.push_str(reason);
            aria_label.push(')');
        }
        match self.count {
            Some(1) => format!("{aria_label}, 1 commit").into(),
            Some(n) => format!("{aria_label}, {n} commits").into(),
            None => aria_label.into(),
        }
    }

    /// Creates a toolbar section with a leading `icon`, muted `caption`, and bold `title`.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        icon: Icon,
        caption: impl Into<SharedString>,
        title: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            caption: caption.into(),
            title: title.into(),
            theme,
            width: None,
            dropdown: false,
            count: None,
            active: false,
            disabled: false,
            disabled_reason: None,
            focus_handle: None,
            on_click: None,
        }
    }

    /// Fixes the section width in logical pixels (otherwise it sizes to content).
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Shows an exact, nonzero count beside the section title.
    #[must_use]
    pub fn count(mut self, count: Option<u32>) -> Self {
        self.count = count.filter(|n| *n > 0);
        self
    }

    /// Shows a trailing dropdown chevron, marking the section as a menu trigger.
    #[must_use]
    pub const fn dropdown(mut self, dropdown: bool) -> Self {
        self.dropdown = dropdown;
        self
    }

    /// Highlights the section while its menu is open.
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Sets whether the section is disabled. Disabled sections suppress click handlers.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches an accessible explanation for why a disabled section is unavailable.
    #[must_use]
    pub fn disabled_reason(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled_reason = Some(reason.into());
        self
    }

    /// Connects a [`FocusHandle`] so the section participates in keyboard Tab navigation.
    #[must_use]
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Registers a click handler invoked only when the section is enabled.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ToolbarSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let interactive = !self.disabled;

        let aria_label = self.accessible_label();
        let debug_id = self.id.to_string();
        let control_key = debug_id.clone();
        let ring = motion::ring(
            window,
            cx,
            &control_key,
            self.focus_handle.as_ref(),
            colors.border,
            colors.focus_ring,
        );
        let badge_id = format!("{debug_id}-count");
        let mut el = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(if self.dropdown {
                Role::ComboBox
            } else {
                Role::Button
            })
            .aria_label(aria_label)
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::MD))
            .h_full()
            .px(px(Spacing::MD))
            .relative()
            .border_r_1()
            .border_color(colors.border)
            .when_some(self.width, |this, width| this.w(px(width)))
            .when(self.active, |this| {
                this.bg(colors.surface).child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(2.0))
                        .bg(colors.accent),
                )
            })
            .when(interactive, |this| {
                motion::hover(
                    this,
                    window,
                    cx,
                    &control_key,
                    colors.surface,
                    colors.surface_hover,
                )
                .cursor_pointer()
                .focus_visible(move |style| style.border_1().border_color(ring))
            })
            .when(!interactive, gpui::Styled::cursor_default);

        if let Some(handle) = self.focus_handle {
            el = el.track_focus(&handle);
        }
        if interactive && let Some(handler) = self.on_click {
            el = el.on_click(move |event, window, cx| handler(event, window, cx));
        }

        let foreground = if interactive {
            colors.text_primary
        } else {
            colors.text_secondary
        };

        el.child(self.icon.element(Spacing::LG, colors.text_secondary))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap(px(Spacing::XS))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(typography.caption))
                            .text_color(colors.text_muted)
                            .child(self.caption),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(typography.body))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .child(self.title),
                    ),
            )
            .when_some(self.count, |this, count| {
                this.child(count_badge(count, badge_id, &self.theme))
            })
            .when(self.dropdown, |this| {
                this.child(Icon::ChevronDown.element(14.0, colors.text_secondary))
            })
    }
}

fn count_badge(count: u32, badge_id: String, theme: &Theme) -> gpui::Div {
    let colors = theme.colors;
    let typography = theme.typography;
    div()
        .debug_selector(move || badge_id.clone())
        .flex_shrink_0()
        .rounded_full()
        .bg(colors.surface_selected)
        .px(px(Spacing::SM))
        .py(px(Spacing::XS))
        .text_size(px(typography.caption))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(colors.accent_text)
        .child(count.to_string())
}
