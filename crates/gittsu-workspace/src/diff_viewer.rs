//! Virtualized unified and split diff row projection and rendering helpers.

use std::sync::Arc;

use gittsu_core::{DiffHunk, DiffLineKind, FileDiff};
use gittsu_ui::{ControlMetrics, Spacing, Theme};
use gpui::{Div, SharedString, div, prelude::*, px};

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

/// One half (left/old or right/new) of a side-by-side split diff row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitDiffCell {
    /// Classification of the diff line.
    pub kind: DiffLineKind,
    /// Pre-formatted line number for this side (empty string when absent).
    pub line_number: SharedString,
    /// Diff line content.
    pub content: SharedString,
}

/// Visible row rendered inside the virtualized split diff `uniform_list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitDiffRow {
    /// Hunk banner spanning both sides (for example `@@ -10,4 +10,8 @@`).
    HunkHeader {
        /// Raw hunk header text.
        header: SharedString,
        /// Zero-based position of the hunk within the file diff.
        hunk_index: usize,
    },
    /// Paired old (left) and new (right) diff cells.
    Pair {
        /// Old-file side of the row, or `None` when padding an added-only line.
        left: Option<SplitDiffCell>,
        /// New-file side of the row, or `None` when padding a removed-only line.
        right: Option<SplitDiffCell>,
    },
}

/// One contiguous block of context or paired edits. Empty ranges mark a header.
struct SplitRun {
    first: usize,
    hunk: usize,
    left: std::ops::Range<usize>,
    right: std::ops::Range<usize>,
}

/// Virtual index with one entry per hunk header or run, sharing the original text.
#[derive(Default)]
pub struct SplitDiffRows {
    hunks: Arc<[DiffHunk]>,
    runs: Vec<SplitRun>,
    count: usize,
}

impl SplitDiffRows {
    /// Visible rows including headers.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether there are no visible rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Format just the requested row. A shorter side is padded with an empty cell.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<SplitDiffRow> {
        if index >= self.count {
            return None;
        }
        let slot = self
            .runs
            .partition_point(|r| r.first <= index)
            .checked_sub(1)?;
        let run = self.runs.get(slot)?;
        let hunk = self.hunks.get(run.hunk)?;
        if run.left.is_empty() && run.right.is_empty() {
            return Some(SplitDiffRow::HunkHeader {
                header: hunk.header.clone().into(),
                hunk_index: run.hunk,
            });
        }
        let offset = index - run.first;
        let cell = |range: &std::ops::Range<usize>, old: bool| {
            let line = hunk.lines.get(range.clone().nth(offset)?)?;
            Some(SplitDiffCell {
                kind: line.kind,
                line_number: format_line_number(if old { line.old_line } else { line.new_line }),
                content: line.content.clone().into(),
            })
        };
        Some(SplitDiffRow::Pair {
            left: cell(&run.left, true),
            right: cell(&run.right, false),
        })
    }
}

/// Index contiguous changes without copying the original line text.
#[must_use]
pub fn build_split_diff_rows(diff: &FileDiff) -> SplitDiffRows {
    match diff {
        FileDiff::Unified { hunks, .. } => index_split_hunks(Arc::clone(hunks)),
        _ => SplitDiffRows::default(),
    }
}

pub(crate) fn index_split_hunks(hunks: Arc<[DiffHunk]>) -> SplitDiffRows {
    let mut runs = Vec::new();
    let mut count = 0;
    for (hunk, data) in hunks.iter().enumerate() {
        runs.push(SplitRun {
            first: count,
            hunk,
            left: 0..0,
            right: 0..0,
        });
        count += 1;
        let mut cursor = 0;
        let mut consume = |kind| {
            let start = cursor;
            while data.lines.get(cursor).is_some_and(|line| line.kind == kind) {
                cursor += 1;
            }
            start..cursor
        };
        loop {
            let context = consume(DiffLineKind::Context);
            let (left, right) = if context.is_empty() {
                (consume(DiffLineKind::Removed), consume(DiffLineKind::Added))
            } else {
                (context.clone(), context)
            };
            let len = left.len().max(right.len());
            if len == 0 {
                break;
            }
            runs.push(SplitRun {
                first: count,
                hunk,
                left,
                right,
            });
            count += len;
        }
    }
    SplitDiffRows { hunks, runs, count }
}

/// Renders a single virtualized [`SplitDiffRow`] using centralized [`Theme`] tokens.
#[must_use]
pub fn render_split_diff_row(
    index: usize,
    row: &SplitDiffRow,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    let colors = theme.colors;
    let typography = theme.typography;

    match row {
        SplitDiffRow::HunkHeader { header, .. } => div()
            .id(("split-diff-row", index))
            .flex()
            .items_center()
            .w_full()
            .h(px(ControlMetrics::DIFF_ROW_HEIGHT))
            .px(px(Spacing::MD))
            .bg(colors.diff_hunk_background)
            .border_y_1()
            .border_color(colors.border_subtle)
            .text_size(px(typography.diff_line_number))
            .text_color(colors.text_secondary)
            .whitespace_nowrap()
            .child(header.clone()),
        SplitDiffRow::Pair { left, right } => div()
            .id(("split-diff-row", index))
            .flex()
            .items_center()
            .w_full()
            .h(px(ControlMetrics::DIFF_ROW_HEIGHT))
            .text_size(px(typography.code))
            .child(render_split_cell(left.as_ref(), true, theme))
            .child(render_split_cell(right.as_ref(), false, theme)),
    }
}

fn render_split_cell(cell: Option<&SplitDiffCell>, is_left: bool, theme: &Theme) -> Div {
    let colors = theme.colors;
    let typography = theme.typography;

    let base = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .when(is_left, |el| el.border_r_1().border_color(colors.border));

    let Some(cell) = cell else {
        return base.bg(colors.background).child(
            div()
                .w(px(44.0))
                .h_full()
                .flex_shrink_0()
                .border_r_1()
                .border_color(colors.border_subtle),
        );
    };

    let (row_bg, sigil, text_color) = match cell.kind {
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

    base.bg(row_bg)
        .child(
            div()
                .w(px(44.0))
                .flex_shrink_0()
                .pr(px(Spacing::SM))
                .border_r_1()
                .border_color(colors.border_subtle)
                .text_right()
                .text_size(px(typography.diff_line_number))
                .text_color(colors.diff_line_number)
                .child(cell.line_number.clone()),
        )
        .child(
            div()
                .w(px(18.0))
                .flex_shrink_0()
                .text_center()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(text_color)
                .child(sigil),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr(px(Spacing::SM))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(text_color)
                .child(cell.content.clone()),
        )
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use gittsu_core::DiffLine;

    use super::*;

    fn cell(kind: DiffLineKind, line_number: &'static str, content: &'static str) -> SplitDiffCell {
        SplitDiffCell {
            kind,
            line_number: line_number.into(),
            content: content.into(),
        }
    }

    fn line(
        kind: DiffLineKind,
        old_line: Option<u32>,
        new_line: Option<u32>,
        content: &str,
    ) -> DiffLine {
        DiffLine {
            kind,
            old_line,
            new_line,
            content: content.to_owned(),
        }
    }

    #[test]
    fn large_insert_uses_one_run_and_a_header() {
        let diff = FileDiff::unified(Arc::from([DiffHunk {
            header: "insert".into(),
            lines: vec![line(DiffLineKind::Added, None, None, ""); 200_000].into(),
        }]));
        let rows = build_split_diff_rows(&diff);
        assert_eq!(rows.runs.len(), 2);
        assert_eq!(rows.len(), 200_001);
        assert!(matches!(
            rows.get(200_000),
            Some(SplitDiffRow::Pair {
                left: None,
                right: Some(_)
            })
        ));
        assert!(rows.get(200_001).is_none());
    }

    #[test]
    fn split_diff_pairs_adjacent_removals_and_additions() {
        let diff = FileDiff::unified(Arc::from(vec![DiffHunk {
            header: "@@ -1,4 +1,5 @@".to_owned(),
            lines: Arc::from(vec![
                line(DiffLineKind::Context, Some(1), Some(1), "fn main() {"),
                line(DiffLineKind::Removed, Some(2), None, "    old_a();"),
                line(DiffLineKind::Removed, Some(3), None, "    old_b();"),
                line(DiffLineKind::Added, None, Some(2), "    new_a();"),
                line(DiffLineKind::Added, None, Some(3), "    new_b();"),
                line(DiffLineKind::Added, None, Some(4), "    new_c();"),
                line(DiffLineKind::Context, Some(4), Some(5), "}"),
            ]),
        }]));

        let rows = build_split_diff_rows(&diff);
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows.get(0),
            Some(SplitDiffRow::HunkHeader {
                header: "@@ -1,4 +1,5 @@".into(),
                hunk_index: 0,
            })
        );
        assert_eq!(
            rows.get(1),
            Some(SplitDiffRow::Pair {
                left: Some(cell(DiffLineKind::Context, "1", "fn main() {")),
                right: Some(cell(DiffLineKind::Context, "1", "fn main() {")),
            })
        );
        assert_eq!(
            rows.get(2),
            Some(SplitDiffRow::Pair {
                left: Some(cell(DiffLineKind::Removed, "2", "    old_a();")),
                right: Some(cell(DiffLineKind::Added, "2", "    new_a();")),
            })
        );
        assert_eq!(
            rows.get(3),
            Some(SplitDiffRow::Pair {
                left: Some(cell(DiffLineKind::Removed, "3", "    old_b();")),
                right: Some(cell(DiffLineKind::Added, "3", "    new_b();")),
            })
        );
        assert_eq!(
            rows.get(4),
            Some(SplitDiffRow::Pair {
                left: None,
                right: Some(cell(DiffLineKind::Added, "4", "    new_c();")),
            })
        );
        assert_eq!(
            rows.get(5),
            Some(SplitDiffRow::Pair {
                left: Some(cell(DiffLineKind::Context, "4", "}")),
                right: Some(cell(DiffLineKind::Context, "5", "}")),
            })
        );
    }

    #[test]
    fn split_diff_handles_non_unified_variants_as_empty() {
        assert!(build_split_diff_rows(&FileDiff::Pending).is_empty());
        assert!(
            build_split_diff_rows(&FileDiff::Binary {
                size_bytes: Some(128)
            })
            .is_empty()
        );
    }

    #[test]
    fn diff_view_mode_toggles_between_unified_and_split() {
        assert_eq!(DiffViewMode::default(), DiffViewMode::Unified);
        assert_eq!(DiffViewMode::Unified.toggled(), DiffViewMode::Split);
        assert_eq!(DiffViewMode::Split.toggled(), DiffViewMode::Unified);
    }
}
