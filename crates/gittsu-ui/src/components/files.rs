use super::*;

/// Semantic color tone for [`StatusBadge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    /// Added / clean / positive.
    Success,
    /// Modified / untracked / attention.
    Warning,
    /// Deleted / conflicted / error.
    Danger,
    /// Renamed / informational accent.
    Accent,
    /// Neutral / secondary metadata.
    Muted,
}

impl StatusTone {
    /// Resolves the solid container background color from `theme`.
    #[must_use]
    pub const fn color(self, theme: Theme) -> Hsla {
        match self {
            Self::Success => theme.colors.success,
            Self::Warning => theme.colors.warning,
            Self::Danger => theme.colors.danger,
            Self::Accent | Self::Muted => theme.colors.badge_muted_background,
        }
    }
}

/// Compact dual-signal solid status pill displaying an explicit code/label on a rounded
/// semantic container with white text (dark mode) or black text (light mode).
#[derive(IntoElement)]
pub struct StatusBadge {
    code: SharedString,
    tone: StatusTone,
    theme: Theme,
}

impl StatusBadge {
    /// Creates a new status badge with explicit text `code` and semantic `tone`.
    #[must_use]
    pub fn new(code: impl Into<SharedString>, tone: StatusTone, theme: Theme) -> Self {
        Self {
            code: code.into(),
            tone,
            theme,
        }
    }
}

impl RenderOnce for StatusBadge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let background = self.tone.color(self.theme);
        div()
            .flex()
            .items_center()
            .justify_center()
            .px(px(Spacing::XS))
            .h(px(19.0))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .bg(background)
            .text_size(px(self.theme.typography.caption))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(self.theme.colors.badge_foreground)
            .child(self.code)
    }
}

type SecondaryClickHandler = Box<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static>;

/// Shared list row for changed files, displaying prominent filename, subtle parent directory,
/// and independent staged/unstaged badges.
#[derive(IntoElement)]
pub struct FileRow {
    id: ElementId,
    file_name: SharedString,
    parent_dir: Option<SharedString>,
    staged_badge: Option<(Icon, StatusTone)>,
    unstaged_badge: Option<(Icon, StatusTone)>,
    selected: bool,
    theme: Theme,
    on_click: Option<ClickHandler>,
    on_secondary_mouse_down: Option<SecondaryClickHandler>,
    checkbox: Option<Checkbox>,
}

impl FileRow {
    /// Creates a file row displaying `file_name` and optional `parent_dir`.
    #[must_use]
    pub fn new(
        id: impl Into<ElementId>,
        file_name: impl Into<SharedString>,
        parent_dir: Option<SharedString>,
        selected: bool,
        theme: Theme,
    ) -> Self {
        Self {
            id: id.into(),
            file_name: file_name.into(),
            parent_dir,
            staged_badge: None,
            unstaged_badge: None,
            selected,
            theme,
            on_click: None,
            on_secondary_mouse_down: None,
            checkbox: None,
        }
    }

    /// Shows a leading staging [`Checkbox`]; its clicks never select the row.
    #[must_use]
    pub fn checkbox(mut self, checkbox: Checkbox) -> Self {
        self.checkbox = Some(checkbox);
        self
    }

    /// Sets the independent staged status badge (index vs `HEAD`).
    #[must_use]
    pub fn staged_badge(mut self, icon: Icon, tone: StatusTone) -> Self {
        self.staged_badge = Some((icon, tone));
        self
    }

    /// Sets the independent unstaged/untracked status badge (worktree vs index).
    #[must_use]
    pub fn unstaged_badge(mut self, icon: Icon, tone: StatusTone) -> Self {
        self.unstaged_badge = Some((icon, tone));
        self
    }

    /// Sets the selection callback invoked on click.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Sets the callback invoked on secondary (right) mouse button down.
    #[must_use]
    pub fn on_secondary_mouse_down(
        mut self,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_secondary_mouse_down = Some(Box::new(handler));
        self
    }
}

fn file_status_icon(icon: Icon, tone: StatusTone, theme: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .size(px(16.0))
        .rounded(px(ControlMetrics::RADIUS_SM))
        .bg(tone.color(*theme))
        .flex()
        .items_center()
        .justify_center()
        .child(icon.element(14.0, theme.colors.badge_foreground))
}

impl RenderOnce for FileRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let bg = if self.selected {
            colors.surface_selected
        } else {
            colors.surface
        };

        let control_key = self.id.to_string();
        let selector = control_key.clone();
        let mut row = div()
            .id(self.id)
            .debug_selector(move || selector)
            .role(Role::ListItem)
            .aria_label(self.parent_dir.as_ref().map_or_else(
                || self.file_name.clone(),
                |dir| format!("{dir}/{}", self.file_name).into(),
            ))
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(ControlMetrics::FILE_ROW_HEIGHT))
            .px(px(Spacing::MD))
            .gap(px(Spacing::SM))
            .bg(bg)
            .border_b_1()
            .border_color(colors.border_subtle)
            .cursor_pointer()
            .when(!self.selected, |row| {
                motion::hover(row, window, cx, &control_key, bg, colors.surface_hover)
            });

        if let Some(handler) = self.on_click {
            row = row.on_click(move |event, window, cx| handler(event, window, cx));
        }
        if let Some(handler) = self.on_secondary_mouse_down {
            row = row.on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
                handler(event, window, cx);
            });
        }

        row.children(self.checkbox)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(Spacing::XS))
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(typography.body))
                            .font_weight(if self.selected {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(colors.text_primary)
                            .whitespace_nowrap()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(self.file_name),
                    )
                    .when_some(self.parent_dir, |this, dir| {
                        this.child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(typography.caption))
                                .text_color(colors.text_muted)
                                .child(dir),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::XS))
                    .flex_shrink_0()
                    .when_some(self.staged_badge, |this, (icon, tone)| {
                        this.child(file_status_icon(icon, tone, &self.theme))
                    })
                    .when_some(self.unstaged_badge, |this, (icon, tone)| {
                        this.child(file_status_icon(icon, tone, &self.theme))
                    }),
            )
    }
}
