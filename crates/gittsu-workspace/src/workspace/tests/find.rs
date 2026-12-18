//! Find in diff through the keyboard, the bar controls and both diff layouts.
use super::*;

fn lines(count: usize, needle_at: &[usize], word: &str) -> DiffHunk {
    DiffHunk {
        header: "@@ -1 +1 @@".into(),
        lines: (0..count)
            .map(|ix| DiffLine {
                kind: if ix % 3 == 0 {
                    DiffLineKind::Added
                } else {
                    DiffLineKind::Context
                },
                old_line: Some(u32::try_from(ix).unwrap_or(u32::MAX)),
                new_line: Some(u32::try_from(ix).unwrap_or(u32::MAX)),
                content: if needle_at.contains(&ix) {
                    format!("let {word} = {ix};")
                } else {
                    format!("let value_{ix} = {ix};")
                },
            })
            .collect::<Vec<_>>()
            .into(),
    }
}

fn find_backend() -> MockGitBackend {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    snapshot.changes = vec![
        make_change(
            "src/lib.rs",
            FileDiff::unified(Arc::from([lines(300, &[10, 150, 280], "Needle")])),
        ),
        make_change(
            "src/other.rs",
            FileDiff::unified(Arc::from([lines(40, &[30], "needle")])),
        ),
        make_change(
            "notes.txt",
            FileDiff::Unavailable {
                reason: "test".to_owned(),
            },
        ),
    ]
    .into();
    backend.insert_snapshot(snapshot);
    backend
}

fn current(view: &gpui::Entity<WorkspaceView>, cx: &mut VisualTestContext) -> Option<usize> {
    cx.read(|cx| view.read(cx).find.current())
}

/// The row is laid out below the find bar, so it was scrolled into view.
fn assert_row_visible(cx: &mut VisualTestContext, row: &'static str) {
    let bar = cx.debug_bounds("find-bar").expect("bar");
    let bounds = cx.debug_bounds(row);
    assert!(bounds.is_some(), "{row} should be rendered");
    let bounds = bounds.unwrap_or_default();
    assert!(bounds.origin.y >= bar.bottom(), "{row} below the bar");
    assert_eq!(bounds.size.height, px(ControlMetrics::DIFF_ROW_HEIGHT));
}

#[gpui::test]
fn ctrl_f_finds_steps_and_highlights_in_both_layouts(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, find_backend(), WorkspaceServices::default());
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("find-bar").is_none());

    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    let focused = cx.update(|window, cx| {
        view.read(cx)
            .inputs
            .find_query
            .focus_handle(cx)
            .is_focused(window)
    });
    assert!(focused, "Ctrl+F focuses the find field");
    let bar = cx.debug_bounds("find-bar").expect("find bar");
    assert!(cx.debug_bounds("find-query").expect("field").size.width >= px(80.));
    assert!(bar.size.width > px(300.));

    cx.simulate_input("needle");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(
            ws.find.matches().map(gittsu_core::DiffMatches::len),
            Some(3)
        );
        let marks = ws.line_marks(Some((0, 10)));
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].range, 4..10);
        assert!(marks[0].current);
        assert!(!ws.line_marks(Some((0, 150)))[0].current);
    });
    assert_eq!(current(&view, cx), Some(0));
    assert_row_visible(cx, "diff-row-11");

    // Enter and F3 go forward, Shift+Enter and Shift+F3 back, wrapping at both ends.
    cx.simulate_keystrokes("enter");
    assert_eq!(current(&view, cx), Some(1));
    cx.run_until_parked();
    assert_row_visible(cx, "diff-row-151");
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(current(&view, cx), Some(0));
    cx.simulate_keystrokes("f3 f3");
    assert_eq!(current(&view, cx), Some(2));
    cx.simulate_keystrokes("f3");
    assert_eq!(current(&view, cx), Some(0));
    cx.simulate_keystrokes("shift-f3");
    assert_eq!(current(&view, cx), Some(2));
    cx.run_until_parked();
    assert_row_visible(cx, "diff-row-281");

    // The bar buttons step too.
    click(cx, "find-previous");
    assert_eq!(current(&view, cx), Some(1));
    click(cx, "find-next");
    assert_eq!(current(&view, cx), Some(2));

    // Split keeps the bar and scrolls the current match into view once paired.
    click(cx, "file-diff-view-split");
    let row = cx.read(|cx| {
        view.read(cx)
            .split
            .rows()
            .and_then(|rows| rows.row_of(0, 280))
    });
    let row = row.expect("split rows are ready");
    assert_row_visible(cx, format!("split-diff-row-{row}").leak());
    cx.read(|cx| {
        let ws = view.read(cx);
        let (left, right) = ws.split.rows().expect("rows").line_positions(row);
        assert!(left == Some((0, 280)) || right == Some((0, 280)));
    });

    // Escape in the field closes the bar and returns focus to the diff.
    let field = cx.read(|cx| view.read(cx).inputs.find_query.focus_handle(cx));
    cx.update(|window, cx| window.focus(&field, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("find-bar").is_none());
    let diff_focused = cx.update(|window, cx| view.read(cx).diff_focus_handle.is_focused(window));
    assert!(diff_focused);
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(ws.find.matches().is_none());
        assert_eq!(ws.line_marks(Some((0, 280))), Vec::new());
    });

    // Reopening keeps the query and searches again.
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| view
            .read(cx)
            .find
            .matches()
            .map(gittsu_core::DiffMatches::len)),
        Some(3)
    );
}

#[gpui::test]
fn a_diff_change_replaces_results_and_discards_the_old_search(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, find_backend(), WorkspaceServices::default());
    cx.simulate_keystrokes("ctrl-f");
    // Type and switch files in one update, so the first search is still queued.
    view.update(cx, |ws, cx| {
        ws.inputs
            .find_query
            .update(cx, |input, cx| input.set_text("needle", cx));
        ws.refresh_find(cx);
        assert!(ws.find.searching());
        ws.select_file(Path::new("src/other.rs"), cx);
        assert!(
            ws.find.matches().is_none(),
            "old results are dropped at once"
        );
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        let found = ws.find.matches().expect("results for the new diff");
        assert_eq!(found.len(), 1);
        assert_eq!(found.get(0).map(|m| m.line), Some(30));
        assert_eq!(ws.find.current(), Some(0));
    });

    // A file without textual rows has nothing to search; Ctrl+F then does nothing.
    view.update(cx, |ws, cx| ws.select_file(Path::new("notes.txt"), cx));
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).find.matches().is_none()));
    view.update(cx, |ws, cx| {
        ws.find.open = false;
        cx.notify();
    });
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    assert!(!cx.read(|cx| view.read(cx).find.open));
}

#[gpui::test]
fn find_reports_no_matches_and_disables_stepping(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, find_backend(), WorkspaceServices::default());
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("absent");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(
            ws.find.matches().map(gittsu_core::DiffMatches::len),
            Some(0)
        );
        assert_eq!(ws.find.current(), None);
    });
    click(cx, "find-next");
    cx.simulate_keystrokes("enter f3");
    assert_eq!(current(&view, cx), None);
}
