//! Centralized design system tokens and reusable GPUI components for gittsu.
//!
//! This crate is strictly presentation-only and contains no Git operations,
//! filesystem access, subprocess execution, or repository state ownership.

pub mod components;
pub mod icons;
pub mod motion;
pub mod text_input;
pub mod theme;

pub use components::{
    Button, ButtonVariant, CheckState, Checkbox, ChecksTone, CommitGraphCell, Dialog, EmptyState,
    ErrorState, FieldFrame, FileRow, GRAPH_LANE_WIDTH, GRAPH_PADDING_X, GraphCellEdge,
    GraphCellLane, GraphCellPaths, IconButton, LoadingState, Notice, NoticeTone, ProgressBar,
    PullRequestBadge, SegmentItem, SegmentedControl, StatusBadge, StatusTone, ToolbarSection,
};
pub use icons::{Assets, GittsuMark, Icon, MarkLayer};
pub use text_input::{TextInput, TextInputEvent};
pub use theme::{
    ControlMetrics, Spacing, Theme, ThemeColors, ThemeMode, ThemePreference, Typography,
};
