use super::*;

#[gpui::test]
fn repository_switching_and_failure_states_transition_cleanly(cx: &mut TestAppContext) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();
    let clean_repo_id = repos[1].id.clone();
    let broken_repo_id = repos[2].id.clone();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    view.update(cx, |ws, cx| ws.select_repository(clean_repo_id.clone(), cx));
    cx.run_until_parked();

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id(), Some(&clean_repo_id));
        assert!(
            ws.state()
                .snapshot()
                .is_some_and(RepositorySnapshot::is_clean)
        );
    });

    view.update(cx, |ws, cx| {
        ws.select_repository(broken_repo_id.clone(), cx);
    });
    cx.run_until_parked();

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id(), Some(&broken_repo_id));
        assert_eq!(ws.status_bar_message(), "Repository load failed");
        assert!(matches!(ws.state().load_state(), LoadState::Failed(_)));
        assert!(ws.state().snapshot().is_none());
    });
}

#[gpui::test]
fn stale_background_response_from_previous_repo_is_discarded(cx: &mut TestAppContext) {
    let alpha = make_snapshot("repo:a", "alpha", &["a.rs"]);
    let beta = make_snapshot("repo:b", "beta", &["b.rs"]);

    let alpha_calls = Arc::new(AtomicUsize::new(0));
    let beta_calls = Arc::new(AtomicUsize::new(0));

    let repos = vec![alpha.summary.clone(), beta.summary.clone()];
    let backend = Arc::new(CountingBackend {
        alpha: alpha.clone(),
        beta: beta.clone(),
        alpha_calls: Arc::clone(&alpha_calls),
        beta_calls: Arc::clone(&beta_calls),
    });

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));

    let stale_generation = cx.read(|cx| view.read(cx).request_generation());
    assert_eq!(stale_generation, 1);

    view.update(cx, |ws, cx| {
        ws.select_repository(beta.summary.id.clone(), cx);
    });
    let active_generation = cx.read(|cx| view.read(cx).request_generation());
    assert_eq!(active_generation, 2);

    cx.run_until_parked();
    assert_eq!(beta_calls.load(Ordering::SeqCst), 1);

    view.update(cx, |ws, cx| {
        ws.apply_background_result(
            &alpha.summary.id,
            stale_generation,
            Ok((alpha.clone(), Arc::default())),
            cx,
        );
    });
    view.update(cx, |ws, cx| {
        ws.apply_background_result(
            &alpha.summary.id,
            active_generation,
            Ok((alpha.clone(), Arc::default())),
            cx,
        );
    });

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id(), Some(&beta.summary.id));
        let snapshot = ws.state().snapshot().expect("repo B should be loaded");
        assert_eq!(snapshot.summary.id, beta.summary.id);
        assert_eq!(ws.state().selected_file(), Some(Path::new("b.rs")));
    });
}

#[gpui::test]
fn refresh_preserves_existing_file_selection_and_clears_removed_file(cx: &mut TestAppContext) {
    let initial = make_snapshot("repo:seq", "seq", &["first.rs", "second.rs"]);
    let refresh_keeps_second = make_snapshot("repo:seq", "seq", &["second.rs", "third.rs"]);
    let refresh_removes_second = make_snapshot("repo:seq", "seq", &["third.rs"]);

    let repos = vec![initial.summary.clone()];
    let backend = Arc::new(SequencedBackend::new(vec![
        Ok(initial),
        Ok(refresh_keeps_second),
        Ok(refresh_removes_second),
    ]));

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    view.update(cx, |ws, cx| ws.select_file(Path::new("second.rs"), cx));
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state().selected_file(),
            Some(Path::new("second.rs"))
        );
    });

    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state().selected_file(),
            Some(Path::new("second.rs"))
        );
    });

    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).state().selected_file(), None);
    });
}

#[gpui::test]
fn operations_are_serialized_and_refresh_the_repository(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    let generation = cx.read(|cx| view.read(cx).request_generation());

    view.update(cx, |ws, cx| {
        assert!(ws.stage_paths(vec![PathBuf::from("a")], cx));
        assert!(ws.is_operation_running());
        assert!(
            !ws.unstage_paths(vec![PathBuf::from("b")], cx),
            "a second operation must wait for the first"
        );
    });
    cx.run_until_parked();

    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Stage(vec![PathBuf::from("a")])]
    );
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(!ws.is_operation_running());
        assert!(
            ws.request_generation() > generation,
            "operations refresh status"
        );
    });
}

#[gpui::test]
fn mismatched_snapshot_never_becomes_a_command_target(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let first = backend.repositories()[0].id.clone();
    let second = backend
        .load_snapshot(&backend.repositories()[1])
        .expect("other");
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.apply_background_result(
            &first,
            ws.request_generation(),
            Ok((second, Arc::default())),
            cx,
        );
        assert!(matches!(ws.state.load_state(), LoadState::Failed(_)));
        assert!(!ws.stage_paths(vec!["a".into()], cx));
    });
    assert_eq!(ops.calls(), vec![]);
}

#[gpui::test]
fn failed_refresh_overrides_previous_activity_until_recovery(cx: &mut TestAppContext) {
    let (view, _, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        let id = ws.active_repo_id.clone().expect("repository");
        ws.record_activity(&id, "Fetched", cx);
        ws.refresh(cx);
        ws.apply_background_result(
            &id,
            ws.request_generation(),
            Err(GitError::BackendFailure {
                message: "refresh failed".into(),
                detail: String::new(),
            }),
            cx,
        );
        assert_eq!(ws.status_bar_message(), "Repository load failed");
        assert!(ws.state.snapshot().is_none());
        ws.refresh(cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).status_bar_message(), "Refreshed just now"));
}

#[gpui::test]
fn initial_folder_pins_root_before_status_and_never_rediscovers_on_retry(cx: &mut TestAppContext) {
    let snap = make_snapshot("canonical", "nested", &[]);
    let root = snap.summary.clone();
    let failure = || {
        Err(GitError::RepositoryNotFound {
            path: root.path.clone(),
        })
    };
    let mut backend = SequencedBackend::new(vec![failure(), Ok(snap.clone()), failure(), Ok(snap)]);
    backend.discovery = Some(root.clone());
    let backend = Arc::new(backend);
    let services = WorkspaceServices {
        initial_folder: Some(root.path.join("subfolder")),
        git_operations: Some(Arc::new(MockGitOperations::new())),
        ..WorkspaceServices::default()
    };
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend.clone(), vec![root.clone()], services, window, cx)
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.active_repository(), Some(&root));
        assert_eq!(ws.repositories.len(), 1);
        assert!(ws.state.load_state().error().is_some());
        assert!(!ws.stage_paths(vec!["file".into()], cx));
        ws.select_repository(root.id.clone(), cx);
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert!(ws.state.snapshot().is_some());
        ws.refresh(cx);
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert!(ws.state.load_state().error().is_some());
        assert_eq!(ws.active_repository(), Some(&root));
        ws.refresh(cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).state.snapshot().is_some()));
    assert_eq!(backend.discoveries.load(Ordering::SeqCst), 1);
    assert_eq!(*backend.roots.lock().expect("reads"), vec![root; 4]);
}

#[gpui::test]
fn saved_checkout_never_discovers_an_ancestor(cx: &mut TestAppContext) {
    let root = make_snapshot("nested", "nested", &[]).summary;
    let mut backend = SequencedBackend::new(Vec::new());
    backend.discovery = Some(make_snapshot("parent", "parent", &[]).summary);
    let backend = Arc::new(backend);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::new(backend.clone(), vec![root.clone()], window, cx)
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repository(), Some(&root));
        assert!(ws.state.load_state().error().is_some());
    });
    assert_eq!(backend.discoveries.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn verified_status_is_browsable_before_history_and_preserves_selection(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let full = backend.load_snapshot(&backend.repositories()[0]).unwrap();
    let mut other = full.clone();
    other.summary = backend.repositories()[1].clone();
    other.history = CommitHistory::Loading;
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    view.update(cx, |ws, cx| {
        ws.state.begin_load(false);
        ws.show_verified_changes(other, cx);
        assert!(ws.state.snapshot().is_none());
        let mut preview = full.clone();
        preview.history = CommitHistory::Loading;
        ws.show_verified_changes(preview, cx);
        assert!(ws.state.load_state().is_loading());
        assert!(!ws.toggle_all_staged(cx));
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.debug_bounds("file-row-1").unwrap();
    let check = cx.debug_bounds("file-check-1").unwrap();
    assert!(row.size.height >= px(20.) && row.size.width - check.size.width > px(100.));
    click(cx, "file-row-1");
    view.update(cx, |ws, cx| {
        assert_eq!(ws.state.selected_file(), Some(Path::new("src/main.rs")));
        ws.apply_background_result(
            &full.summary.id,
            ws.request_generation,
            Ok((full.clone(), Arc::default())),
            cx,
        );
        assert_eq!(ws.state.selected_file(), Some(Path::new("src/main.rs")));
        assert!(ws.state.selected_commit().is_some());
        assert!(!ws.state.load_state().is_loading());
    });
    assert_eq!(ops.calls(), vec![]);
}
