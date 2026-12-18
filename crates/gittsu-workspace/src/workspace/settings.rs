//! Modern two-pane Settings modal: left navigation sidebar and right section container.
//!
//! Strictly presentation-only: reads prepared workspace state and delegates persistence
//! and native folder picking to [`WorkspaceView`] methods.

use gittsu_ui::{
    Button, ButtonVariant, ControlMetrics, GittsuMark, Icon, IconButton, SegmentItem,
    SegmentedControl, Spacing, StatusBadge, StatusTone, ThemePreference, motion,
};
use gpui::{
    AnyElement, Context, Div, IntoElement, Role, SharedString, div, prelude::*, px, relative,
};

use super::WorkspaceView;
use super::github::Account;
use crate::diff_viewer::DiffViewMode;

/// Width of the left navigation sidebar inside the Settings dialog.
const SETTINGS_NAV_WIDTH: f32 = 196.0;
/// Overall width of the Settings modal panel.
const SETTINGS_DIALOG_WIDTH: f32 = 740.0;
/// Overall height of the Settings modal panel.
const SETTINGS_DIALOG_HEIGHT: f32 = 500.0;

/// Navigation section in the two-pane Settings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    /// GitHub account sign-in, permissions and credential storage.
    #[default]
    GitHub,
    /// Theme preference (System, Light, Dark).
    Appearance,
    /// Default diff layout and syntax highlighting.
    Diff,
    /// Default clone destination folder.
    Cloning,
    /// Read-only detected Git executable and repository summary.
    Git,
    /// Keyboard shortcut reference list.
    Shortcuts,
    /// Version, local-first privacy summary and credential storage notes.
    About,
}

impl SettingsSection {
    /// All sections in sidebar display order.
    pub const ALL: [Self; 7] = [
        Self::GitHub,
        Self::Appearance,
        Self::Diff,
        Self::Cloning,
        Self::Git,
        Self::Shortcuts,
        Self::About,
    ];

    /// Short label shown in the left navigation bar and section header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::Appearance => "Appearance",
            Self::Diff => "Diff",
            Self::Cloning => "Cloning",
            Self::Git => "Git",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    /// Concise subtitle shown under the section heading.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::GitHub => "Connect your GitHub account for pull requests, checks and cloning",
            Self::Appearance => "Color palette and system theme tracking",
            Self::Diff => "Default diff layout and syntax highlighting",
            Self::Cloning => "Default folder for newly cloned repositories",
            Self::Git => "Detected system Git executable and active repository",
            Self::Shortcuts => "Workspace keyboard shortcuts on Windows",
            Self::About => "Version, privacy guarantees and storage locations",
        }
    }

    /// Icon paired with this section in the left navigation bar.
    #[must_use]
    pub const fn icon(self) -> Icon {
        match self {
            Self::GitHub => Icon::GitPullRequest,
            Self::Appearance => Icon::Sun,
            Self::Diff => Icon::GitCommit,
            Self::Cloning => Icon::Download,
            Self::Git => Icon::GitBranch,
            Self::Shortcuts => Icon::Search,
            Self::About => Icon::Info,
        }
    }

    /// Stable element and debug selector ID for this navigation row.
    #[must_use]
    pub const fn nav_id(self) -> &'static str {
        match self {
            Self::GitHub => "settings-nav-github",
            Self::Appearance => "settings-nav-appearance",
            Self::Diff => "settings-nav-diff",
            Self::Cloning => "settings-nav-cloning",
            Self::Git => "settings-nav-git",
            Self::Shortcuts => "settings-nav-shortcuts",
            Self::About => "settings-nav-about",
        }
    }
}

const KEYBOARD_SHORTCUTS: [(&str, &str); 13] = [
    ("Switch to Changes", "Ctrl+1"),
    ("Switch to History", "Ctrl+2"),
    ("Refresh repository", "Ctrl+R"),
    ("Find in diff", "Ctrl+F"),
    ("Next / previous match", "Enter / Shift+Enter"),
    ("Toggle Unified / Split diff", "Ctrl+Shift+D"),
    ("Toggle theme", "Ctrl+Shift+T"),
    ("Open repository", "Ctrl+O"),
    ("Clone repository", "Ctrl+Shift+O"),
    ("New branch", "Ctrl+Shift+N"),
    ("Commit staged changes", "Ctrl+Enter"),
    ("Open Settings", "Ctrl+,"),
    ("Close dialog or clear selection", "Esc"),
];

impl WorkspaceView {
    /// Renders the two-pane Settings modal: left navigation sidebar + right content container.
    pub(super) fn render_settings_dialog(
        &self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;

        div()
            .id("settings-dialog")
            .debug_selector(|| "settings-dialog".to_owned())
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.overlay)
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }))
            .child(
                div()
                    .id("settings-panel")
                    .role(Role::Dialog)
                    .aria_label("Settings")
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .w(px(SETTINGS_DIALOG_WIDTH))
                    .max_w(relative(0.92))
                    .h(px(SETTINGS_DIALOG_HEIGHT))
                    .max_h(relative(0.88))
                    .rounded(px(ControlMetrics::RADIUS_MD))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .child(self.render_settings_nav(section, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(colors.surface)
                            .child(self.render_settings_header(section, cx))
                            .child(
                                div()
                                    .id("settings-content")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p(px(Spacing::XL))
                                    .flex()
                                    .flex_col()
                                    .gap(px(Spacing::MD))
                                    .child(self.render_settings_section(section, cx)),
                            ),
                    ),
            )
    }

    fn render_settings_header(
        &self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(px(Spacing::MD))
            .px(px(Spacing::XL))
            .py(px(Spacing::MD))
            .border_b_1()
            .border_color(colors.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .debug_selector(|| "settings-section-title".to_owned())
                            .text_size(px(typography.section_heading))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text_primary)
                            .child(section.label()),
                    )
                    .child(
                        div()
                            .text_size(px(typography.caption))
                            .text_color(colors.text_secondary)
                            .child(section.subtitle()),
                    ),
            )
            .child(
                IconButton::new("settings-close", Icon::X, "Close Settings", theme)
                    .focus_handle(self.cancel_focus.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_dialog(cx);
                    })),
            )
    }

    fn render_settings_nav(
        &self,
        active: SettingsSection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        div()
            .w(px(SETTINGS_NAV_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(colors.surface_elevated)
            .border_r_1()
            .border_color(colors.border)
            .p(px(Spacing::SM))
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .child(
                div()
                    .px(px(Spacing::SM))
                    .py(px(Spacing::SM))
                    .text_size(px(typography.section_heading))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child("Settings"),
            )
            .children(SettingsSection::ALL.into_iter().map(|item| {
                let selected = item == active;
                let id = item.nav_id();
                let icon_color = if selected {
                    colors.accent_text
                } else {
                    colors.text_secondary
                };
                let row = div()
                    .id(id)
                    .debug_selector(move || id.to_owned())
                    .role(Role::Tab)
                    .aria_label(item.label())
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .h(px(ControlMetrics::CONTROL_HEIGHT))
                    .px(px(Spacing::SM))
                    .rounded(px(ControlMetrics::RADIUS_SM))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_settings_section(item, cx);
                    }))
                    .child(item.icon().element(14.0, icon_color))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(typography.body))
                            .font_weight(if selected {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(colors.text_primary)
                            .child(item.label()),
                    );
                let base = if selected {
                    colors.surface_selected
                } else {
                    colors.surface_elevated
                };
                motion::HoverRow::new(row, base, colors.surface_hover)
            }))
    }

    fn settings_card(&self) -> Div {
        let colors = self.theme.colors;
        div()
            .flex()
            .flex_col()
            .gap(px(Spacing::SM))
            .p(px(Spacing::MD))
            .rounded(px(ControlMetrics::RADIUS_MD))
            .bg(colors.surface_elevated)
            .border_1()
            .border_color(colors.border_subtle)
    }

    fn settings_row_header(
        &self,
        title: &'static str,
        description: impl Into<SharedString>,
    ) -> Div {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .min_w_0()
            .child(
                div()
                    .text_size(px(typography.body))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.text_primary)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(typography.caption))
                    .text_color(colors.text_secondary)
                    .child(description.into()),
            )
    }

    fn render_settings_section(
        &self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match section {
            SettingsSection::GitHub => self.render_settings_github(cx).into_any_element(),
            SettingsSection::Appearance => self.render_settings_appearance(cx).into_any_element(),
            SettingsSection::Diff => self.render_settings_diff(cx).into_any_element(),
            SettingsSection::Cloning => self.render_settings_cloning(cx).into_any_element(),
            SettingsSection::Git => self.render_settings_git().into_any_element(),
            SettingsSection::Shortcuts => self.render_settings_shortcuts().into_any_element(),
            SettingsSection::About => self.render_settings_about().into_any_element(),
        }
    }

    fn render_settings_github(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_settings_github_account(cx)
    }

    fn render_settings_github_account(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let (status_title, status_detail, badge, action_row): (
            SharedString,
            SharedString,
            Option<StatusBadge>,
            Div,
        ) = match &self.github.account {
            Account::SignedOut => (
                "Connect to GitHub".into(),
                "Sign in to view pull requests, CI checks and clone your GitHub repositories."
                    .into(),
                Some(StatusBadge::new("Not connected", StatusTone::Muted, theme)),
                div().child(
                    Button::new("settings-github-connect", "Connect GitHub", theme)
                        .leading_icon(Icon::LogIn)
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.connect_github_from_settings(window, cx);
                        })),
                ),
            ),
            Account::Restoring => (
                "Checking saved sign-in…".into(),
                "Verifying your token in Windows Credential Manager.".into(),
                Some(StatusBadge::new("Checking", StatusTone::Accent, theme)),
                div(),
            ),
            Account::SignedIn { login, .. } => {
                let (title, detail, badge) = match login {
                    Some(name) => (
                        SharedString::from(format!("Signed in as {name}")),
                        "Connected to github.com for pull requests, checks and repository cloning."
                            .into(),
                        StatusBadge::new("Connected", StatusTone::Success, theme),
                    ),
                    None => (
                        "Signed in (GitHub unreachable)".into(),
                        "Your token is saved locally, but GitHub could not be reached.".into(),
                        StatusBadge::new("Offline", StatusTone::Warning, theme),
                    ),
                };
                let mut actions = div().flex().items_center().gap(px(Spacing::SM));
                if login.is_none() {
                    actions = actions.child(
                        Button::new("settings-github-retry", "Retry", theme)
                            .leading_icon(Icon::RefreshCw)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.retry_github_account(cx);
                            })),
                    );
                }
                actions = actions.child(
                    Button::new("settings-github-sign-out", "Sign Out", theme)
                        .leading_icon(Icon::LogOut)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_github_sign_out(window, cx);
                        })),
                );
                (title, detail, Some(badge), actions)
            }
        };

        self.settings_card()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::SM))
                    .child(
                        div()
                            .text_size(px(typography.body))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text_primary)
                            .child(status_title),
                    )
                    .children(badge),
            )
            .child(
                div()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child(status_detail),
            )
            .child(action_row)
    }

    fn render_settings_appearance(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let current = self.theme_preference;

        let selector = SegmentedControl::new(
            "settings-theme",
            vec![
                SegmentItem::new(
                    "settings-theme-system",
                    ThemePreference::System.label(),
                    current == ThemePreference::System,
                    cx.listener(|this, _, _, cx| {
                        this.set_theme_preference(ThemePreference::System, cx);
                    }),
                ),
                SegmentItem::new(
                    "settings-theme-dark",
                    ThemePreference::Dark.label(),
                    current == ThemePreference::Dark,
                    cx.listener(|this, _, _, cx| {
                        this.set_theme_preference(ThemePreference::Dark, cx);
                    }),
                ),
                SegmentItem::new(
                    "settings-theme-light",
                    ThemePreference::Light.label(),
                    current == ThemePreference::Light,
                    cx.listener(|this, _, _, cx| {
                        this.set_theme_preference(ThemePreference::Light, cx);
                    }),
                ),
            ],
            theme,
        );

        self.settings_card()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::MD))
                    .child(self.settings_row_header(
                        "Theme",
                        "Follow Windows appearance or choose warm charcoal dark or warm parchment light.",
                    ))
                    .child(selector),
            )
    }

    fn render_settings_diff(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let mode = self.diff_view_mode;
        let syntax = self.services.syntax_highlighting;

        let layout_control = SegmentedControl::new(
            "settings-diff-mode",
            vec![
                SegmentItem::new(
                    "settings-diff-unified",
                    DiffViewMode::Unified.label(),
                    mode == DiffViewMode::Unified,
                    cx.listener(|this, _, _, cx| {
                        this.set_diff_view_mode(DiffViewMode::Unified, cx);
                    }),
                ),
                SegmentItem::new(
                    "settings-diff-split",
                    DiffViewMode::Split.label(),
                    mode == DiffViewMode::Split,
                    cx.listener(|this, _, _, cx| {
                        this.set_diff_view_mode(DiffViewMode::Split, cx);
                    }),
                ),
            ],
            theme,
        );

        let syntax_control = SegmentedControl::new(
            "settings-syntax",
            vec![
                SegmentItem::new(
                    "settings-syntax-on",
                    "On",
                    syntax,
                    cx.listener(|this, _, _, cx| {
                        this.set_syntax_highlighting(true, cx);
                    }),
                ),
                SegmentItem::new(
                    "settings-syntax-off",
                    "Off",
                    !syntax,
                    cx.listener(|this, _, _, cx| {
                        this.set_syntax_highlighting(false, cx);
                    }),
                ),
            ],
            theme,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(Spacing::MD))
            .child(
                self.settings_card().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(Spacing::MD))
                        .child(self.settings_row_header(
                            "Default diff layout",
                            "Show changes inline (Unified) or side by side (Split).",
                        ))
                        .child(layout_control),
                ),
            )
            .child(
                self.settings_card().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(Spacing::MD))
                        .child(self.settings_row_header(
                            "Syntax highlighting",
                            "Colorize code tokens in unified and split diff views.",
                        ))
                        .child(syntax_control),
                ),
            )
    }

    fn render_settings_cloning(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let folder = self.services.default_clone_dir.as_ref().map_or_else(
            || "Not configured".to_owned(),
            |path| gittsu_core::model::format_display_path(path),
        );

        self.settings_card()
            .child(self.settings_row_header(
                "Default clone folder",
                "New clones derive their destination path inside this directory.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .child(
                        div()
                            .debug_selector(|| "settings-clone-dir".to_owned())
                            .flex_1()
                            .min_w_0()
                            .px(px(Spacing::SM))
                            .py(px(Spacing::XS))
                            .rounded(px(ControlMetrics::RADIUS_SM))
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border_subtle)
                            .truncate()
                            .text_size(px(typography.secondary))
                            .text_color(colors.text_primary)
                            .child(folder),
                    )
                    .child(
                        Button::new("settings-choose-clone-dir", "Choose…", theme)
                            .leading_icon(Icon::FolderOpen)
                            .disabled(self.services.pick_folder.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pick_default_clone_dir(cx);
                            })),
                    ),
            )
    }

    fn render_settings_git(&self) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        let (git_status, git_badge) = match &self.services.git_version {
            Some(version) => (
                format!("git {version}"),
                StatusBadge::new("Available", StatusTone::Success, theme),
            ),
            None if self.git_operations_available() => (
                "System Git executable detected".to_owned(),
                StatusBadge::new("Available", StatusTone::Success, theme),
            ),
            None => (
                "No supported Git executable (>= 2.30) found on PATH. Running read-only."
                    .to_owned(),
                StatusBadge::new("Read-only", StatusTone::Warning, theme),
            ),
        };

        let repo_detail = self.state.snapshot().map_or_else(
            || "No repository currently open.".to_owned(),
            |snap| {
                format!(
                    "{} ({}) · {}",
                    snap.summary.name,
                    snap.branch.display_name(),
                    gittsu_core::model::format_display_path(&snap.summary.path)
                )
            },
        );

        div()
            .flex()
            .flex_col()
            .gap(px(Spacing::MD))
            .child(
                self.settings_card()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(Spacing::SM))
                            .child(
                                div()
                                    .text_size(px(typography.body))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.text_primary)
                                    .child("Git executable"),
                            )
                            .child(git_badge),
                    )
                    .child(
                        div()
                            .text_size(px(typography.secondary))
                            .text_color(colors.text_secondary)
                            .child(git_status),
                    ),
            )
            .child(
                self.settings_card()
                    .child(self.settings_row_header("Active repository", repo_detail)),
            )
    }

    fn render_settings_shortcuts(&self) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        self.settings_card()
            .children(KEYBOARD_SHORTCUTS.into_iter().map(|(action, keys)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::MD))
                    .py(px(Spacing::XS))
                    .border_b_1()
                    .border_color(colors.border_subtle)
                    .child(
                        div()
                            .text_size(px(typography.secondary))
                            .text_color(colors.text_primary)
                            .child(action),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(Spacing::SM))
                            .py(px(2.0))
                            .rounded(px(ControlMetrics::RADIUS_SM))
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border)
                            .text_size(px(typography.caption))
                            .text_color(colors.text_secondary)
                            .child(keys),
                    )
            }))
    }

    fn render_settings_about(&self) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;

        div()
            .flex()
            .flex_col()
            .gap(px(Spacing::MD))
            .child(
                self.settings_card().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(Spacing::MD))
                        .child(GittsuMark::new().size(40.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(typography.app_title))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(colors.text_primary)
                                        .child(format!("gittsu {}", env!("CARGO_PKG_VERSION"))),
                                )
                                .child(
                                    div()
                                        .text_size(px(typography.secondary))
                                        .text_color(colors.text_secondary)
                                        .child("Fast, lightweight native Git client for Windows."),
                                ),
                        ),
                ),
            )
            .child(
                self.settings_card().child(self.settings_row_header(
                    "Privacy and data storage",
                    "gittsu collects zero telemetry. Local repository reads stay in-process, and \
                     GitHub API requests are sent only while signed in on repositories mapped to \
                     github.com. Settings and recent repositories are stored in your local app data \
                     folder, and your GitHub token is stored in Windows Credential Manager.",
                )),
            )
    }
}
