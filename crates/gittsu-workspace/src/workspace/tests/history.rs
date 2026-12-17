use super::*;

#[gpui::test]
fn history_tab_precomputes_and_renders_commit_network_graph(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("active");
    let make = |id: &str, parents: &[&str], summary: &str| CommitSummary {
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
        author_name: "Dev".to_owned(),
        author_email: "dev@gittsu.dev".to_owned(),
        timestamp_display: "2026-12-16 12:00 UTC".to_owned(),
        changed_files: Arc::from(Vec::new()),
        diff: FileDiff::unified(Arc::from(Vec::new())),
    };
    snap.history = CommitHistory::Available(Arc::from(vec![
        make("m111111", &["a111111", "b111111"], "merge feature"),
        make("b111111", &["base111"], "feature commit"),
        make("a111111", &["base111"], "main commit"),
        make("base111", &[], "initial commit"),
    ]));
    backend.insert_snapshot(snap);

    let (view, _ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());

    click(cx, "sidebar-tab-history");
    let row = cx
        .debug_bounds("commit-row-1")
        .expect("visible history row");
    let text = cx
        .debug_bounds("commit-text-1")
        .expect("visible commit text");
    assert_eq!(row.size.height, px(ControlMetrics::COMMIT_ROW_HEIGHT));
    assert_eq!(
        text.origin.x - row.origin.x,
        px(CommitGraphCell::column_width(2))
    );
    assert!(text.size.width > px(0.0));
    click(cx, "commit-row-1");

    cx.read(|cx| {
        assert_eq!(view.read(cx).state().selected_commit(), Some("b111111"));
        let graph = view.read(cx).commit_graph();
        assert_eq!(graph.len(), 4);
        assert_eq!(graph.max_lanes(), 2);
        assert!(graph.rows()[0].is_merge);
    });
}

#[gpui::test]
fn capped_wide_history_keeps_a_clickable_viewport_and_reuses_geometry(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    let base = &snapshot.history.commits()[0];
    let mut commits: Vec<_> = (0..200)
        .map(|i| CommitSummary {
            id: format!("commit-{i}"),
            parents: Arc::from([]),
            ..base.clone()
        })
        .collect();
    commits[1].summary = "A long but legible commit subject that must remain visible".into();
    commits[1].refs = Arc::from([gittsu_core::CommitRef {
        kind: CommitRefKind::Head,
        name: "feature/a-very-long-branch-name".into(),
    }]);
    commits[0].parents = [1, 3, 4, 5, 6, 7, 8, 2]
        .into_iter()
        .map(|i| format!("commit-{i}"))
        .collect();
    snapshot.history = CommitHistory::Partial {
        commits: commits.into(),
        reason: "Showing 200 commits".into(),
    };
    backend.insert_snapshot(snapshot);
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.sidebar_width = ControlMetrics::SIDEBAR_MIN_WIDTH;
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "sidebar-tab-history");
    let notice = cx.debug_bounds("history-limit").expect("limit notice");
    let viewport = cx.debug_bounds("history-viewport").expect("viewport");
    let row = cx.debug_bounds("commit-row-1").expect("row");
    assert!(viewport.size.height > row.size.height);
    assert!(row.size.width <= viewport.size.width);
    assert!(row.size.height <= px(26.));
    let subject = cx.debug_bounds("commit-subject-1").expect("subject");
    assert!(subject.size.width >= px(64.));
    assert!(subject.origin.x + subject.size.width <= viewport.origin.x + viewport.size.width);
    let rails = cx.debug_bounds("commit-rails-1").expect("first rails");
    let next = cx.debug_bounds("commit-rails-2").expect("continuing rails");
    let marker = cx.debug_bounds("commit-lane-label-2").expect("hidden lane");
    assert_eq!(rails.bottom(), next.origin.y);
    assert_eq!(rails.origin.x, next.origin.x);
    assert!(marker.origin.x >= next.right());
    click(cx, "history-layout");
    let expanded = cx.debug_bounds("commit-row-1").expect("expanded row");
    assert!(expanded.size.width > viewport.size.width);
    click(cx, "history-layout");
    assert!(row.origin.y >= notice.origin.y + notice.size.height);
    cx.simulate_click(
        gpui::point(viewport.center().x, row.center().y),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    let before = cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state.selected_commit(), Some("commit-1"));
        assert_eq!(ws.commit_graph().max_lanes(), 8);
        Arc::clone(&ws.cached_commit_graph)
    });
    if std::env::var_os("GITTSU_PROFILE_SCROLL").is_some() {
        profile_scroll(&view, cx, "History", 200, |ws| &ws.commits_scroll_handle);
    }
    view.update(cx, |ws, cx| {
        ws.commits_scroll_handle
            .scroll_to_item(199, gpui::ScrollStrategy::Bottom);
        cx.notify();
    });
    cx.run_until_parked();
    let last = cx
        .debug_bounds("commit-row-199")
        .expect("last row after scroll");
    assert!(last.center().y < viewport.origin.y + viewport.size.height);
    cx.simulate_click(
        gpui::point(viewport.center().x, last.center().y),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).state.selected_commit(), Some("commit-199")));
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| assert!(Arc::ptr_eq(&before, &view.read(cx).cached_commit_graph)));
}
