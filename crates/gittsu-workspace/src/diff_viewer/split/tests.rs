use gittsu_core::DiffLine;

use super::*;
use crate::diff_viewer::DiffViewMode;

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

#[test]
fn row_of_inverts_line_positions_on_both_sides_and_layouts() {
    use DiffLineKind::{Added, Context, Removed};
    let hunk = |lines: &[(DiffLineKind, &str)]| DiffHunk {
        header: "@@".to_owned(),
        lines: lines
            .iter()
            .map(|(kind, text)| line(*kind, None, None, text))
            .collect::<Vec<_>>()
            .into(),
    };
    let diff = FileDiff::unified(Arc::from([
        hunk(&[
            (Context, "a"),
            (Removed, "b"),
            (Removed, "c"),
            (Added, "B"),
            (Context, "d"),
        ]),
        hunk(&[(Added, "e"), (Added, "f"), (Context, "g")]),
    ]));
    let split = build_split_diff_rows(&diff);
    let unified = crate::diff_viewer::flatten_diff_rows(&diff);
    let FileDiff::Unified { hunks, .. } = &diff else {
        return;
    };
    for (h, data) in hunks.iter().enumerate() {
        for l in 0..data.lines.len() {
            let row = split.row_of(h, l).expect("split row");
            let (left, right) = split.line_positions(row);
            assert!(
                left == Some((h, l)) || right == Some((h, l)),
                "split {h}:{l}"
            );
            let row = unified.row_of(h, l).expect("unified row");
            assert_eq!(unified.line_position(row), Some((h, l)));
        }
        assert_eq!(split.row_of(h, data.lines.len()), None);
        assert_eq!(unified.row_of(h, data.lines.len()), None);
    }
    // Removed "b" and added "B" share a row.
    assert_eq!(split.row_of(0, 1), split.row_of(0, 3));
    assert_eq!(split.row_of(2, 0), None);
}
