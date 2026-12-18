//! Lazy paired diff index and side-by-side cells.
use std::sync::Arc;

use gittsu_core::{DiffHunk, DiffLineKind, FileDiff};
use gittsu_ui::{ControlMetrics, Spacing, Theme};
use gpui::{Div, SharedString, div, prelude::*, px};

use super::format_line_number;
use super::text::{LineDecor, line_text};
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

/// Hunk index and line index within that hunk.
pub type LinePosition = (usize, usize);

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

    fn locate(&self, index: usize) -> Option<(&SplitRun, usize)> {
        if index >= self.count {
            return None;
        }
        let slot = self
            .runs
            .partition_point(|r| r.first <= index)
            .checked_sub(1)?;
        let run = self.runs.get(slot)?;
        Some((run, index - run.first))
    }

    /// Hunk and line index behind the left and right cells of a row. Headers and padding
    /// cells have no position.
    #[must_use]
    pub fn line_positions(&self, index: usize) -> (Option<LinePosition>, Option<LinePosition>) {
        let Some((run, offset)) = self.locate(index) else {
            return (None, None);
        };
        let side =
            |range: &std::ops::Range<usize>| range.clone().nth(offset).map(|line| (run.hunk, line));
        (side(&run.left), side(&run.right))
    }

    /// Row showing line `line` of hunk `hunk`, on whichever side holds it.
    #[must_use]
    pub fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        // Runs are ordered by hunk, then by line; headers have empty ranges.
        let slot = self.runs.partition_point(|r| {
            r.hunk < hunk || (r.hunk == hunk && r.left.end.max(r.right.end) <= line)
        });
        let run = self.runs.get(slot).filter(|r| r.hunk == hunk)?;
        [&run.left, &run.right]
            .into_iter()
            .find(|range| range.contains(&line))
            .map(|range| run.first + line - range.start)
    }

    /// Format just the requested row. A shorter side is padded with an empty cell.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<SplitDiffRow> {
        let (run, offset) = self.locate(index)?;
        let hunk = self.hunks.get(run.hunk)?;
        if run.left.is_empty() && run.right.is_empty() {
            return Some(SplitDiffRow::HunkHeader {
                header: hunk.header.clone().into(),
                hunk_index: run.hunk,
            });
        }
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
///
/// `decor` holds the highlights of the left and right cells.
#[must_use]
pub fn render_split_diff_row(
    index: usize,
    row: &SplitDiffRow,
    theme: &Theme,
    decor: (LineDecor<'_>, LineDecor<'_>),
) -> gpui::Stateful<Div> {
    let colors = theme.colors;
    let typography = theme.typography;

    match row {
        SplitDiffRow::HunkHeader { header, .. } => div()
            .id(("split-diff-row", index))
            .debug_selector(move || format!("split-diff-row-{index}"))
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
            .debug_selector(move || format!("split-diff-row-{index}"))
            .flex()
            .items_center()
            .w_full()
            .h(px(ControlMetrics::DIFF_ROW_HEIGHT))
            .text_size(px(typography.code))
            .child(render_split_cell(left.as_ref(), true, theme, decor.0))
            .child(render_split_cell(right.as_ref(), false, theme, decor.1)),
    }
}

fn render_split_cell(
    cell: Option<&SplitDiffCell>,
    is_left: bool,
    theme: &Theme,
    decor: LineDecor<'_>,
) -> Div {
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
                .text_color(if decor.has_syntax() {
                    colors.text_primary
                } else {
                    text_color
                })
                .child(line_text(&cell.content, decor, theme)),
        )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
