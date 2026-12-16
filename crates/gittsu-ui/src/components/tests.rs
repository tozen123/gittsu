use std::cell::Cell;
use std::rc::Rc;

use gpui::{Context, KeyBinding, TestAppContext, VisualTestContext, actions};

use super::*;

actions!(ui_test, [TriggerTestAction]);

struct ComponentHarness {
    focus_handle: FocusHandle,
    enabled_clicks: Rc<Cell<usize>>,
    disabled_clicks: Rc<Cell<usize>>,
    action_triggered: Rc<Cell<usize>>,
    show_loading: bool,
    show_empty: bool,
}

impl Render for ComponentHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let enabled_clicks = self.enabled_clicks.clone();
        let disabled_clicks = self.disabled_clicks.clone();
        let action_triggered = self.action_triggered.clone();

        div()
            .id("harness-root")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(move |_, _: &TriggerTestAction, _, _| {
                action_triggered.set(action_triggered.get() + 1);
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(Spacing::SM))
            .child(
                Button::new("enabled-btn", "Refresh", theme)
                    .variant(ButtonVariant::Primary)
                    .on_click(move |_, _, _| {
                        enabled_clicks.set(enabled_clicks.get() + 1);
                    }),
            )
            .child(
                Button::new("disabled-btn", "Commit", theme)
                    .variant(ButtonVariant::Primary)
                    .disabled(true)
                    .disabled_reason("Commits are out of scope for Milestone 0.1")
                    .on_click(move |_, _, _| {
                        disabled_clicks.set(disabled_clicks.get() + 1);
                    }),
            )
            .child(
                FileRow::new(
                    "sample-row",
                    "lib.rs",
                    Some("crates/gittsu-core/src".into()),
                    true,
                    theme,
                )
                .staged_badge(Icon::Plus, StatusTone::Success)
                .unstaged_badge(Icon::Dot, StatusTone::Warning),
            )
            .when(self.show_loading, |this| {
                this.child(LoadingState::new(
                    "Loading repository",
                    "Inspecting working tree",
                    theme,
                ))
            })
            .when(self.show_empty, |this| {
                this.child(EmptyState::new(
                    "Working tree clean",
                    "No local modifications detected.",
                    theme,
                ))
            })
    }
}

struct StateHarness {
    selected_tab: Rc<Cell<usize>>,
    retries: Rc<Cell<usize>>,
    toggled_details: Rc<Cell<bool>>,
}

impl Render for StateHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let tab_a = self.selected_tab.clone();
        let tab_b = self.selected_tab.clone();
        let retry_count = self.retries.clone();
        let details_flag = self.toggled_details.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(Spacing::MD))
            .child(SegmentedControl::new(
                "test-tabs",
                vec![
                    SegmentItem::new(
                        "tab-changes",
                        "Changes",
                        tab_a.get() == 0,
                        move |_, _, _| {
                            tab_a.set(0);
                        },
                    )
                    .badge("3"),
                    SegmentItem::new(
                        "tab-history",
                        "History",
                        tab_b.get() == 1,
                        move |_, _, _| {
                            tab_b.set(1);
                        },
                    ),
                ],
                theme,
            ))
            .child(
                ErrorState::new(
                    "Invalid repository",
                    "Could not open repository safely.",
                    theme,
                )
                .technical_detail(
                    Some("Path: /invalid".into()),
                    details_flag.get(),
                    move |_, _, _| {
                        details_flag.set(!details_flag.get());
                    },
                )
                .on_retry(move |_, _, _| {
                    retry_count.set(retry_count.get() + 1);
                }),
            )
    }
}

#[gpui::test]
fn components_render_respect_disabled_focus_and_actions(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("ctrl-r", TriggerTestAction, None)]);
    });

    let enabled_clicks = Rc::new(Cell::new(0));
    let disabled_clicks = Rc::new(Cell::new(0));
    let action_triggered = Rc::new(Cell::new(0));

    let enabled_ref = enabled_clicks.clone();
    let disabled_ref = disabled_clicks.clone();
    let action_ref = action_triggered.clone();

    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|window, cx| {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        ComponentHarness {
            focus_handle,
            enabled_clicks: enabled_ref,
            disabled_clicks: disabled_ref,
            action_triggered: action_ref,
            show_loading: true,
            show_empty: true,
        }
    });

    cx.run_until_parked();

    let is_focused = cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window));
    assert!(is_focused, "harness focus handle should be focused");

    cx.dispatch_action(TriggerTestAction);
    cx.run_until_parked();
    assert_eq!(action_triggered.get(), 1);

    let enabled_bounds = cx
        .debug_bounds("enabled-btn")
        .expect("enabled button should render with bounds");
    let disabled_bounds = cx
        .debug_bounds("disabled-btn")
        .expect("disabled button should render with bounds");

    cx.simulate_click(enabled_bounds.center(), gpui::Modifiers::none());
    cx.simulate_click(disabled_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    assert_eq!(enabled_clicks.get(), 1, "enabled button should fire click");
    assert_eq!(
        disabled_clicks.get(),
        0,
        "disabled button must suppress click callbacks"
    );
}

#[gpui::test]
fn segmented_control_and_error_state_handle_interactions(cx: &mut TestAppContext) {
    let selected_tab = Rc::new(Cell::new(0usize));
    let retries = Rc::new(Cell::new(0usize));
    let toggled_details = Rc::new(Cell::new(false));

    let selected_ref = selected_tab.clone();
    let retries_ref = retries.clone();
    let details_ref = toggled_details.clone();

    let (_view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| StateHarness {
        selected_tab: selected_ref,
        retries: retries_ref,
        toggled_details: details_ref,
    });
    cx.run_until_parked();

    let history_bounds = cx
        .debug_bounds("tab-history")
        .expect("history segment should render");
    cx.simulate_click(history_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected_tab.get(), 1);

    let retry_bounds = cx
        .debug_bounds("error-retry")
        .expect("error retry button should render");
    cx.simulate_click(retry_bounds.center(), gpui::Modifiers::none());
    let details_bounds = cx
        .debug_bounds("error-toggle-details")
        .expect("details toggle button should render");
    cx.simulate_click(details_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    assert_eq!(retries.get(), 1);
    assert!(toggled_details.get());
}

struct LightHarness {
    clicks: Rc<Cell<usize>>,
}

impl Render for LightHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::light();
        let counter = self.clicks.clone();

        div()
            .size_full()
            .bg(theme.colors.background)
            .flex()
            .flex_col()
            .gap(px(Spacing::SM))
            .child(
                Button::new("light-primary-btn", "Continue", theme)
                    .variant(ButtonVariant::Primary)
                    .on_click(move |_, _, _| {
                        counter.set(counter.get() + 1);
                    }),
            )
            .child(
                FileRow::new(
                    "light-file-row",
                    "theme.rs",
                    Some("crates/gittsu-ui/src".into()),
                    true,
                    theme,
                )
                .staged_badge(Icon::Plus, StatusTone::Success),
            )
            .child(FieldFrame::new("Summary", "Warm parchment frame", theme).disabled(true))
    }
}

#[gpui::test]
fn components_render_cleanly_in_warm_light_theme(cx: &mut TestAppContext) {
    let clicks = Rc::new(Cell::new(0usize));
    let clicks_ref = clicks.clone();

    let (_view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|_, _| LightHarness { clicks: clicks_ref });
    cx.run_until_parked();

    let btn_bounds = cx
        .debug_bounds("light-primary-btn")
        .expect("light-mode primary button should render");
    cx.simulate_click(btn_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(clicks.get(), 1);
}

struct Checkboxes(Rc<Cell<usize>>);

impl Render for Checkboxes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.0.clone();
        let disabled = clicks.clone();
        div()
            .child(
                Checkbox::new("disabled", CheckState::Checked, "Disabled", Theme::dark())
                    .disabled(true)
                    .on_click(move |_, _, _| disabled.set(100)),
            )
            .child(
                Checkbox::new(
                    "mixed",
                    CheckState::Indeterminate,
                    "Stage all",
                    Theme::dark(),
                )
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
    }
}

#[gpui::test]
fn keyboard_activates_mixed_checkbox_and_skips_disabled(cx: &mut TestAppContext) {
    let clicks = Rc::new(Cell::new(0));
    let (_view, cx) = cx.add_window_view(|_, _| Checkboxes(clicks.clone()));
    cx.run_until_parked();
    cx.update(gpui::Window::focus_next);
    cx.run_until_parked();
    // GPUI synthesizes a click on release. simulate_keystrokes sends only key-down.
    cx.simulate_keystrokes("space");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").expect("space"),
    });
    cx.run_until_parked();
    assert_eq!(clicks.get(), 1);
    let bounds = cx.debug_bounds("disabled").expect("disabled box");
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    assert_eq!(clicks.get(), 1);
}
