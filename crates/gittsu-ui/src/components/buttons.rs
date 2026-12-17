use super::*;

/// Visual hierarchy variants for [`Button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// Emphasized primary action button.
    Primary,
    /// Standard bordered secondary control button.
    #[default]
    Secondary,
    /// Low-emphasis inline or toolbar action button.
    Subtle,
    /// Destructive confirmation (discard), drawn in the danger color.
    Danger,
}

/// Reusable button with explicit disabled states, focus-visible ring, and accessible role.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    theme: Theme,
    variant: ButtonVariant,
    disabled: bool,
    disabled_reason: Option<SharedString>,
    leading_icon: Option<Icon>,
    full_width: bool,
    compact: bool,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl Button {
    fn palette(&self) -> (gpui::Hsla, gpui::Hsla, gpui::Hsla, gpui::Hsla) {
        let colors = self.theme.colors;
        if self.disabled {
            (
                colors.surface_elevated,
                colors.surface_elevated,
                colors.border_subtle,
                colors.text_muted,
            )
        } else {
            match self.variant {
                ButtonVariant::Primary => (
                    colors.accent,
                    colors.accent_hover,
                    colors.accent,
                    colors.accent_foreground,
                ),
                ButtonVariant::Secondary => (
                    colors.surface_elevated,
                    colors.surface_hover,
                    colors.border,
                    colors.text_primary,
                ),
                ButtonVariant::Subtle => (
                    colors.surface,
                    colors.surface_hover,
                    colors.border_subtle,
                    colors.text_secondary,
                ),
                ButtonVariant::Danger => (
                    colors.surface_elevated,
                    colors.surface_hover,
                    colors.border,
                    colors.diff_removed_foreground,
                ),
            }
        }
    }

    /// Creates a new button with `id`, visible `label`, and `theme`.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: Theme) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            theme,
            variant: ButtonVariant::Secondary,
            disabled: false,
            disabled_reason: None,
            leading_icon: None,
            full_width: false,
            compact: false,
            focus_handle: None,
            on_click: None,
        }
    }

    /// Renders a short inline button (for example inside a diff hunk banner).
    #[must_use]
    pub const fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Sets the visual [`ButtonVariant`].
    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets whether the button is disabled. Disabled buttons suppress click handlers.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches an accessible explanation for why a disabled button is unavailable.
    #[must_use]
    pub fn disabled_reason(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled_reason = Some(reason.into());
        self
    }

    /// Disable an action and expose its blocking condition together.
    #[must_use]
    pub fn blocked_by(self, reason: Option<&'static str>) -> Self {
        match reason {
            Some(reason) => self.disabled(true).disabled_reason(reason),
            None => self,
        }
    }

    /// Sets an optional leading [`Icon`], tinted like the label.
    #[must_use]
    pub const fn leading_icon(mut self, icon: Icon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Expands the button to fill its container's width.
    #[must_use]
    pub const fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Connects a [`FocusHandle`] so the button participates in keyboard Tab navigation.
    #[must_use]
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Registers a click handler invoked only when the button is enabled.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let (bg, hover_bg, border, text_color) = self.palette();
        let aria_label: SharedString = match (&self.disabled_reason, self.disabled) {
            (Some(reason), true) => format!("{} ({})", self.label, reason).into(),
            _ => self.label.clone(),
        };

        let debug_id = self.id.to_string();
        let label_id = format!("{debug_id}-label");
        let control_key = debug_id.clone();
        let ring = motion::ring(
            window,
            cx,
            &control_key,
            self.focus_handle.as_ref(),
            border,
            colors.focus_ring,
        );
        let mut el = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(Role::Button)
            .aria_label(aria_label)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(Spacing::XS))
            .flex_shrink_0()
            .h(px(if self.compact {
                ControlMetrics::COMPACT_CONTROL_HEIGHT
            } else {
                ControlMetrics::CONTROL_HEIGHT
            }))
            .px(px(if self.compact {
                Spacing::SM
            } else {
                Spacing::MD
            }))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_size(px(self.theme.typography.button))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(text_color)
            .when(self.full_width, |this| {
                this.w_full().min_w_0().overflow_hidden()
            })
            .when(self.variant == ButtonVariant::Primary, |this| {
                this.font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .when(!self.disabled, |this| {
                motion::hover(this, window, cx, &control_key, bg, hover_bg)
                    .cursor_pointer()
                    .focus_visible(move |style| style.border_color(ring))
            })
            .when(self.disabled, gpui::Styled::cursor_default);

        if let Some(handle) = self.focus_handle {
            el = el.track_focus(&handle);
        }

        if !self.disabled
            && let Some(handler) = self.on_click
        {
            el = el.on_click(move |event, window, cx| handler(event, window, cx));
        }

        el.when_some(self.leading_icon, |this, icon| {
            this.child(icon.element(14.0, text_color))
        })
        .child(
            div()
                .debug_selector(move || label_id.clone())
                .min_w_0()
                .truncate()
                .child(self.label),
        )
    }
}

/// Compact square icon-only button with required accessible label.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    theme: Theme,
    disabled: bool,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    /// Creates an icon button with an explicit accessible `label`.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            theme,
            disabled: false,
            focus_handle: None,
            on_click: None,
        }
    }

    /// Marks the icon button as disabled.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Connects a [`FocusHandle`] for keyboard navigation.
    #[must_use]
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Registers a click handler invoked only when enabled.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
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
        let mut el = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(Role::Button)
            .aria_label(self.label)
            .flex()
            .items_center()
            .justify_center()
            .w(px(ControlMetrics::CONTROL_HEIGHT))
            .h(px(ControlMetrics::CONTROL_HEIGHT))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border)
            .when(!self.disabled, |this| {
                motion::hover(
                    this,
                    window,
                    cx,
                    &control_key,
                    colors.surface_elevated,
                    colors.surface_hover,
                )
                .cursor_pointer()
                .focus_visible(move |style| style.border_color(ring))
            })
            .when(self.disabled, gpui::Styled::cursor_default);

        if let Some(handle) = self.focus_handle {
            el = el.track_focus(&handle);
        }

        if !self.disabled
            && let Some(handler) = self.on_click
        {
            el = el.on_click(move |event, window, cx| handler(event, window, cx));
        }

        let icon_color = if self.disabled {
            colors.text_muted
        } else {
            colors.text_primary
        };
        el.child(self.icon.element(16.0, icon_color))
    }
}
