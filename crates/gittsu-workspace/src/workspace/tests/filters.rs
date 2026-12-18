//! Changed-file and history filters driven through the real fields and list controls.
use super::*;

fn commit(id: &str, parents: &[&str], summary: &str, author: &str) -> CommitSummary {
    CommitSummary {
        id: id.to_owned(),
        short_id: id.chars().take(7).collect(),
        parents: Arc::from(
            parents
                .iter()
                .map(|parent| (*parent).to_owned())
                .collect::<Vec<_>>(),
        ),
        refs: Arc::from(Vec::new()),
        summary: summary.to_owned(),
        body: None,
        author_name: author.to_owned(),
        author_email: String::new(),
        timestamp_display: "2026-12-18 12:00 UTC".to_owned(),
        changed_files: Arc::from(Vec::new()),
        diff: FileDiff::unified(Arc::from(Vec::new())),
    }
}

/// First standard repository with four changed files and a merge in its history.
fn filter_backend() -> MockGitBackend {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    let unavailable = || FileDiff::Unavailable {
        reason: "test".to_owned(),
    };
    let mut staged = make_change("src/ui/theme.rs", unavailable());
    staged.staged = Some(FileStatus::Modified);
    staged.unstaged = None;
    snapshot.changes = vec![
        make_change("README.md", unavailable()),
        make_change("src/ui/view.rs", unavailable()),
        make_change("src/core.rs", unavailable()),
        staged,
    ]
    .into();
    snapshot.history = CommitHistory::Available(Arc::from(vec![
        commit(
            "m1111111",
            &["a1111111", "b1111111"],
            "Merge theme work",
            "Ada",
        ),
        commit("b1111111", &["0base000"], "Theme contrast", "Grace"),
        commit("a1111111", &["0base000"], "Fix staging race", "Ada"),
        commit("0base000", &[], "Initial commit", "Grace"),
    ]));
    backend.insert_snapshot(snapshot);
    backend
}

fn focus_filter(view: &gpui::Entity<WorkspaceView>, cx: &mut VisualTestContext, tab: SidebarTab) {
    let selector = match tab {
        SidebarTab::Changes => "changes-filter",
        SidebarTab::History => "history-filter",
    };
    click(cx, selector);
    let focused = cx.update(|window, cx| {
        let ws = view.read(cx);
        let input = match tab {
            SidebarTab::Changes => &ws.inputs.changes_filter,
            SidebarTab::History => &ws.inputs.history_filter,
        };
        input.focus_handle(cx).is_focused(window)
    });
    assert!(focused, "clicking the field focuses it");
}

#[gpui::test]
fn changes_filter_scopes_rows_selection_and_bulk_actions(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, filter_backend(), WorkspaceServices::default());
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    view.update(cx, |ws, cx| {
        ws.sidebar_width = ControlMetrics::SIDEBAR_MIN_WIDTH;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| view.read(cx).state().selected_file().map(Path::to_path_buf)),
        Some(PathBuf::from("README.md"))
    );

    focus_filter(&view, cx, SidebarTab::Changes);
    cx.simulate_input("SRC\\UI");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state().visible_file_count(), 2);
        // The hidden selection is dropped together with its diff.
        assert_eq!(ws.state().selected_file(), None);
        assert!(ws.cached_diff_rows.is_empty());
    });

    // Both matches render as usable rows inside the list, below the field and header.
    let filter = cx.debug_bounds("changes-filter").expect("filter field");
    let count = cx.debug_bounds("changes-count").expect("count label");
    let row = cx.debug_bounds("file-row-1").expect("second match");
    assert!(
        cx.debug_bounds("file-row-2").is_none(),
        "only matches render"
    );
    assert!(filter.size.width > px(100.));
    assert!(count.size.width > px(60.));
    assert!(row.origin.y >= count.bottom());
    assert_eq!(row.size.height, px(ControlMetrics::FILE_ROW_HEIGHT));
    assert!(row.size.width <= px(ControlMetrics::SIDEBAR_MIN_WIDTH));

    click(cx, "file-row-1");
    assert_eq!(
        cx.read(|cx| view.read(cx).state().selected_file().map(Path::to_path_buf)),
        Some(PathBuf::from("src/ui/theme.rs"))
    );

    // The header checkbox stages only the shown files with unstaged changes.
    click(cx, "changes-check-all");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Stage(vec![PathBuf::from(
            "src/ui/view.rs"
        )])]
    );

    // Discard reviews only the shown files with working-tree changes.
    click(cx, "changes-discard-all");
    let reviewed = cx.read(|cx| match &view.read(cx).dialog {
        Some(DialogState::ConfirmDiscard { changes, .. }) => {
            changes.iter().map(|c| c.path.clone()).collect()
        }
        _ => Vec::new(),
    });
    assert_eq!(reviewed, [PathBuf::from("src/ui/view.rs")]);
    click(cx, "discard-cancel");

    // A refresh keeps the filter, the shown rows and the selection.
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.inputs.changes_filter.read(cx).text(), "SRC\\UI");
        assert_eq!(ws.state().visible_file_count(), 2);
        assert_eq!(
            ws.state().selected_file(),
            Some(Path::new("src/ui/theme.rs"))
        );
    });

    // Escape clears the field; a second Escape returns focus to the workspace.
    focus_filter(&view, cx, SidebarTab::Changes);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.inputs.changes_filter.read(cx).text(), "");
        assert_eq!(ws.state().visible_file_count(), 4);
        assert_eq!(
            ws.state().selected_file(),
            Some(Path::new("src/ui/theme.rs"))
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let workspace_focused = cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window));
    assert!(workspace_focused);
}

#[gpui::test]
fn unmatched_changes_filter_explains_the_empty_list(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, filter_backend(), WorkspaceServices::default());
    focus_filter(&view, cx, SidebarTab::Changes);
    cx.simulate_input("no such path");
    cx.run_until_parked();
    assert!(cx.debug_bounds("file-row-0").is_none());
    assert_eq!(cx.read(|cx| view.read(cx).state().visible_file_count()), 0);
    // Bulk actions have nothing to act on.
    click(cx, "changes-check-all");
    click(cx, "changes-discard-all");
    assert_eq!(ops.calls(), Vec::new());
    assert!(cx.read(|cx| view.read(cx).dialog.is_none()));
}

#[gpui::test]
fn filters_are_kept_per_repository(cx: &mut TestAppContext) {
    let backend = filter_backend();
    let first = backend.repositories()[0].id.clone();
    let second = backend.repositories()[1].id.clone();
    let (view, _ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    focus_filter(&view, cx, SidebarTab::Changes);
    cx.simulate_input("core");
    cx.run_until_parked();

    view.update(cx, |ws, cx| ws.select_repository(second, cx));
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.inputs.changes_filter.read(cx).text(), "");
        assert!(ws.state().file_filter().is_none());
    });

    view.update(cx, |ws, cx| ws.select_repository(first, cx));
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.inputs.changes_filter.read(cx).text(), "core");
        assert_eq!(ws.state().visible_file_count(), 1);
        assert_eq!(ws.state().selected_file(), Some(Path::new("src/core.rs")));
    });
}

#[gpui::test]
fn history_filter_hides_the_graph_and_reports_loaded_matches(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, filter_backend(), WorkspaceServices::default());
    click(cx, "sidebar-tab-history");
    assert!(cx.debug_bounds("commit-rails-0").is_some());
    assert!(cx.debug_bounds("history-filter-note").is_none());

    focus_filter(&view, cx, SidebarTab::History);
    cx.simulate_input("theme");
    cx.run_until_parked();
    assert!(cx.debug_bounds("history-filter-note").is_some());
    assert!(
        cx.debug_bounds("commit-rails-0").is_none(),
        "no lanes for a subset"
    );
    let row = cx.debug_bounds("commit-row-1").expect("second match");
    let text = cx.debug_bounds("commit-text-1").expect("second match text");
    assert!(cx.debug_bounds("commit-row-2").is_none());
    assert_eq!(text.origin.x, row.origin.x, "text takes the graph column");
    click(cx, "commit-row-1");
    assert_eq!(
        cx.read(|cx| view.read(cx).state().selected_commit().map(str::to_owned)),
        Some("b1111111".to_owned())
    );

    // Author and SHA prefix matches.
    focus_filter(&view, cx, SidebarTab::History);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("a111");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state().visible_commit_count(), 1);
        assert_eq!(ws.state().selected_commit(), None);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("grace");
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| view.read(cx).state().visible_commit_count()),
        2
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("commit-rails-0").is_some());
    assert_eq!(
        cx.read(|cx| view.read(cx).state().visible_commit_count()),
        4
    );
}
