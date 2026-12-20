use super::*;

#[gpui::test]
fn live_edits_coalesce_preserve_drafts_and_stop_on_switch(cx: &mut TestAppContext) {
    let stale = std::time::Instant::now();
    let initial = make_snapshot("repo:a", "a", &[]);
    let edited = make_snapshot("repo:a", "a", &["edited.rs"]);
    let other = make_snapshot("repo:b", "b", &["b.rs"]);
    let repos = vec![initial.summary.clone(), other.summary.clone()];
    let id = other.summary.id.clone();
    let backend = Arc::new(SequencedBackend::new(vec![
        Ok(initial),
        Ok(edited),
        Ok(other),
    ]));
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend.clone(), repos, window, cx));
    cx.run_until_parked();
    let changed = backend.signals.lock().expect("lock")[0].clone();
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |input, cx| input.set_text("draft", cx));
    });
    changed(stale.into());
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).request_generation(), 1));
    for _ in 0..100 {
        changed(std::time::Instant::now().into());
    }
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.request_generation(), 2);
        assert_eq!(ws.state().selected_file(), Some(Path::new("edited.rs")));
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "draft");
        assert!(ws.last_activity.is_none());
    });
    view.update(cx, |ws, cx| ws.select_repository(id, cx));
    cx.run_until_parked();
    changed(std::time::Instant::now().into());
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.request_generation(), 3);
        assert_eq!(ws.state().selected_file(), Some(Path::new("b.rs")));
    });
    assert_eq!(backend.signals.lock().expect("lock").len(), 2);
}

#[gpui::test]
fn live_changes_defer_while_typing_in_a_dialog_and_invalidate_discard(cx: &mut TestAppContext) {
    let initial = make_snapshot("repo:a", "a", &["file"]);
    let repos = vec![initial.summary.clone()];
    let backend = Arc::new(SequencedBackend::new(vec![
        Ok(initial.clone()),
        Ok(initial.clone()),
        Ok(initial),
    ]));
    let ops = Arc::new(MockGitOperations::new());
    let services = WorkspaceServices {
        git_operations: Some(ops.clone()),
        ..WorkspaceServices::default()
    };
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend.clone(), repos, services, window, cx)
    });
    cx.run_until_parked();
    let changed = backend.signals.lock().expect("lock")[0].clone();
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_new_branch_dialog(window, cx)));
    changed(std::time::Instant::now().into());
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.request_generation(), 1);
        assert!(matches!(ws.dialog, Some(DialogState::NewBranch { .. })));
        assert!(ws.close_dialog(cx));
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.request_generation(), 2);
        ws.request_discard(None, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).dialog,
            Some(DialogState::ConfirmDiscard { .. })
        ));
    });
    changed(std::time::Instant::now().into());
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.request_generation(), 3);
        assert!(ws.dialog.is_none());
        assert!(!ws.confirm_discard(cx));
    });
    assert_eq!(ops.calls(), vec![]);
}

#[gpui::test]
fn live_watch_retries_after_disconnect_and_stays_idle_when_healthy(cx: &mut TestAppContext) {
    use std::time::Duration;
    let initial = make_snapshot("repo:a", "a", &[]);
    let repos = vec![initial.summary.clone()];
    let backend = Arc::new(SequencedBackend::new(vec![
        Ok(initial.clone()),
        Ok(initial),
    ]));
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend.clone(), repos, window, cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).request_generation(), 1));
    backend.signals.lock().expect("lock").clear();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(16));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).request_generation(), 2));
    assert_eq!(backend.signals.lock().expect("lock").len(), 1);
}

#[gpui::test]
fn scoped_refresh_reuses_only_unaffected_completed_diffs(cx: &mut TestAppContext) {
    let mut snapshot = make_snapshot("repo:a", "a", &[]);
    let mut file = make_change("src/file.rs", FileDiff::Pending);
    file.previous_path = Some("old.rs".into());
    snapshot.changes = Arc::from([file]);
    let repos = vec![snapshot.summary.clone()];
    let mut responses = vec![Ok(snapshot.clone()); 7];
    snapshot.commit_review = Some(gittsu_core::CommitReview([1; 32]));
    responses.push(Ok(snapshot));
    let backend = Arc::new(SequencedBackend::new(responses));
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend.clone(), repos, window, cx));
    cx.run_until_parked();
    let changed = backend.signals.lock().expect("lock")[0].clone();
    let hint = |path: &str| gittsu_core::ChangeHint {
        at: std::time::Instant::now(),
        paths: Some(vec![path.into()]),
    };
    let reads = || backend.diff_reads.load(Ordering::SeqCst);
    assert_eq!(reads(), 1);
    changed(hint("other.rs"));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).request_generation(), 2));
    assert_eq!(reads(), 1);
    for (index, path) in ["src/file.rs", "src", "old.rs"].into_iter().enumerate() {
        changed(hint(path));
        cx.run_until_parked();
        assert_eq!(reads(), index + 2);
    }
    changed(std::time::Instant::now().into());
    changed(hint("other.rs"));
    cx.run_until_parked();
    assert_eq!(reads(), 5);
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    assert_eq!(reads(), 6);
    // An unrelated notification cannot override a changed index/HEAD review.
    changed(hint("other.rs"));
    cx.run_until_parked();
    assert_eq!(reads(), 7);
}

#[gpui::test]
fn live_resolution_waits_for_editor_picker_then_restores_diff(cx: &mut TestAppContext) {
    let mut initial = make_snapshot("repo:a", "a", &["file.txt"]);
    let resolved = initial.clone();
    Arc::make_mut(&mut initial.changes)[0].unstaged = Some(FileStatus::Conflicted);
    let repos = vec![initial.summary.clone()];
    let backend = Arc::new(SequencedBackend::new(vec![Ok(initial), Ok(resolved)]));
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend.clone(), repos, window, cx));
    cx.run_until_parked();
    let changed = backend.signals.lock().unwrap()[0].clone();
    view.update(cx, |ws, _| ws.conflict_editor.choosing = true);
    changed(std::time::Instant::now().into());
    cx.run_until_parked();
    assert!(cx.debug_bounds("conflict-resolve").is_some());
    view.update(cx, |ws, cx| {
        assert_eq!(ws.request_generation(), 1);
        ws.conflict_editor.choosing = false;
        ws.drain_changes(cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("conflict-resolve").is_none());
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state.counts().conflicts, 0);
        assert_eq!(ws.state.selected_file(), Some(Path::new("file.txt")));
    });
}
