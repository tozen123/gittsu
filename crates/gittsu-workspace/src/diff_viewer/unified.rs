//! Unified hunk offsets and virtual rows.
use std::sync::Arc;

use gittsu_core::{DiffHunk, DiffLineKind, FileDiff};
use gittsu_ui::{ControlMetrics, Spacing, Theme};
use gpui::{Div, SharedString, div, prelude::*, px};

use super::format_line_number;
use super::text::{LineDecor, line_text};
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
    pub(crate) const fn hunks(&self) -> &Arc<[DiffHunk]> {
        &self.hunks
    }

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

    fn locate(&self, index: usize) -> Option<(usize, usize)> {
        if index >= self.count {
            return None;
        }
        let hunk_index = self
            .starts
            .partition_point(|&start| start <= index)
            .checked_sub(1)?;
        Some((hunk_index, index - self.starts[hunk_index]))
    }

    /// Row showing line `line` of hunk `hunk`.
    #[must_use]
    pub fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        let start = *self.starts.get(hunk)?;
        (line < self.hunks.get(hunk)?.lines.len()).then_some(start + 1 + line)
    }

    /// Hunk and line index of a line row. Hunk headers have no line position.
    #[must_use]
    pub fn line_position(&self, index: usize) -> Option<(usize, usize)> {
        let (hunk, offset) = self.locate(index)?;
        offset.checked_sub(1).map(|line| (hunk, line))
    }

    /// Materializes a single row by binary search over hunk offsets.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<DiffRow> {
        let (hunk_index, offset) = self.locate(index)?;
        let hunk = self.hunks.get(hunk_index)?;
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

/// Renders a single virtualized [`DiffRow`] using centralized [`Theme`] tokens.
///
/// With syntax tokens in `decor`, line text uses the primary text color with syntax colors,
/// and the background and sigil carry the change kind. Find matches are drawn on top.
#[must_use]
pub fn render_diff_row(
    index: usize,
    row: &DiffRow,
    theme: &Theme,
    decor: LineDecor<'_>,
) -> gpui::Stateful<Div> {
    let colors = theme.colors;
    let typography = theme.typography;

    match row {
        DiffRow::HunkHeader { header, .. } => div()
            .id(("diff-row", index))
            .debug_selector(move || format!("diff-row-{index}"))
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
                .debug_selector(move || format!("diff-row-{index}"))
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
                        .text_color(if decor.has_syntax() {
                            colors.text_primary
                        } else {
                            text_color
                        })
                        .whitespace_nowrap()
                        .child(line_text(content, decor, theme)),
                )
        }
    }
}
