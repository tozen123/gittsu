//! Compact bottom status bar showing branch, working-tree counts, and recent Git activity.

use gittsu_ui::motion;
use gpui::AnimationExt;
use std::time::{Duration, Instant};

use gittsu_core::{BranchState, Tracking};
use gittsu_ui::{Button, ButtonVariant, ControlMetrics, Icon, NoticeTone, Spacing};
use gpui::{Context, IntoElement, SharedString, div, prelude::*, px};

use super::{OperationKind, WorkspaceView};

/// How often the status bar refreshes relative timestamps (for example `just now` -> `1m ago`).
const STATUS_TICK_INTERVAL: Duration = Duration::from_secs(30);

/// Last completed repository action shown in the bottom status bar.
#[derive(Debug, Clone)]
pub(super) struct StatusActivity {
    pub(super) verb: SharedString,
    pub(super) completed_at: Instant,
}

impl StatusActivity {
    pub(super) fn now(verb: impl Into<SharedString>) -> Self {
        Self {
            verb: verb.into(),
            completed_at: Instant::now(),
        }
    }

    pub(super) fn format_at(&self, now: Instant) -> String {
        let elapsed = now.saturating_duration_since(self.completed_at);
        format!("{} {}", self.verb, format_relative_elapsed(elapsed))
    }
}

/// Formats an elapsed duration into a concise relative status suffix (`just now`, `2m ago`, etc.).
#[must_use]
pub(super) fn format_relative_elapsed(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        return "just now".to_owned();
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m ago");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h ago");
    }
    let days = hours / 24;
    format!("{days}d ago")
}

/// Human-readable completed verb recorded in the status bar for each [`OperationKind`].
#[must_use]
pub(super) const fn activity_verb_for_operation(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::OpenConflict => "Opened in IDE",
        OperationKind::ResolveConflict => "Staged resolution",
        OperationKind::Stage => "Staged",
        OperationKind::Unstage => "Unstaged",
        OperationKind::Hunk => "Updated hunk",
        OperationKind::Discard => "Discarded changes",
        OperationKind::Commit => "Committed",
        OperationKind::CreateBranch => "Created branch",
        OperationKind::SwitchBranch => "Switched branch",
        OperationKind::Fetch => "Fetched",
        OperationKind::Pull => "Pulled",
        OperationKind::Push => "Pushed",
        OperationKind::Clone => "Cloned",
        OperationKind::Ignore => "Updated .gitignore",
        OperationKind::AmendCommit => "Amended",
        OperationKind::RevertCommit => "Reverted",
        OperationKind::CherryPick => "Cherry-picked",
        OperationKind::UndoCommit => "Undid commit",
        OperationKind::CreateTag => "Tagged",
        OperationKind::CheckoutCommit => "Checked out",
    }
}

impl WorkspaceView {
    /// Returns the current activity status string shown in the bottom status bar.
    #[must_use]
    pub fn status_bar_message(&self) -> String {
        self.status_bar_message_at(Instant::now())
    }

    pub(super) fn status_bar_message_at(&self, now: Instant) -> String {
        if let Some(op) = &self.operation {
            if let Some(progress) = &op.progress
                && !progress.phase.is_empty()
            {
                return format!("{} · {progress}", op.label);
            }
            return op.label.to_string();
        }
        if self.state.load_state().error().is_some() {
            return "Repository load failed".to_owned();
        }
        if let Some(notice) = self
            .notice
            .as_ref()
            .filter(|n| n.tone != NoticeTone::Success)
        {
            return notice.title.to_string();
        }
        if self.state.load_state().is_loading() {
            return "Refreshing repository…".to_owned();
        }
        if let Some(activity) = &self.last_activity {
            return activity.format_at(now);
        }
        if self.state.snapshot().is_some() {
            "Ready".to_owned()
        } else {
            "No repository open".to_owned()
        }
    }

    pub(super) fn record_activity(
        &mut self,
        repo_id: &gittsu_core::RepositoryId,
        verb: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let activity = StatusActivity::now(verb);
        if self.active_repo_id.as_ref() == Some(repo_id) {
            self.last_activity = Some(activity);
            self.ensure_status_tick(cx);
        } else {
            self.sessions.activities.insert(repo_id.clone(), activity);
        }
    }

    pub(super) fn ensure_status_tick(&mut self, cx: &mut Context<Self>) {
        if self.status_tick_task.is_some() {
            return;
        }
        self.status_tick_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_TICK_INTERVAL).await;
                let keep_going = this
                    .update(cx, |view, cx| {
                        if view.last_activity.is_none() {
                            view.status_tick_task = None;
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn status_bar_tree_summary(&self) -> (String, gpui::Hsla) {
        let colors = self.theme.colors;
        if self.state.load_state().error().is_some() {
            return (String::new(), colors.text_secondary);
        }
        let Some(snapshot) = self.state.snapshot() else {
            return (String::new(), colors.text_muted);
        };
        let total = snapshot.changed_file_count();
        let counts = self.state.counts();
        if counts.conflicts > 0 {
            let suffix = if counts.conflicts == 1 { "" } else { "s" };
            (
                format!("{} conflict{suffix}", counts.conflicts),
                colors.diff_removed_foreground,
            )
        } else if total == 0 {
            ("Clean".to_owned(), colors.diff_added_foreground)
        } else if counts.staged > 0 {
            (
                format!("{total} changed · {} staged", counts.staged),
                colors.text_secondary,
            )
        } else {
            let suffix = if total == 1 { "" } else { "s" };
            (
                format!("{total} changed file{suffix}"),
                colors.text_secondary,
            )
        }
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let colors = theme.colors;
        let typography = theme.typography;

        let snapshot = self.state.snapshot();
        let branch_label = snapshot.map_or_else(
            || {
                self.active_repository()
                    .map_or_else(|| "No repository".to_owned(), |repo| repo.name.clone())
            },
            |snap| snap.branch.display_name(),
        );
        let ahead_behind =
            snapshot.and_then(|snap| match (&snap.branch.state, snap.branch.tracking) {
                (
                    BranchState::Named {
                        upstream: Some(upstream),
                        ahead,
                        behind,
                        ..
                    },
                    Tracking::Known,
                ) if *ahead > 0 || *behind > 0 => {
                    Some(format!("{upstream} ? {ahead} ahead, {behind} behind"))
                }
                (_, Tracking::Unknown | Tracking::Capped) => Some(snap.branch.sync_label()),
                _ => None,
            });
        let (tree_label, tree_color) = self.status_bar_tree_summary();

        div()
            .id("workspace-status-bar")
            .debug_selector(|| "workspace-status-bar".to_owned())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(ControlMetrics::STATUS_BAR_HEIGHT))
            .px(px(Spacing::MD))
            .gap(px(Spacing::MD))
            .bg(colors.surface_elevated)
            .border_t_1()
            .border_color(colors.border)
            .text_size(px(typography.caption))
            .text_color(colors.text_secondary)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::SM))
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(Spacing::XS))
                            .text_color(colors.text_primary)
                            .child(Icon::GitBranch.element(12.0, colors.text_secondary))
                            .min_w_0()
                            .id("status-branch")
                            .aria_label(branch_label.clone())
                            .child(div().min_w_0().truncate().child(branch_label)),
                    )
                    .when_some(ahead_behind, |el, sync_counts| {
                        el.child(div().text_color(colors.accent_text).child(sync_counts))
                    })
                    .when(!tree_label.is_empty(), |el| {
                        el.child(div().text_color(colors.text_muted).child("·"))
                            .child(div().text_color(tree_color).child(tree_label))
                    }),
            )
            .child(self.render_status_bar_right(cx))
    }

    fn render_status_bar_right(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;
        let activity_text = self.status_bar_message();
        let is_busy = self.operation.is_some() || self.state.load_state().is_loading();
        let feedback = self
            .notice
            .as_ref()
            .filter(|notice| notice.tone != NoticeTone::Success);
        let failed = self.operation.is_none()
            && (self.state.load_state().error().is_some()
                || feedback.is_some_and(|notice| notice.tone == NoticeTone::Error));
        let activity_icon = if failed {
            Icon::CircleAlert
        } else if is_busy {
            Icon::LoaderCircle
        } else if feedback.is_none() && self.last_activity.is_some() {
            Icon::CircleCheck
        } else {
            Icon::Info
        };
        let state = if failed {
            "failed"
        } else if self.operation.is_some() {
            "operation"
        } else {
            "idle"
        };
        let activity_color = if failed {
            colors.diff_removed_foreground
        } else if is_busy {
            colors.accent_text
        } else {
            colors.text_secondary
        };

        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(Spacing::SM))
            .child(
                div()
                    .id("status-bar-activity")
                    .debug_selector(|| "status-bar-activity".to_owned())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(Spacing::XS))
                    .text_color(activity_color)
                    .child(activity_icon.element(12.0, activity_color))
                    .aria_label(activity_text.clone())
                    .child(div().min_w_0().truncate().child(activity_text))
                    .with_animation(state, motion::reveal(motion::SETTLE), |el, t| {
                        el.opacity(0.94 + 0.06 * t)
                    }),
            )
            .when_some(feedback, |el, notice| {
                el.child(
                    Button::new(
                        "notice-toggle-details",
                        if notice.show_detail {
                            "Hide details"
                        } else {
                            "Details"
                        },
                        self.theme,
                    )
                    .compact()
                    .variant(ButtonVariant::Subtle)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_notice_detail(cx))),
                )
                .child(
                    Button::new("notice-dismiss", "Dismiss", self.theme)
                        .compact()
                        .variant(ButtonVariant::Subtle)
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_notice(cx))),
                )
            })
            .when(self.services.git_operations.is_none(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(Spacing::XS))
                        .text_color(colors.text_muted)
                        .child(Icon::Lock.element(12.0, colors.text_muted))
                        .child("Read-only"),
                )
            })
    }

    pub(super) fn render_status_details(&self) -> Option<impl IntoElement> {
        let notice = self.notice.as_ref().filter(|notice| notice.show_detail)?;
        let colors = self.theme.colors;
        Some(
            div()
                .id("status-details")
                .debug_selector(|| "status-details".to_owned())
                .absolute()
                .bottom(px(ControlMetrics::STATUS_BAR_HEIGHT))
                .right(px(Spacing::SM))
                .w(px(420.0))
                .max_w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .occlude()
                .p(px(Spacing::MD))
                .bg(colors.surface_elevated)
                .border_1()
                .border_color(colors.border)
                .text_size(px(self.theme.typography.secondary))
                .child(notice.title.clone())
                .when_some(notice.message.clone(), |el, message| {
                    el.child(div().mt(px(Spacing::SM)).child(message))
                })
                .when_some(notice.detail.clone(), |el, detail| {
                    el.child(
                        div()
                            .mt(px(Spacing::SM))
                            .text_color(colors.text_secondary)
                            .child(detail),
                    )
                })
                .with_animation(
                    "status-detail-entry",
                    motion::reveal(motion::SETTLE),
                    |el, t| el.opacity(0.94 + 0.06 * t),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_elapsed_formats_seconds_minutes_hours_and_days() {
        assert_eq!(format_relative_elapsed(Duration::from_secs(0)), "just now");
        assert_eq!(format_relative_elapsed(Duration::from_secs(59)), "just now");
        assert_eq!(format_relative_elapsed(Duration::from_secs(60)), "1m ago");
        assert_eq!(format_relative_elapsed(Duration::from_secs(300)), "5m ago");
        assert_eq!(format_relative_elapsed(Duration::from_secs(3600)), "1h ago");
        assert_eq!(format_relative_elapsed(Duration::from_hours(48)), "2d ago");
    }

    #[test]
    fn status_activity_combines_verb_and_relative_time() {
        let base = Instant::now();
        let activity = StatusActivity {
            verb: "Fetched".into(),
            completed_at: base,
        };
        assert_eq!(activity.format_at(base), "Fetched just now");
        assert_eq!(
            activity.format_at(base + Duration::from_secs(120)),
            "Fetched 2m ago"
        );
    }
}
