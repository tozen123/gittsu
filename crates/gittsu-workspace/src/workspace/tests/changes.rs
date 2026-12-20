use super::super::changes::file_badge;
use super::*;

#[gpui::test]
fn loads_pending_file_and_commit_diffs_on_demand_and_records_opened_repo(cx: &mut TestAppContext) {
    let diff_calls = Arc::new(AtomicUsize::new(0));
    let commit_calls = Arc::new(AtomicUsize::new(0));
    let recorded_paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    let repo_path = PathBuf::from("/virtual/lazy-repo");
    let snapshot = RepositorySnapshot {
        commit_review: Some(gittsu_core::CommitReview([0; 32])),
        summary: RepositorySummary {
            id: RepositoryId::new(format!("local:{}", repo_path.display())),
            name: "lazy-repo".to_owned(),
            path: repo_path.clone(),
        },
        branch: BranchInfo::named("main", None, 0, 0),
        changes: Arc::from(vec![make_change("src/lib.rs", FileDiff::Pending)]),
        history: CommitHistory::Available(Arc::from(vec![CommitSummary {
            id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned(),
            short_id: "aaaaaaa".to_owned(),
            parents: Arc::from(Vec::new()),
            refs: Arc::from(Vec::new()),
            summary: "initial".to_owned(),
            body: Some("Long commit body\n".repeat(40)),
            author_name: "Dev".to_owned(),
            author_email: "dev@gittsu.dev".to_owned(),
            timestamp_display: "2026-12-16 12:00 UTC".to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Pending,
        }])),
    };

    let backend = Arc::new(LazyDiffBackend {
        snapshot,
        diff_calls: Arc::clone(&diff_calls),
        commit_calls: Arc::clone(&commit_calls),
    });

    let recorded_ref = Arc::clone(&recorded_paths);
    let picked_path = repo_path.clone();
    let services = WorkspaceServices {
        pick_folder: Some(Arc::new(move |_| Some(picked_path.clone()))),
        record_recent_repo: Some(Arc::new(move |path| {
            recorded_ref.lock().expect("lock").push(path.to_path_buf());
        })),
        ..WorkspaceServices::default()
    };

    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend, Vec::new(), services, window, cx)
    });
    cx.run_until_parked();

    // Starts in clean empty welcome state with no repositories loaded.
    cx.read(|cx| {
        assert!(view.read(cx).state().snapshot().is_none());
    });

    // Open repository via injected folder picker service.
    click(cx, "welcome-open-repo");

    assert_eq!(diff_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        recorded_paths.lock().expect("lock").as_slice(),
        &[repo_path]
    );
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).active_file_diff(),
            Some(FileDiff::Unified { additions: 1, .. })
        ));
    });

    // Refresh and stale opens must never reorder the recent list.
    view.update(cx, |ws, cx| {
        let old = ws.state.snapshot().expect("loaded").clone();
        ws.refresh(cx);
        ws.apply_background_result(
            &old.summary.id.clone(),
            ws.request_generation() - 1,
            Ok((old, Arc::default())),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(recorded_paths.lock().expect("lock").len(), 1);

    // Switching to History loads on-demand commit detail diff.
    view.update(cx, |ws, cx| ws.set_tab(SidebarTab::History, cx));
    cx.run_until_parked();

    assert_eq!(commit_calls.load(Ordering::SeqCst), 1);
    cx.read(|cx| {
        let detail = view
            .read(cx)
            .active_commit_detail()
            .expect("commit detail should be loaded");
        assert_eq!(detail.changed_files.len(), 2);
        assert_eq!(view.read(cx).cached_diff_rows.hunks().len(), 1);
    });
    check_second_commit_file(&view, cx);
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).commit_file, 1));
    assert_eq!(
        commit_calls.load(Ordering::SeqCst),
        1,
        "an unchanged commit should reuse its diff"
    );
}

#[test]
fn sidebar_status_icons_cover_both_new_file_states_and_distinguish_conflicts() {
    assert_eq!(
        file_badge(FileStatus::Added),
        (Icon::Plus, StatusTone::Success)
    );
    assert_eq!(
        file_badge(FileStatus::Untracked),
        file_badge(FileStatus::Added)
    );
    assert_eq!(
        file_badge(FileStatus::Deleted),
        (Icon::Minus, StatusTone::Danger)
    );
    assert_eq!(file_badge(FileStatus::Modified).0, Icon::Dot);
    assert_eq!(file_badge(FileStatus::Renamed).0, Icon::ArrowRight);
    assert_eq!(file_badge(FileStatus::Conflicted).0, Icon::CircleAlert);
}

#[gpui::test]
fn staging_checkboxes_stage_files_and_toggle_all(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    // src/main.rs (row 1) has only unstaged changes: its checkbox stages it.
    click(cx, "file-check-1");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Stage(vec![PathBuf::from("src/main.rs")])]
    );
    // Checking the box does not change the selected file.
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state().selected_file(),
            Some(Path::new("src/lib.rs"))
        );
    });

    // Nothing is fully staged, so the header checkbox stages every file.
    click(cx, "changes-check-all");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::Stage(vec![
            PathBuf::from("src/lib.rs"),
            PathBuf::from("src/main.rs"),
        ]))
    );
    cx.read(|cx| assert!(!view.read(cx).is_operation_running()));
}

#[gpui::test]
fn hunk_buttons_stage_the_displayed_hunk_and_side_toggle_switches(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    cx.read(|cx| {
        assert_eq!(view.read(cx).diff_side(), DiffSide::Unstaged);
        assert_eq!(view.read(cx).hunk_action_label(), Some("Stage hunk"));
    });
    click(cx, "hunk-action-0");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::ApplyHunk(gittsu_core::HunkSelection {
            path: PathBuf::from("src/lib.rs"),
            side: DiffSide::Unstaged,
            hunk_index: 0,
            review: [0; 32],
            expected_header: "@@ -1,3 +1,4 @@".to_owned(),
        })]
    );

    // src/lib.rs is partially staged, so the side toggle is offered.
    click(cx, "diff-side-staged");
    cx.read(|cx| {
        assert_eq!(view.read(cx).diff_side(), DiffSide::Staged);
        assert_eq!(view.read(cx).hunk_action_label(), Some("Unstage hunk"));
    });
    click(cx, "hunk-action-0");
    assert!(matches!(
        ops.calls().last(),
        Some(MockOperationCall::ApplyHunk(selection)) if selection.side == DiffSide::Staged
    ));

    // A file with only unstaged changes resets to the unstaged side.
    view.update(cx, |ws, cx| ws.select_file(Path::new("src/main.rs"), cx));
    cx.read(|cx| assert_eq!(view.read(cx).diff_side(), DiffSide::Unstaged));
}

#[test]
fn diff_index_handles_empty_hunks_and_boundary_rows() {
    let hunks = vec![
        DiffHunk {
            header: "first".into(),
            lines: Arc::from([]),
        },
        DiffHunk {
            header: "second".into(),
            lines: Arc::from([DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(9),
                content: "last".into(),
            }]),
        },
    ];
    let rows = flatten_diff_rows(&FileDiff::unified(Arc::from(hunks)));
    assert_eq!(rows.len(), 3);
    assert!(matches!(
        rows.get(0),
        Some(DiffRow::HunkHeader { hunk_index: 0, .. })
    ));
    assert!(matches!(
        rows.get(1),
        Some(DiffRow::HunkHeader { hunk_index: 1, .. })
    ));
    assert!(matches!(rows.get(2),Some(DiffRow::Line{content,..}) if content=="last"));
    assert!(rows.get(3).is_none());
}

#[gpui::test]
fn diff_view_mode_switches_between_unified_and_split_on_changes_and_history(
    cx: &mut TestAppContext,
) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.diff_view_mode(), DiffViewMode::Unified);
        assert!(!ws.cached_diff_rows.is_empty());
        assert!(matches!(
            ws.split,
            crate::workspace::loading::SplitProjection::Idle
        ));
    });

    let unified = cx.debug_bounds("diff-row-1").expect("visible unified line");
    assert_eq!(unified.size.height, px(ControlMetrics::DIFF_ROW_HEIGHT));
    click(cx, "file-diff-view-split");
    let split = cx
        .debug_bounds("split-diff-row-1")
        .expect("visible paired line");
    assert_eq!(split.size.height, unified.size.height);
    assert!(split.size.width > px(0.0));
    cx.read(|cx| {
        assert_eq!(view.read(cx).diff_view_mode(), DiffViewMode::Split);
    });

    cx.dispatch_action(ToggleDiffView);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).diff_view_mode(), DiffViewMode::Unified);
        assert!(view.read(cx).split.rows().is_some());
    });

    view.update(cx, |ws, cx| ws.set_tab(SidebarTab::History, cx));
    cx.run_until_parked();
    click(cx, "commit-diff-view-split");
    assert!(cx.debug_bounds("split-diff-row-1").is_some());
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.diff_view_mode(), DiffViewMode::Split);
        assert!(ws.split.rows().is_some_and(|rows| !rows.is_empty()));
    });
}

#[gpui::test]
fn switching_repository_invalidates_pending_split_projection(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let clean = backend.repositories()[1].id.clone();
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.set_diff_view_mode(DiffViewMode::Split, cx);
        assert!(matches!(
            ws.split,
            crate::workspace::loading::SplitProjection::Preparing { .. }
        ));
        ws.select_repository(clean, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).split,
            crate::workspace::loading::SplitProjection::Idle
        ));
    });
}

#[gpui::test]
fn long_branch_fits_the_narrow_commit_button(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    snapshot.branch =
        BranchInfo::named("feature/very-long-navigation-branch-".repeat(5), None, 0, 0);
    backend.insert_snapshot(snapshot);
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.sidebar_width = ControlMetrics::SIDEBAR_MIN_WIDTH;
        cx.notify();
    });
    cx.run_until_parked();
    let button = cx.debug_bounds("commit-submit").expect("commit button");
    let label = cx
        .debug_bounds("commit-submit-label")
        .expect("commit label");
    assert!(button.size.width <= px(ControlMetrics::SIDEBAR_MIN_WIDTH));
    assert!(label.size.width > px(60.0));
    assert!(label.right() < button.right());
    assert!(label.size.height < button.size.height);
}

fn check_second_commit_file(view: &gpui::Entity<WorkspaceView>, cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(px(860.), px(500.)));
    cx.update(|window, cx| {
        let width = f32::from(window.viewport_size().width);
        view.update(cx, |ws, cx| {
            ws.sidebar_width = clamp_sidebar_width(width - 430., width);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let viewport = cx.debug_bounds("commit-files").expect("file viewport");
    let row = cx.debug_bounds("commit-file-1").expect("second file");
    assert!(row.size.width > px(100.));
    assert_eq!(row.size.height, px(ControlMetrics::FILE_ROW_HEIGHT));
    assert!(viewport.contains(&row.center()));
    assert!(
        cx.debug_bounds("commit-file-path")
            .expect("selected path")
            .size
            .width
            > px(0.)
    );
    click(cx, "commit-file-1");
    click(cx, "commit-diff-view-split");
    assert!(cx.debug_bounds("split-diff-row-1").is_some());
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.commit_file, 1);
        assert_eq!(ws.cached_diff_rows.hunks()[0].lines[0].content, "second");
    });
}

#[gpui::test]
fn scroll_large_changes_and_both_diff_layouts(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    let hunk = |count| DiffHunk {
        header: "@@".into(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                content: "line".into(),
            };
            count
        ]
        .into(),
    };
    let mut changes: Vec<_> = (0..10_000)
        .map(|i| make_change(&format!("file-{i:04}"), FileDiff::Pending))
        .collect();
    changes[0].diff = FileDiff::unified(Arc::from([hunk(200_000)]));
    changes[9999].diff = FileDiff::unified(vec![hunk(1); 10_000].into());
    snapshot.changes = changes.into();
    backend.insert_snapshot(snapshot);
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    let profile = std::env::var_os("GITTSU_PROFILE_SCROLL").is_some();
    if profile {
        profile_scroll(&view, cx, "Changes", 10_000, |ws| &ws.files_scroll_handle);
        profile_scroll(&view, cx, "Unified", 200_001, |ws| &ws.diff_scroll_handle);
        assert!(cx.debug_bounds("diff-row-200000").is_some());
        click(cx, "file-diff-view-split");
        profile_scroll(&view, cx, "Split", 200_001, |ws| &ws.diff_scroll_handle);
        assert!(cx.debug_bounds("split-diff-row-200000").is_some());
        cx.dispatch_action(ToggleDiffView);
        cx.run_until_parked();
    }
    view.update(cx, |ws, cx| {
        ws.files_scroll_handle
            .scroll_to_item(9999, gpui::ScrollStrategy::Bottom);
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.debug_bounds("file-check-9999").expect("last file");
    assert!(row.size.height > px(0.));
    cx.simulate_click(
        row.center() + gpui::point(px(60.), px(0.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state().selected_file(),
            Some(Path::new("file-9999"))
        );
    });
    if profile {
        profile_scroll(&view, cx, "Unified", 20_000, |ws| &ws.diff_scroll_handle);
        assert!(cx.debug_bounds("diff-row-19999").is_some());
        click(cx, "file-diff-view-split");
        profile_scroll(&view, cx, "Split", 20_000, |ws| &ws.diff_scroll_handle);
        assert!(cx.debug_bounds("split-diff-row-19999").is_some());
    }
}

#[gpui::test]
fn conflicts_use_explicit_editor_and_resolution_controls(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend.load_snapshot(&backend.repositories()[0]).unwrap();
    let change = &mut Arc::make_mut(&mut snap.changes)[1];
    change.staged = Some(FileStatus::Conflicted);
    change.unstaged = Some(FileStatus::Conflicted);
    backend.insert_snapshot(snap);
    let services = WorkspaceServices {
        pick_editor: Some(Arc::new(|| Some("editor.exe".into()))),
        ..WorkspaceServices::default()
    };
    let (view, ops, cx) = workspace_with_operations(cx, backend, services);
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    cx.run_until_parked();
    let row = cx.debug_bounds("file-row-1").unwrap();
    let checkbox = cx.debug_bounds("file-check-1").unwrap();
    assert!(row.size.height >= px(20.) && row.size.width - checkbox.size.width > px(100.));
    click(cx, "changes-check-all");
    click(cx, "file-check-1");
    click(cx, "file-row-1");
    view.update(cx, |ws, cx| {
        assert_eq!(ws.state.selected_file(), Some(Path::new("src/main.rs")));
        assert_eq!(ws.state.counts().conflicts, 1);
        assert_eq!(ws.state.counts().staged, 1);
        assert!(!ws.toggle_file_staged(Path::new("src/main.rs"), cx));
        assert!(ws.hunk_action_label().is_none());
        ws.request_discard(None, cx);
        assert!(ws.dialog.is_none());
    });
    assert_eq!(ops.calls(), vec![]);
    click(cx, "file-row-0");
    click(cx, "next-conflict");
    click(cx, "conflict-open");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::OpenConflict(
            "src/main.rs".into(),
            "editor.exe".into()
        )]
    );
    click(cx, "conflict-resolve");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::ResolveConflict("src/main.rs".into()))
    );
}

#[gpui::test]
fn editor_picker_ignores_a_stale_selection_and_cancellation(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend.load_snapshot(&backend.repositories()[0]).unwrap();
    for change in Arc::make_mut(&mut snap.changes) {
        change.unstaged = Some(FileStatus::Conflicted);
    }
    backend.insert_snapshot(snap);
    let calls = AtomicUsize::new(0);
    let services = WorkspaceServices {
        pick_editor: Some(Arc::new(move || {
            (calls.fetch_add(1, Ordering::SeqCst) == 0).then(|| PathBuf::from("editor.exe"))
        })),
        ..WorkspaceServices::default()
    };
    let (view, ops, cx) = workspace_with_operations(cx, backend, services);
    view.update(cx, |ws, cx| {
        ws.choose_conflict_editor(false, cx);
        ws.select_file(Path::new("src/main.rs"), cx);
    });
    cx.run_until_parked();
    click(cx, "conflict-open");
    assert_eq!(ops.calls(), vec![]);
    assert!(cx.debug_bounds("conflict-choose").is_none());
}
