use super::*;

/// CI outcome shown beside a pull request number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecksTone {
    /// No checks reported.
    None,
    /// Checks are still running.
    Pending,
    /// Every check passed.
    Passed,
    /// At least one check failed.
    Failed,
}

impl ChecksTone {
    const fn phrase(self) -> &'static str {
        match self {
            Self::None => "no checks",
            Self::Pending => "checks running",
            Self::Passed => "checks passed",
            Self::Failed => "checks failed",
        }
    }
}

/// Toolbar pill for the branch's open pull request: number, draft marker and check state.
/// The state is spelled out in the accessible label, so color is never the only signal.
#[derive(IntoElement)]
pub struct PullRequestBadge {
    id: ElementId,
    number: u64,
    title: Option<SharedString>,
    draft: bool,
    checks: ChecksTone,
    theme: Theme,
    on_click: Option<ClickHandler>,
}

struct PullRequestTooltip {
    heading: SharedString,
    summary: SharedString,
    theme: Theme,
}

impl gpui::Render for PullRequestTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        div()
            .max_w(px(320.0))
            .px(px(Spacing::SM))
            .py(px(Spacing::XS))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(typography.secondary))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.text_primary)
                    .child(self.heading.clone()),
            )
            .child(
                div()
                    .text_size(px(typography.caption))
                    .text_color(colors.text_secondary)
                    .child(self.summary.clone()),
            )
    }
}

impl PullRequestBadge {
    /// Creates a badge for pull request `number`.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, number: u64, checks: ChecksTone, theme: Theme) -> Self {
        Self {
            id: id.into(),
            number,
            title: None,
            draft: false,
            checks,
            theme,
            on_click: None,
        }
    }

    /// Sets the pull request title shown in the hover tooltip and accessible label.
    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Marks the pull request as a draft.
    #[must_use]
    pub const fn draft(mut self, draft: bool) -> Self {
        self.draft = draft;
        self
    }

    /// Registers the click handler, normally opening the pull request.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Accessible description, for example `Pull request #12, draft, checks passed`.
    #[must_use]
    pub fn description(&self) -> String {
        let draft = if self.draft { ", draft" } else { "" };
        let title = self
            .title
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map_or_else(String::new, |text| format!(": {text}"));
        format!(
            "Pull request #{}{title}{draft}, {}. Opens on GitHub",
            self.number,
            self.checks.phrase()
        )
    }
}

impl RenderOnce for PullRequestBadge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let label = self.description();
        let tooltip_heading: SharedString = match &self.title {
            Some(title) if !title.trim().is_empty() => format!("#{} · {title}", self.number).into(),
            _ => format!("Pull request #{}", self.number).into(),
        };
        let tooltip_summary: SharedString = if self.draft {
            format!("Draft · {}", self.checks.phrase()).into()
        } else {
            self.checks.phrase().into()
        };
        let tooltip_theme = self.theme;
        let key = self.id.to_string();
        let debug_id = key.clone();
        let check = match self.checks {
            ChecksTone::None => None,
            ChecksTone::Pending => Some((Icon::CircleDashed, colors.text_secondary)),
            ChecksTone::Passed => Some((Icon::CircleCheck, colors.diff_added_foreground)),
            ChecksTone::Failed => Some((Icon::CircleAlert, colors.diff_removed_foreground)),
        };
        let mut badge = div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .role(Role::Link)
            .aria_label(label)
            .tooltip(move |_window, cx| {
                cx.new(|_| PullRequestTooltip {
                    heading: tooltip_heading.clone(),
                    summary: tooltip_summary.clone(),
                    theme: tooltip_theme,
                })
                .into()
            })
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(Spacing::XS))
            .h(px(ControlMetrics::COMPACT_CONTROL_HEIGHT))
            .px(px(Spacing::SM))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .border_1()
            .border_color(colors.border)
            .text_size(px(typography.secondary))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(colors.text_primary)
            .cursor_pointer();
        badge = motion::hover(
            badge,
            window,
            cx,
            &key,
            colors.surface_elevated,
            colors.surface_hover,
        );
        if let Some(handler) = self.on_click {
            badge = badge.on_click(move |event, window, cx| handler(event, window, cx));
        }
        badge
            .child(Icon::GitPullRequest.element(14.0, colors.text_secondary))
            .child(format!("#{}", self.number))
            .when(self.draft, |el| {
                el.child(
                    div()
                        .text_size(px(typography.caption))
                        .text_color(colors.text_muted)
                        .child("Draft"),
                )
            })
            .when_some(check, |el, (icon, color)| {
                el.child(icon.element(14.0, color))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_spells_out_draft_and_check_state() {
        let theme = Theme::dark();
        assert_eq!(
            PullRequestBadge::new("pr", 12, ChecksTone::Passed, theme).description(),
            "Pull request #12, checks passed. Opens on GitHub"
        );
        assert_eq!(
            PullRequestBadge::new("pr", 7, ChecksTone::Failed, theme)
                .title("Fix layout")
                .draft(true)
                .description(),
            "Pull request #7: Fix layout, draft, checks failed. Opens on GitHub"
        );
    }
}
