//! Virtualized unified diff row projection and rendering helpers.

use std::sync::Arc;

use gittsu_core::{DiffHunk, DiffLineKind, FileDiff};
use gittsu_ui::{ControlMetrics, Spacing, Theme};
use gpui::{Div, SharedString, div, prelude::*, px};

/// Visible row rendered inside the virtualized unified diff `uniform_list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffRow {
    /// Unified hunk banner (for example `@@ -10,4 +10,8 @@`).
    HunkHeader {
        /// Raw hunk header text.
        header: SharedString,
        /// Zero-based position of the hunk within the file diff.
        hunk_index: usize,
    },
    /// Individual context, added, or removed diff line.
    Line {
        /// Classification of the diff line.
        kind: DiffLineKind,
        /// Pre-formatted old file line number (empty string when absent).
        old_line: SharedString,
        /// Pre-formatted new file line number (empty string when absent).
        new_line: SharedString,
        /// Diff line content.
        content: SharedString,
    },
}

/// Compact virtual list index. Only visible rows allocate formatted text.
#[derive(Default)]
pub struct DiffRows {
    hunks: Arc<[DiffHunk]>,
    starts: Vec<usize>,
    count: usize,
}

impl DiffRows {
    /// Number of visible lines including hunk headers.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether the diff has no rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Materializes a single row by binary search over hunk offsets.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<DiffRow> {
        if index >= self.count {
            return None;
        }
        let hunk_index = self
            .starts
            .partition_point(|&start| start <= index)
            .checked_sub(1)?;
        let hunk = self.hunks.get(hunk_index)?;
        let offset = index - self.starts[hunk_index];
        if offset == 0 {
            return Some(DiffRow::HunkHeader {
                header: hunk.header.clone().into(),
                hunk_index,
            });
        }
        let line = hunk.lines.get(offset - 1)?;
        Some(DiffRow::Line {
            kind: line.kind,
            old_line: format_line_number(line.old_line),
            new_line: format_line_number(line.new_line),
            content: line.content.clone().into(),
        })
    }
}

/// Indexes the existing shared hunks without copying their lines.
#[must_use]
pub fn flatten_diff_rows(diff: &FileDiff) -> DiffRows {
    let FileDiff::Unified { hunks, .. } = diff else {
        return DiffRows::default();
    };
    let mut count = 0;
    let starts = hunks
        .iter()
        .map(|hunk| {
            let start = count;
            count += 1 + hunk.lines.len();
            start
        })
        .collect();
    DiffRows {
        hunks: Arc::clone(hunks),
        starts,
        count,
    }
}

fn format_line_number(number: Option<u32>) -> SharedString {
    match number {
        Some(n) => n.to_string().into(),
        None => SharedString::new_static(""),
    }
}

/// Renders a single virtualized [`DiffRow`] using centralized [`Theme`] tokens.
#[must_use]
pub fn render_diff_row(index: usize, row: &DiffRow, theme: &Theme) -> gpui::Stateful<Div> {
    let colors = theme.colors;
    let typography = theme.typography;

    match row {
        DiffRow::HunkHeader { header, .. } => div()
            .id(("diff-row", index))
            .flex()
            .items_center()
            .w_full()
            .min_w_full()
            .h(px(ControlMetrics::DIFF_ROW_HEIGHT))
            .px(px(Spacing::MD))
            .bg(colors.diff_hunk_background)
            .border_y_1()
            .border_color(colors.border_subtle)
            .text_size(px(typography.diff_line_number))
            .text_color(colors.text_secondary)
            .whitespace_nowrap()
            .child(header.clone()),
        DiffRow::Line {
            kind,
            old_line,
            new_line,
            content,
        } => {
            let (row_bg, sigil, text_color) = match kind {
                DiffLineKind::Context => (colors.surface, " ", colors.text_primary),
                DiffLineKind::Added => (
                    colors.diff_added_background,
                    "+",
                    colors.diff_added_foreground,
                ),
                DiffLineKind::Removed => (
                    colors.diff_removed_background,
                    "-",
                    colors.diff_removed_foreground,
                ),
            };

            div()
                .id(("diff-row", index))
                .flex()
                .items_center()
                .w_full()
                .min_w_full()
                .h(px(ControlMetrics::DIFF_ROW_HEIGHT))
                .bg(row_bg)
                .text_size(px(typography.code))
                .child(
                    div()
                        .w(px(48.0))
                        .flex_shrink_0()
                        .pr(px(Spacing::SM))
                        .text_right()
                        .text_size(px(typography.diff_line_number))
                        .text_color(colors.diff_line_number)
                        .child(old_line.clone()),
                )
                .child(
                    div()
                        .w(px(48.0))
                        .flex_shrink_0()
                        .pr(px(Spacing::SM))
                        .border_r_1()
                        .border_color(colors.border_subtle)
                        .text_right()
                        .text_size(px(typography.diff_line_number))
                        .text_color(colors.diff_line_number)
                        .child(new_line.clone()),
                )
                .child(
                    div()
                        .w(px(22.0))
                        .flex_shrink_0()
                        .text_center()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(text_color)
                        .child(sigil),
                )
                .child(
                    div()
                        .flex_1()
                        .pr(px(Spacing::LG))
                        .text_color(text_color)
                        .whitespace_nowrap()
                        .child(content.clone()),
                )
        }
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
