use super::*;

/// Value of a tri-state [`Checkbox`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// Not selected.
    Unchecked,
    /// Selected.
    Checked,
    /// Partly selected (for example a partially staged file).
    Indeterminate,
}

impl CheckState {
    /// Derives the state from "all" / "any" flags.
    #[must_use]
    pub const fn from_counts(selected: usize, total: usize) -> Self {
        if selected == 0 {
            Self::Unchecked
        } else if selected >= total {
            Self::Checked
        } else {
            Self::Indeterminate
        }
    }
}

/// Compact tri-state checkbox with an accessible label. Clicks do not propagate to
/// the surrounding row.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    state: CheckState,
    label: SharedString,
    theme: Theme,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl Checkbox {
    /// Creates a checkbox in `state` described by `label`.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        state: CheckState,
        label: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            label: label.into(),
            theme,
            disabled: false,
            on_click: None,
        }
    }

    /// Disables toggling.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Registers the toggle handler.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let filled = self.state != CheckState::Unchecked;
        let debug_id = self.id.to_string();
        let mut el = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(Role::CheckBox)
            .aria_toggled(match self.state {
                CheckState::Checked => gpui::Toggled::True,
                CheckState::Unchecked => gpui::Toggled::False,
                CheckState::Indeterminate => gpui::Toggled::Mixed,
            })
            .aria_label(self.label)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(16.0))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .border_1()
            .border_color(if filled { colors.accent } else { colors.border })
            .bg(if filled {
                colors.accent
            } else {
                colors.background
            })
            .when(self.disabled, |this| {
                this.opacity(0.5).aria_description("Disabled")
            })
            .when(!self.disabled, |this| {
                this.focusable()
                    .tab_stop(true)
                    .focus_visible(move |style| style.border_color(colors.focus_ring))
                    .cursor_pointer()
                    .hover(move |style| style.border_color(colors.focus_ring))
            });
        if !self.disabled
            && let Some(handler) = self.on_click
        {
            el = el.on_click(move |event, window, cx| {
                cx.stop_propagation();
                handler(event, window, cx);
            });
        }
        let mark = match self.state {
            CheckState::Checked => Some(Icon::Check),
            CheckState::Indeterminate => Some(Icon::Minus),
            CheckState::Unchecked => None,
        };
        el.when_some(mark, |this, icon| {
            this.child(icon.element(12.0, colors.accent_foreground))
        })
    }
}

/// Thin progress bar: determinate with a fraction, otherwise a fixed partial bar.
#[derive(IntoElement)]
pub struct ProgressBar {
    fraction: Option<f32>,
    theme: Theme,
}

impl ProgressBar {
    /// Creates a bar filled to `fraction` (`0.0..=1.0`), or indeterminate for `None`.
    #[must_use]
    pub const fn new(fraction: Option<f32>, theme: Theme) -> Self {
        Self { fraction, theme }
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let (fill, opacity) = match self.fraction {
            Some(fraction) => (fraction.clamp(0.0, 1.0), 1.0),
            None => (0.35, 0.6),
        };
        let shown = motion::value(window, cx, "progress-fill", fill, motion::SETTLE);
        div()
            .id("progress-bar")
            .role(Role::ProgressIndicator)
            .w_full()
            .h(px(4.0))
            .rounded_full()
            .bg(colors.border_subtle)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(shown))
                    .rounded_full()
                    .bg(colors.accent)
                    .opacity(opacity),
            )
    }
}
