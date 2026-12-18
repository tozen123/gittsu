//! Reusable presentation-only GPUI components styled strictly via [`Theme`] tokens.

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, Hsla, IntoElement, RenderOnce, Role,
    SharedString, Window, div, prelude::*, px, relative,
};

use crate::icons::Icon;
use crate::motion;
use crate::theme::{ControlMetrics, Spacing, Theme};
use gpui::AnimationExt;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

mod buttons;
pub use buttons::*;
mod commit_graph;
pub use commit_graph::*;
mod navigation;
pub use navigation::*;
mod files;
pub use files::*;
mod states;
pub use states::*;
mod controls;
pub use controls::*;
mod dialogs;
pub use dialogs::*;
mod forge;
pub use forge::*;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
