use super::*;

/// Centered empty-state panel used for clean working trees, unselected diffs, or unavailable features.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    description: SharedString,
    detail: Option<SharedString>,
    theme: Theme,
}

impl EmptyState {
    /// Creates an empty state with `title` and `description`.
    #[must_use]
    pub fn new(
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            detail: None,
            theme,
        }
    }

    /// Adds a subtle secondary hint line below the description.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(Spacing::XXL))
            .gap(px(Spacing::SM))
            .child(
                div()
                    .text_size(px(typography.section_heading))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child(self.title),
            )
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(self.description),
            )
            .when_some(self.detail, |this, detail| {
                this.child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(px(typography.caption))
                        .text_color(colors.text_muted)
                        .child(detail),
                )
            })
    }
}

/// Non-blocking loading indicator for asynchronous repository operations.
#[derive(IntoElement)]
pub struct LoadingState {
    title: SharedString,
    subtitle: SharedString,
    theme: Theme,
}

impl LoadingState {
    /// Creates a loading state with `title` and `subtitle`.
    #[must_use]
    pub fn new(
        title: impl Into<SharedString>,
        subtitle: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            theme,
        }
    }
}

impl RenderOnce for LoadingState {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(Spacing::XXL))
            .gap(px(Spacing::SM))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.0))
                    .h(px(32.0))
                    .rounded(px(ControlMetrics::RADIUS_MD))
                    .bg(colors.surface_elevated)
                    .border_1()
                    .border_color(colors.accent)
                    .child(Icon::RefreshCw.element(16.0, colors.accent_text)),
            )
            .child(
                div()
                    .text_size(px(typography.section_heading))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child(self.title),
            )
            .child(
                div()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(self.subtitle),
            )
    }
}

/// Actionable error panel with plain-language messaging, optional expandable technical details,
/// and recovery buttons.
#[derive(IntoElement)]
pub struct ErrorState {
    title: SharedString,
    message: SharedString,
    technical_detail: Option<SharedString>,
    show_details: bool,
    theme: Theme,
    on_retry: Option<ClickHandler>,
    on_toggle_details: Option<ClickHandler>,
    secondary_action: Option<(SharedString, ClickHandler)>,
}

impl ErrorState {
    /// Creates an error state displaying `title` and user-understandable `message`.
    #[must_use]
    pub fn new(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            technical_detail: None,
            show_details: false,
            theme,
            on_retry: None,
            on_toggle_details: None,
            secondary_action: None,
        }
    }

    /// Attaches optional technical diagnostics controlled by `show_details`.
    #[must_use]
    pub fn technical_detail(
        mut self,
        detail: Option<SharedString>,
        show_details: bool,
        on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.technical_detail = detail;
        self.show_details = show_details;
        self.on_toggle_details = Some(Box::new(on_toggle));
        self
    }

    /// Adds a primary Retry recovery button.
    #[must_use]
    pub fn on_retry(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_retry = Some(Box::new(handler));
        self
    }

    /// Adds an optional secondary recovery button (for example switching repositories).
    #[must_use]
    pub fn secondary_action(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.secondary_action = Some((label.into(), Box::new(handler)));
        self
    }
}

impl RenderOnce for ErrorState {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        let mut actions = div().flex().items_center().gap(px(Spacing::SM));

        if let Some(on_retry) = self.on_retry {
            actions = actions.child(
                Button::new("error-retry", "Retry", self.theme)
                    .variant(ButtonVariant::Primary)
                    .on_click(move |event, window, cx| on_retry(event, window, cx)),
            );
        }

        if let Some((label, handler)) = self.secondary_action {
            actions = actions.child(
                Button::new("error-secondary", label, self.theme)
                    .variant(ButtonVariant::Secondary)
                    .on_click(move |event, window, cx| handler(event, window, cx)),
            );
        }

        if self.technical_detail.is_some()
            && let Some(toggle) = self.on_toggle_details
        {
            let toggle_label = if self.show_details {
                "Hide Details"
            } else {
                "View Details"
            };
            actions = actions.child(
                Button::new("error-toggle-details", toggle_label, self.theme)
                    .variant(ButtonVariant::Subtle)
                    .on_click(move |event, window, cx| toggle(event, window, cx)),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(Spacing::XXL))
            .gap(px(Spacing::MD))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.0))
                    .h(px(32.0))
                    .rounded(px(ControlMetrics::RADIUS_MD))
                    .bg(colors.surface_elevated)
                    .border_1()
                    .border_color(colors.danger)
                    .child(Icon::CircleAlert.element(16.0, colors.danger)),
            )
            .child(
                div()
                    .text_size(px(typography.section_heading))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child(self.title),
            )
            .child(
                div()
                    .max_w(px(460.0))
                    .text_center()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(self.message),
            )
            .child(actions)
            .when_some(
                if self.show_details {
                    self.technical_detail
                } else {
                    None
                },
                |this, detail| {
                    this.child(
                        div()
                            .max_w(px(520.0))
                            .w_full()
                            .p(px(Spacing::MD))
                            .rounded(px(ControlMetrics::RADIUS_SM))
                            .bg(colors.surface_elevated)
                            .border_1()
                            .border_color(colors.border)
                            .text_size(px(typography.caption))
                            .text_color(colors.text_secondary)
                            .child(detail),
                    )
                },
            )
    }
}

/// Consistent bordered form field frame for read-only or placeholder text inputs.
#[derive(IntoElement)]
pub struct FieldFrame {
    label: SharedString,
    placeholder: SharedString,
    min_height: f32,
    disabled: bool,
    theme: Theme,
}

impl FieldFrame {
    /// Creates a form field frame with `label` and `placeholder`.
    #[must_use]
    pub fn new(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            label: label.into(),
            placeholder: placeholder.into(),
            min_height: ControlMetrics::CONTROL_HEIGHT,
            disabled: false,
            theme,
        }
    }

    /// Sets the minimum height in logical pixels (for multi-line fields such as commit description).
    #[must_use]
    pub const fn min_height(mut self, height: f32) -> Self {
        self.min_height = height;
        self
    }

    /// Marks the field frame as visually disabled.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for FieldFrame {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(Spacing::XS))
            .child(
                div()
                    .text_size(px(typography.caption))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.text_secondary)
                    .child(self.label),
            )
            .child(
                div()
                    .w_full()
                    .min_h(px(self.min_height))
                    .px(px(Spacing::SM))
                    .py(px(6.0))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .bg(colors.background)
                    .border_1()
                    .border_color(if self.disabled {
                        colors.border_subtle
                    } else {
                        colors.border
                    })
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_muted)
                    .when(self.disabled, |this| this.opacity(0.75))
                    .child(self.placeholder),
            )
    }
}
