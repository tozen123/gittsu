//! GitHub controls: the sign-in dialog, the pull request badge, branch-menu links, the
//! application-menu account rows and the clone picker. Rendering reads prepared state only.

use gittsu_core::{CheckState, is_default_branch};
use gittsu_ui::{
    Button, ButtonVariant, ChecksTone, ControlMetrics, Dialog, Icon, IconButton, PullRequestBadge,
    Spacing, StatusBadge, StatusTone,
};
use gpui::{AnyElement, Context, IntoElement, Role, SharedString, div, prelude::*, px};

use super::{Account, PullFailureKind, PullStatus, RepoList, SignInStep};
use crate::workspace::WorkspaceView;
use crate::workspace::status_bar::format_relative_elapsed;

/// Height of one row in the clone picker.
const PICKER_ROW_HEIGHT: f32 = 40.0;
/// Rows shown before the picker scrolls.
const PICKER_ROWS: u16 = 5;

const fn checks_tone(state: CheckState) -> ChecksTone {
    match state {
        CheckState::None => ChecksTone::None,
        CheckState::Pending => ChecksTone::Pending,
        CheckState::Success => ChecksTone::Passed,
        CheckState::Failure => ChecksTone::Failed,
    }
}

impl WorkspaceView {
    /// Toolbar badge for the branch's open pull request, signed-out prompt, or failure note.
    pub(in crate::workspace) fn render_pull_request_badge(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let link = self.active_github_link()?;
        if matches!(self.github.account, Account::SignedOut) && link.repo.is_some() {
            return Some(
                Button::new("toolbar-github-sign-in", "Sign in to see PRs", self.theme)
                    .leading_icon(Icon::GitPullRequest)
                    .variant(ButtonVariant::Subtle)
                    .compact()
                    .blocked_by(
                        self.dialog
                            .is_some()
                            .then_some("Close the open dialog first"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_github_sign_in(window, cx);
                    }))
                    .into_any_element(),
            );
        }
        match &link.pull {
            PullStatus::Open { pull, checks } => {
                let url = pull.url.clone();
                Some(
                    PullRequestBadge::new(
                        "toolbar-pull-request",
                        pull.number,
                        checks_tone(*checks),
                        self.theme,
                    )
                    .title(pull.title.clone())
                    .draft(pull.draft)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_in_browser(&url, cx);
                    }))
                    .into_any_element(),
                )
            }
            PullStatus::Failed { kind, message } => {
                let compact_label: SharedString = match kind {
                    PullFailureKind::RateLimited => message.split("Resets in ").nth(1).map_or_else(
                        || "Rate limited".into(),
                        |tail| format!("Rate limited · {}", tail.trim_end_matches('.')).into(),
                    ),
                    PullFailureKind::NotFound => "No PR access".into(),
                    PullFailureKind::Forbidden => "PR permission needed".into(),
                    PullFailureKind::Other => "GitHub unavailable".into(),
                };
                let tooltip_detail = message.clone();
                let tooltip_theme = self.theme;
                Some(
                    div()
                        .id("toolbar-pull-request-error")
                        .debug_selector(|| "toolbar-pull-request-error".to_owned())
                        .role(Role::Button)
                        .aria_label(format!(
                            "Pull request status unavailable. {message}. Click to retry."
                        ))
                        .tooltip(move |_window, cx| {
                            cx.new(|_| PullStatusTooltip {
                                detail: tooltip_detail.clone(),
                                theme: tooltip_theme,
                            })
                            .into()
                        })
                        .flex()
                        .items_center()
                        .gap(px(Spacing::XS))
                        .h(px(ControlMetrics::COMPACT_CONTROL_HEIGHT))
                        .px(px(Spacing::XS))
                        .rounded(px(ControlMetrics::RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(self.theme.colors.surface_hover))
                        .text_size(px(self.theme.typography.secondary))
                        .text_color(self.theme.colors.text_muted)
                        .child(Icon::CircleAlert.element(14.0, self.theme.colors.text_muted))
                        .child(compact_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_github_link(true, cx);
                        }))
                        .into_any_element(),
                )
            }
            PullStatus::Hidden | PullStatus::Loading | PullStatus::NoPullRequest => None,
        }
    }

    /// `Open on GitHub` and `Create Pull Request` in the branch menu. Both open the browser
    /// and need no sign-in, only a remote that maps to GitHub.
    pub(in crate::workspace) fn render_github_branch_actions(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let link = self.active_github_link()?;
        let repo = link.repo.as_ref()?;
        let forge = self.services.forge.as_ref()?;
        let web = forge.client.web_base();
        let theme = self.theme;
        let colors = theme.colors;
        let branch_page = match (&link.key.head, link.key.published) {
            (Some(head), true) => repo.branch_url(web, head),
            _ => repo.web_url(web),
        };
        let mut actions = div()
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .mt(px(Spacing::XS))
            .pt(px(Spacing::XS))
            .border_t_1()
            .border_color(colors.border_subtle)
            .child(
                Button::new("branch-menu-open-github", "Open on GitHub", theme)
                    .leading_icon(Icon::ExternalLink)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_in_browser(&branch_page, cx);
                    })),
            );
        if let PullStatus::Open { pull, checks } = &link.pull {
            actions = actions.child(self.render_branch_open_pull_request(pull, *checks, cx));
        } else if let Some(head) = link
            .key
            .head
            .as_ref()
            .filter(|head| link.key.branch.is_some() && !is_default_branch(head))
        {
            let compare = match &link.upstream_repo {
                Some(upstream) => upstream.fork_compare_url(web, &repo.owner, head),
                None => repo.compare_url(web, head),
            };
            actions = actions.child(self.render_branch_create_pull_request(
                compare,
                link.key.published,
                cx,
            ));
        }
        Some(actions.into_any_element())
    }

    fn render_branch_open_pull_request(
        &self,
        pull: &gittsu_core::PullRequest,
        checks: CheckState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let url = pull.url.clone();
        let check_badge = match checks {
            CheckState::None => None,
            CheckState::Pending => {
                Some(StatusBadge::new("Checks running", StatusTone::Muted, theme))
            }
            CheckState::Success => Some(StatusBadge::new(
                "Checks passed",
                StatusTone::Success,
                theme,
            )),
            CheckState::Failure => {
                Some(StatusBadge::new("Checks failed", StatusTone::Danger, theme))
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new(
                    "branch-menu-open-pull-request",
                    format!("Open Pull Request #{}", pull.number),
                    theme,
                )
                .leading_icon(Icon::GitPullRequest)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_in_browser(&url, cx);
                })),
            )
            .when(pull.draft || check_badge.is_some(), |el| {
                el.child(
                    div()
                        .debug_selector(|| "branch-menu-pr-meta".to_owned())
                        .flex()
                        .items_center()
                        .gap(px(Spacing::XS))
                        .pl(px(Spacing::XL))
                        .when(pull.draft, |row| {
                            row.child(StatusBadge::new("Draft", StatusTone::Muted, theme))
                        })
                        .children(check_badge),
                )
            })
    }

    fn render_branch_create_pull_request(
        &self,
        compare: String,
        published: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                Button::new(
                    "branch-menu-create-pull-request",
                    "Create Pull Request",
                    theme,
                )
                .leading_icon(Icon::GitPullRequest)
                .variant(ButtonVariant::Subtle)
                .full_width()
                .blocked_by((!published).then_some("Publish the branch first"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_in_browser(&compare, cx);
                })),
            )
            .when(!published, |el| {
                el.child(
                    div()
                        .debug_selector(|| "branch-menu-publish-hint".to_owned())
                        .pl(px(Spacing::XL))
                        .text_size(px(theme.typography.caption))
                        .text_color(theme.colors.text_muted)
                        .child("Publish the branch first"),
                )
            })
    }

    /// Account rows of the application menu.
    pub(in crate::workspace) fn render_github_menu_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.github_enabled() {
            return None;
        }
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let heading = div()
            .px(px(Spacing::SM))
            .pt(px(Spacing::XS))
            .pb(px(Spacing::XS))
            .text_size(px(typography.caption))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(colors.text_muted)
            .child("GitHub");
        let body: AnyElement = match &self.github.account {
            Account::SignedOut => {
                Button::new("app-menu-github-sign-in", "Sign in to GitHub…", theme)
                    .leading_icon(Icon::LogIn)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .blocked_by(
                        self.dialog
                            .is_some()
                            .then_some("Close the open dialog first"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_github_sign_in(window, cx);
                    }))
                    .into_any_element()
            }
            Account::Restoring => {
                Button::new("app-menu-github-restoring", "Checking sign-in…", theme)
                    .leading_icon(Icon::LogIn)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .disabled(true)
                    .into_any_element()
            }
            Account::SignedIn { login, .. } => self
                .render_github_signed_in_menu(login.as_ref(), cx)
                .into_any_element(),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(Spacing::XS))
                .child(
                    div()
                        .my(px(Spacing::XS))
                        .h(px(1.0))
                        .bg(colors.border_subtle),
                )
                .child(heading)
                .child(body)
                .into_any_element(),
        )
    }

    fn render_github_signed_in_menu(
        &self,
        login: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        div()
            .flex()
            .flex_col()
            .gap(px(Spacing::XS))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(Spacing::XS))
                    .px(px(Spacing::SM))
                    .child(
                        div()
                            .debug_selector(|| "app-menu-github-account".to_owned())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme.typography.secondary))
                            .text_color(colors.text_secondary)
                            .child(match login {
                                Some(login) => SharedString::from(format!("Signed in as {login}")),
                                None => "GitHub is unreachable".into(),
                            }),
                    )
                    .when(login.is_none(), |row| {
                        row.child(
                            Button::new("app-menu-github-retry", "Retry", theme)
                                .variant(ButtonVariant::Subtle)
                                .compact()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.retry_github_account(cx);
                                })),
                        )
                    }),
            )
            .child(
                Button::new("app-menu-github-sign-out", "Sign Out", theme)
                    .leading_icon(Icon::LogOut)
                    .variant(ButtonVariant::Subtle)
                    .full_width()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request_github_sign_out(window, cx);
                    })),
            )
    }

    /// The device-flow dialog.
    pub(in crate::workspace) fn render_github_sign_in(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let status = |text: &'static str| {
            div()
                .debug_selector(|| "github-sign-in-status".to_owned())
                .flex()
                .items_center()
                .gap(px(Spacing::SM))
                .text_size(px(typography.secondary))
                .text_color(colors.text_secondary)
                .child(Icon::LoaderCircle.element(Spacing::LG, colors.accent_text))
                .child(text)
        };
        let mut dialog = Dialog::new("github-sign-in-dialog", "Sign in to GitHub", theme)
            .width(460.0)
            .description(
                "GitHub shows a code to approve gittsu. gittsu requests the repo scope, which \
                 private pull requests and checks require. GitHub grants that scope write access \
                 too, but gittsu only reads. The token is kept in Windows Credential Manager.",
            )
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }));
        match &self.github.sign_in {
            None | Some(SignInStep::Requesting) => {
                dialog = dialog.body(status("Asking GitHub for a code…"));
            }
            Some(SignInStep::Waiting {
                user_code, copied, ..
            }) => {
                dialog = dialog
                    .body(self.render_github_code(user_code))
                    .body(status("Waiting for approval on GitHub…"))
                    .action(
                        Button::new(
                            "github-copy-code",
                            if *copied { "Copied" } else { "Copy Code" },
                            theme,
                        )
                        .leading_icon(if *copied { Icon::Check } else { Icon::Copy })
                        .focus_handle(self.choose_focus.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.copy_github_code(cx))),
                    )
                    .action(
                        Button::new("github-open-verification", "Open GitHub", theme)
                            .leading_icon(Icon::ExternalLink)
                            .variant(ButtonVariant::Primary)
                            .focus_handle(self.confirm_focus.clone())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_github_verification(cx);
                            })),
                    );
            }
            Some(SignInStep::Finishing) => {
                dialog = dialog.body(status("Finishing sign-in…"));
            }
            Some(SignInStep::Failed(message)) => {
                dialog = dialog
                    .body(div().children(self.render_dialog_error(Some(message.clone()))))
                    .action(
                        Button::new("github-sign-in-retry", "Try Again", theme)
                            .variant(ButtonVariant::Primary)
                            .focus_handle(self.confirm_focus.clone())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_device_flow(cx);
                                cx.notify();
                            })),
                    );
            }
        }
        dialog.action(
            Button::new("github-sign-in-cancel", "Cancel", theme)
                .focus_handle(self.cancel_focus.clone())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_dialog(cx);
                })),
        )
    }

    /// The device code, large enough to copy by eye.
    fn render_github_code(&self, user_code: &SharedString) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(Spacing::SM))
            .p(px(Spacing::MD))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .bg(colors.background)
            .border_1()
            .border_color(colors.border_subtle)
            .child(
                div()
                    .text_size(px(typography.secondary))
                    .text_color(colors.text_secondary)
                    .child("Enter this code on GitHub"),
            )
            .child(
                div()
                    .id("github-user-code")
                    .debug_selector(|| "github-user-code".to_owned())
                    .aria_label(format!("Code {user_code}"))
                    .text_size(px(typography.app_title))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.text_primary)
                    .child(user_code.clone()),
            )
    }

    /// Repositories of the signed-in account in the clone dialog.
    pub(in crate::workspace) fn render_github_picker(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.github.is_signed_in() {
            return None;
        }
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;
        let note = |id: &'static str, text: SharedString| {
            div()
                .debug_selector(move || id.to_owned())
                .py(px(Spacing::XS))
                .text_size(px(typography.secondary))
                .text_color(colors.text_secondary)
                .child(text)
        };
        let list: AnyElement = match &self.github.repos {
            RepoList::Idle | RepoList::Loading => {
                note("github-repos-loading", "Loading your repositories…".into()).into_any_element()
            }
            RepoList::Failed(message) => {
                note("github-repos-error", message.clone()).into_any_element()
            }
            RepoList::Loaded { shown, .. } if shown.is_empty() => {
                note("github-repos-empty", "No matching repositories".into()).into_any_element()
            }
            RepoList::Loaded { shown, .. } => {
                let rows = u16::try_from(shown.len())
                    .unwrap_or(PICKER_ROWS)
                    .min(PICKER_ROWS);
                gpui::uniform_list(
                    "github-repos",
                    shown.len(),
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        let RepoList::Loaded { all, shown, .. } = &view.github.repos else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|row| {
                                let index = *shown.get(row)?;
                                let repo = all.get(index)?;
                                Some(view.render_github_repo_row(row, index, repo, cx))
                            })
                            .collect()
                    }),
                )
                .h(px(f32::from(rows) * PICKER_ROW_HEIGHT))
                .w_full()
                .into_any_element()
            }
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(Spacing::XS))
                .child(self.render_github_picker_header(cx))
                .child(
                    div()
                        .debug_selector(|| "github-repos-filter".to_owned())
                        .child(self.inputs.github_filter.clone()),
                )
                .child(
                    div()
                        .rounded(px(ControlMetrics::RADIUS_SM))
                        .border_1()
                        .border_color(colors.border_subtle)
                        .px(px(Spacing::XS))
                        .child(list),
                )
                .into_any_element(),
        )
    }

    fn render_github_picker_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let loaded_caption = match &self.github.repos {
            RepoList::Loaded { loaded_at, .. } => Some(format!(
                "Loaded {}",
                format_relative_elapsed(loaded_at.elapsed())
            )),
            _ => None,
        };
        let is_loading = matches!(self.github.repos, RepoList::Loading);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(Spacing::SM))
            .child(self.render_field_label("Your GitHub repositories"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::XS))
                    .when_some(loaded_caption, |el, caption| {
                        el.child(
                            div()
                                .debug_selector(|| "github-repos-loaded-at".to_owned())
                                .text_size(px(theme.typography.caption))
                                .text_color(theme.colors.text_muted)
                                .child(caption),
                        )
                    })
                    .child(
                        IconButton::new(
                            "github-repos-refresh",
                            if is_loading {
                                Icon::LoaderCircle
                            } else {
                                Icon::RefreshCw
                            },
                            "Refresh GitHub repositories",
                            theme,
                        )
                        .disabled(is_loading)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_github_repositories(true, cx);
                        })),
                    ),
            )
    }

    fn render_github_repo_row(
        &self,
        row: usize,
        index: usize,
        repo: &gittsu_core::ForgeRepository,
        cx: &mut Context<Self>,
    ) -> gittsu_ui::motion::HoverRow {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        let id = format!("github-repo-{row}");
        let debug_id = id.clone();
        let label = if repo.private {
            format!("{}, private", repo.full_name)
        } else {
            repo.full_name.clone()
        };
        let element = div()
            .id(SharedString::from(id))
            .debug_selector(move || debug_id.clone())
            .role(Role::ListItem)
            .aria_label(label)
            .h(px(PICKER_ROW_HEIGHT))
            .px(px(Spacing::SM))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .flex()
            .flex_col()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.choose_github_repository(index, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::XS))
                    .text_size(px(typography.body))
                    .text_color(colors.text_primary)
                    .child(div().min_w_0().truncate().child(repo.full_name.clone()))
                    .when(repo.private, |el| {
                        el.child(Icon::Lock.element(12.0, colors.text_muted))
                    }),
            )
            .when_some(repo.description.clone(), |el, text| {
                el.child(
                    div()
                        .truncate()
                        .text_size(px(typography.caption))
                        .text_color(colors.text_muted)
                        .child(text),
                )
            });
        gittsu_ui::motion::HoverRow::new(element, colors.surface_elevated, colors.surface_hover)
    }

    /// Confirmation dialog before removing the saved GitHub sign-in.
    pub(in crate::workspace) fn render_github_sign_out_confirm(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let account_note = match &self.github.account {
            Account::SignedIn {
                login: Some(login), ..
            } => format!(
                "You are signed in as {login}. Signing out removes your saved token from \
                 Windows Credential Manager and hides pull request status until you sign in again."
            ),
            _ => "Signing out removes your saved token from Windows Credential Manager and hides \
                  pull request status until you sign in again."
                .to_owned(),
        };

        Dialog::new("github-sign-out-dialog", "Sign out of GitHub?", theme)
            .width(440.0)
            .description(account_note)
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.close_dialog(cx);
            }))
            .action(
                Button::new("github-sign-out-cancel", "Cancel", theme)
                    .focus_handle(self.cancel_focus.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_dialog(cx);
                    })),
            )
            .action(
                Button::new("github-sign-out-confirm", "Sign Out", theme)
                    .leading_icon(Icon::LogOut)
                    .variant(ButtonVariant::Danger)
                    .focus_handle(self.confirm_focus.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_github_sign_out(cx);
                    })),
            )
    }
}

struct PullStatusTooltip {
    detail: SharedString,
    theme: gittsu_ui::Theme,
}

impl gpui::Render for PullStatusTooltip {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;
        let typography = self.theme.typography;
        div()
            .max_w(px(340.0))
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
                    .text_color(colors.text_primary)
                    .child(self.detail.clone()),
            )
            .child(
                div()
                    .text_size(px(typography.caption))
                    .text_color(colors.text_muted)
                    .child("Click to retry."),
            )
    }
}
