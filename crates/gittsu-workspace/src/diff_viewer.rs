//! Virtualized unified and split diff row projection and rendering helpers.

use gpui::SharedString;

/// Presentation layout for textual diffs in the main pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffViewMode {
    /// Single-column unified diff with old and new line number gutters.
    #[default]
    Unified,
    /// Side-by-side split diff pairing removed lines on the left with added lines on the right.
    Split,
}

impl DiffViewMode {
    /// Short human-readable label for segmented controls and menus.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unified => "Unified",
            Self::Split => "Split",
        }
    }

    /// Returns the opposite diff presentation mode.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Unified => Self::Split,
            Self::Split => Self::Unified,
        }
    }
}

mod split;
mod text;
mod unified;
pub(crate) use split::index_split_hunks;
pub use split::{
    SplitDiffCell, SplitDiffRow, SplitDiffRows, build_split_diff_rows, render_split_diff_row,
};
pub use text::{LineDecor, Mark};
pub use unified::{DiffRow, DiffRows, flatten_diff_rows, render_diff_row};
fn format_line_number(number: Option<u32>) -> SharedString {
    match number {
        Some(n) => n.to_string().into(),
        None => SharedString::new_static(""),
    }
}

/// Formats a byte count into a concise human-readable string (for binary/large placeholders).
#[must_use]
pub fn format_byte_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        let whole = bytes / MIB;
        let tenths = ((bytes % MIB) * 10) / MIB;
        format!("{whole}.{tenths} MiB")
    } else if bytes >= KIB {
        let whole = bytes / KIB;
        let tenths = ((bytes % KIB) * 10) / KIB;
        format!("{whole}.{tenths} KiB")
    } else {
        format!("{bytes} B")
    }
}
