//! Short, interruptible transitions. Selection and data always update immediately.
use gpui::{Animation, App, ElementId, Window};
use std::{cell::Cell, time::Duration};

/// Duration for control feedback and menu entry.
pub const SNAPPY: Duration = Duration::from_millis(110);
/// Duration for details, progress and operation feedback.
pub const SETTLE: Duration = Duration::from_millis(160);

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// One-shot GPUI animation. GPUI applies its final frame under reduced motion.
pub fn reveal(duration: Duration) -> Animation {
    Animation::new(duration).with_easing(ease_out)
}

/// Preserve the displayed value across interrupted transitions. The first frame
/// of a newly mounted control is already at its target.
pub fn value(
    window: &mut Window,
    cx: &mut App,
    key: impl Into<ElementId>,
    target: f32,
    duration: Duration,
) -> f32 {
    let now = cx.background_executor().now();
    let state = window.use_keyed_state(key, cx, |_, _| Cell::new((target, target, now)));
    let state = state.read(cx);
    let (start, end, since) = state.get();
    if cx.reduce_motion() {
        state.set((target, target, now));
        return target;
    }
    let t = (now.saturating_duration_since(since).as_secs_f32() / duration.as_secs_f32()).min(1.);
    let current = (end - start).mul_add(ease_out(t), start);
    if end.to_bits() != target.to_bits() {
        state.set((current, target, now));
    } else if t >= 1. || start.to_bits() == end.to_bits() {
        return target;
    }
    window.request_animation_frame();
    current
}

/// Keep focus outlines solid while changing their color.
pub(crate) fn ring(
    window: &mut Window,
    cx: &mut App,
    id: &str,
    handle: Option<&gpui::FocusHandle>,
    border: gpui::Hsla,
    focus: gpui::Hsla,
) -> gpui::Hsla {
    let Some(handle) = handle else { return focus };
    let target = f32::from(handle.is_focused(window));
    let amount = value(window, cx, format!("ring-{id}"), target, SNAPPY);
    border.blend(focus.opacity(amount))
}

/// Transition only the control surface. The hit region and click handler stay fixed.
pub fn hover(
    element: gpui::Stateful<gpui::Div>,
    window: &mut Window,
    cx: &mut App,
    id: &str,
    base: gpui::Hsla,
    over: gpui::Hsla,
) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    if cx.reduce_motion() {
        return element.bg(base).hover(move |style| style.bg(over));
    }
    let hovered = window.use_keyed_state(format!("hover-{id}"), cx, |_, _| false);
    let target = f32::from(*hovered.read(cx));
    let amount = value(window, cx, format!("surface-{id}"), target, SNAPPY);
    let surface = if base.a <= 0. {
        over.opacity(amount)
    } else {
        base.blend(over.opacity(amount))
    };
    element.bg(surface).on_hover(move |inside, _, cx| {
        hovered.update(cx, |old, cx| {
            if old != inside {
                *old = *inside;
                cx.notify();
            }
        });
    })
}

/// Attach hover feedback to a row without adding a layout container or
/// borrowing a window in the caller's list builder.
#[derive(gpui::IntoElement)]
pub struct HoverRow {
    row: gpui::Stateful<gpui::Div>,
    base: gpui::Hsla,
    over: gpui::Hsla,
}

impl HoverRow {
    /// Keep selected and disabled rows stationary by passing the same surface twice.
    #[must_use]
    pub fn new(row: gpui::Stateful<gpui::Div>, base: gpui::Hsla, over: gpui::Hsla) -> Self {
        Self { row, base, over }
    }
}

impl gpui::RenderOnce for HoverRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        use gpui::Styled;
        if self.base == self.over {
            return self.row.bg(self.base);
        }
        let Some(id) = gpui::Element::id(&self.row) else {
            return self.row.bg(self.base);
        };
        hover(self.row, window, cx, &id.to_string(), self.base, self.over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, IntoElement, Render, TestAppContext, div};

    struct Probe {
        target: f32,
        shown: f32,
    }

    impl Render for Probe {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.shown = value(window, cx, "progress", self.target, SETTLE);
            div()
        }
    }

    #[gpui::test]
    fn progress_interpolates_and_reduced_motion_finishes_immediately(cx: &mut TestAppContext) {
        let (probe, cx) = cx.add_window_view(|_, _| Probe {
            target: 0.,
            shown: 0.,
        });
        cx.run_until_parked();
        probe.update(cx, |state, cx| {
            state.target = 1.;
            cx.notify();
        });
        cx.run_until_parked();
        cx.executor().advance_clock(SETTLE / 2);
        probe.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.read(|cx| assert!((0.5..1.).contains(&probe.read(cx).shown)));
        probe.update(cx, |state, cx| {
            cx.set_reduce_motion(true);
            state.target = 0.25;
            cx.notify();
        });
        cx.run_until_parked();
        cx.read(|cx| assert!((probe.read(cx).shown - 0.25).abs() < f32::EPSILON));
    }
}
