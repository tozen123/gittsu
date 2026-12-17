use super::*;

/// Modal dialog: a scrim covering the window and a centered panel with a title,
/// optional description, body, and right-aligned actions. The scrim blocks all
/// interaction behind it.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    width: f32,
    theme: Theme,
    on_dismiss: Option<ClickHandler>,
}

impl Dialog {
    /// Default panel width.
    pub const DEFAULT_WIDTH: f32 = 440.0;

    /// Creates a dialog titled `title`.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, theme: Theme) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            body: Vec::new(),
            actions: Vec::new(),
            width: Self::DEFAULT_WIDTH,
            theme,
            on_dismiss: None,
        }
    }

    /// Adds explanatory text under the title.
    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Appends a body element (inputs, lists, progress).
    #[must_use]
    pub fn body(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    /// Appends an action button (rendered right-aligned, in order).
    #[must_use]
    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_any_element());
        self
    }

    /// Overrides the panel width.
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Called when the scrim outside the panel is clicked.
    #[must_use]
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let debug_id = self.id.to_string();
        let mut scrim = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.overlay);
        if let Some(handler) = self.on_dismiss {
            scrim = scrim.on_click(move |event, window, cx| handler(event, window, cx));
        }
        scrim
            .child(
                div()
                    .id("dialog-panel")
                    .role(Role::Dialog)
                    .aria_label(self.title.clone())
                    .occlude()
                    // Clicks inside the panel must not reach the dismissing scrim.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .w(px(self.width))
                    .max_w(relative(0.9))
                    .flex()
                    .flex_col()
                    .gap(px(Spacing::MD))
                    .p(px(Spacing::XL))
                    .rounded(px(ControlMetrics::RADIUS_MD))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .max_h(relative(0.9))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .text_size(px(typography.section_heading))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text_primary)
                            .child(self.title),
                    )
                    .when_some(self.description, |this, description| {
                        this.child(
                            div()
                                .text_size(px(typography.secondary))
                                .text_color(colors.text_secondary)
                                .child(description),
                        )
                    })
                    .children(self.body)
                    .when(!self.actions.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(Spacing::SM))
                                .pt(px(Spacing::XS))
                                .children(self.actions),
                        )
                    }),
            )
            .with_animation("dialog-entry", motion::reveal(motion::SNAPPY), |el, t| {
                el.opacity(0.94 + 0.06 * t)
            })
    }
}

/// Semantic tone of a [`Notice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeTone {
    /// Neutral progress or information.
    Info,
    /// A completed operation.
    Success,
    /// A failed operation.
    Error,
}

/// Inline banner reporting the outcome of an operation, with optional details toggle
/// and a dismiss button.
#[derive(IntoElement)]
pub struct Notice {
    id: ElementId,
    tone: NoticeTone,
    title: SharedString,
    message: Option<SharedString>,
    detail: Option<SharedString>,
    show_detail: bool,
    on_toggle_detail: Option<ClickHandler>,
    on_dismiss: Option<ClickHandler>,
    theme: Theme,
}

impl Notice {
    /// Creates a notice with `title`.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        tone: NoticeTone,
        title: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        Self {
            id: id.into(),
            tone,
            title: title.into(),
            message: None,
            detail: None,
            show_detail: false,
            on_toggle_detail: None,
            on_dismiss: None,
            theme,
        }
    }

    /// Adds a plain-language message after the title.
    #[must_use]
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Adds expandable technical detail.
    #[must_use]
    pub fn detail(
        mut self,
        detail: Option<SharedString>,
        expanded: bool,
        on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.detail = detail;
        self.show_detail = expanded;
        self.on_toggle_detail = Some(Box::new(on_toggle));
        self
    }

    /// Shows a dismiss button.
    #[must_use]
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Notice {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let (icon, accent) = match self.tone {
            NoticeTone::Info => (Icon::Info, colors.text_secondary),
            NoticeTone::Success => (Icon::CircleCheck, colors.success),
            NoticeTone::Error => (Icon::CircleAlert, colors.danger),
        };
        let debug_id = self.id.to_string();
        let has_detail = self.detail.is_some();
        div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(Role::Alert)
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .w_full()
            .px(px(Spacing::MD))
            .py(px(Spacing::SM))
            .bg(colors.surface_elevated)
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .child(icon.element(14.0, accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap(px(Spacing::SM))
                            .text_size(px(typography.secondary))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors.text_primary)
                                    .child(self.title),
                            )
                            .when_some(self.message, |this, message| {
                                this.child(div().text_color(colors.text_secondary).child(message))
                            }),
                    )
                    .when_some(
                        self.on_toggle_detail.filter(|_| has_detail),
                        |this, handler| {
                            this.child(
                                div()
                                    .id("notice-toggle-details")
                                    .debug_selector(|| "notice-toggle-details".to_owned())
                                    .cursor_pointer()
                                    .text_size(px(typography.caption))
                                    .text_color(colors.accent_text)
                                    .child(if self.show_detail {
                                        "Hide details"
                                    } else {
                                        "Details"
                                    })
                                    .on_click(move |event, window, cx| handler(event, window, cx)),
                            )
                        },
                    )
                    .when_some(self.on_dismiss, |this, handler| {
                        this.child(
                            IconButton::new("notice-dismiss", Icon::X, "Dismiss", self.theme)
                                .on_click(move |event, window, cx| handler(event, window, cx)),
                        )
                    }),
            )
            .when(self.show_detail, |this| {
                this.when_some(self.detail, |this, detail| {
                    this.child(
                        div()
                            .pl(px(Spacing::XXL))
                            .text_size(px(typography.caption))
                            .text_color(colors.text_muted)
                            .child(detail)
                            .with_animation(
                                "detail-entry",
                                motion::reveal(motion::SETTLE),
                                |el, t| el.opacity(0.94 + 0.06 * t),
                            ),
                    )
                })
            })
    }
}
