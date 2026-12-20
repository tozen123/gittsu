use super::*;

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("target row is rendered");
    cx.simulate_mouse_down(bounds.center(), MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn changes_context_menu_supports_ignore_discard_stage_and_copy(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    // Verify menu stays within a constrained viewport when right-clicking a non-default row.
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    cx.run_until_parked();

    right_click(cx, "file-row-1");
    let menu = cx
        .debug_bounds("context-menu-popover")
        .expect("context menu opens");
    assert!(menu.right() <= px(900.));
    assert!(menu.bottom() <= px(460.));
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state.selected_file(),
            Some(Path::new("src/main.rs")),
            "right-clicking selects the file"
        );
    });

    // Copy relative path.
    click(cx, "ctx-change-copy-rel-path");
    assert!(cx.debug_bounds("context-menu-popover").is_none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("src/main.rs".to_owned())
    );

    // Ignore file shows confirmation prompt before writing .gitignore.
    right_click(cx, "file-row-1");
    click(cx, "ctx-change-ignore-file");
    assert!(cx.debug_bounds("ignore-dialog").is_some());
    assert!(ops.calls().is_empty(), "ignore waits for confirmation");
    click(cx, "ignore-confirm");
    assert!(cx.debug_bounds("ignore-dialog").is_none());
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::AddToGitignore("src/main.rs".to_owned()))
    );

    // Ignore by extension prompts with *.rs.
    right_click(cx, "file-row-1");
    click(cx, "ctx-change-ignore-ext");
    assert!(cx.debug_bounds("ignore-dialog").is_some());
    click(cx, "ignore-confirm");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::AddToGitignore("*.rs".to_owned()))
    );

    // Discard opens the single-file discard confirmation dialog.
    right_click(cx, "file-row-1");
    click(cx, "ctx-change-discard");
    assert!(cx.debug_bounds("discard-dialog").is_some());
    click(cx, "discard-cancel");
    assert!(cx.debug_bounds("discard-dialog").is_none());
}

#[gpui::test]
fn history_context_menu_supports_amend_branch_tag_and_commit_actions(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    view.update(cx, |ws, cx| ws.set_tab(SidebarTab::History, cx));
    cx.run_until_parked();

    // Right-click HEAD commit: Amend pre-fills summary & body, prompts before amending.
    right_click(cx, "commit-row-0");
    assert!(cx.debug_bounds("context-menu-popover").is_some());
    click(cx, "ctx-commit-amend");
    assert!(cx.debug_bounds("amend-commit-dialog").is_some());
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).inputs.amend_summary.read(cx).text(),
            "feat: initial workspace commit"
        );
    });
    view.update(cx, |ws, cx| {
        ws.inputs
            .amend_summary
            .update(cx, |input, cx| input.set_text("feat: amended summary", cx));
    });
    cx.run_until_parked();
    click(cx, "amend-confirm");
    assert!(cx.debug_bounds("amend-commit-dialog").is_none());
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::AmendCommit(CommitMessage::new(
            "feat: amended summary",
            "Extended commit description."
        )))
    );

    // Right-click HEAD commit: Undo Commit prompts first, then soft-resets.
    right_click(cx, "commit-row-0");
    click(cx, "ctx-commit-undo");
    assert!(cx.debug_bounds("commit-action-dialog").is_some());
    click(cx, "commit-action-confirm");
    assert_eq!(ops.calls().last(), Some(&MockOperationCall::UndoLastCommit));

    // Right-click older commit: Copy SHA.
    let old_sha = "7c31b04d9e2f8a1c6b4d2e9f0a3c5b7d8e1f2a3b";
    right_click(cx, "commit-row-1");
    click(cx, "ctx-commit-copy-sha");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(old_sha.to_owned())
    );

    // Create Branch from Commit prompts with New Branch dialog and targets old_sha.
    right_click(cx, "commit-row-1");
    click(cx, "ctx-commit-create-branch");
    assert!(cx.debug_bounds("new-branch-dialog").is_some());
    cx.simulate_input("feat/from-commit");
    cx.run_until_parked();
    click(cx, "new-branch-create");
    click(cx, "switch-bring");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::CreateBranchAt(
            "feat/from-commit".to_owned(),
            old_sha.to_owned()
        ))
    );

    // Create Tag prompts with Create Tag dialog and tags old_sha.
    right_click(cx, "commit-row-1");
    click(cx, "ctx-commit-create-tag");
    assert!(cx.debug_bounds("create-tag-dialog").is_some());
    cx.simulate_input("v0.1.0");
    cx.run_until_parked();
    click(cx, "create-tag-confirm");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::CreateTag(
            "v0.1.0".to_owned(),
            old_sha.to_owned()
        ))
    );

    // Revert, Cherry-pick, and Checkout Commit each prompt before running.
    for (menu_id, expected) in [
        (
            "ctx-commit-revert",
            MockOperationCall::RevertCommit(old_sha.to_owned()),
        ),
        (
            "ctx-commit-cherry-pick",
            MockOperationCall::CherryPick(old_sha.to_owned()),
        ),
        (
            "ctx-commit-checkout",
            MockOperationCall::CheckoutCommit(old_sha.to_owned()),
        ),
    ] {
        right_click(cx, "commit-row-1");
        click(cx, menu_id);
        assert!(cx.debug_bounds("commit-action-dialog").is_some());
        click(cx, "commit-action-confirm");
        assert_eq!(ops.calls().last(), Some(&expected));
    }
}

#[gpui::test]
fn opened_commit_and_its_files_have_distinct_context_actions(cx: &mut TestAppContext) {
    let mock = MockGitBackend::standard();
    let mut snapshot = mock
        .load_snapshot(&mock.repositories()[0])
        .expect("snapshot");
    let mut commit = snapshot.history.commits()[0].clone();
    commit.diff = FileDiff::Pending;
    snapshot.history = CommitHistory::Available(Arc::from([commit]));
    let root = snapshot.summary.clone();
    let resolved = Arc::new(Mutex::new(Vec::new()));
    let requests = resolved.clone();
    let services = WorkspaceServices {
        shell_target: Some(Arc::new(move |base, relative| {
            requests
                .lock()
                .expect("requests")
                .push((base.to_owned(), relative.to_owned()));
            None
        })),
        ..WorkspaceServices::default()
    };
    let backend = Arc::new(LazyDiffBackend {
        snapshot,
        diff_calls: Arc::default(),
        commit_calls: Arc::default(),
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend, vec![root.clone()], services, window, cx)
    });
    cx.simulate_resize(gpui::size(px(900.), px(500.)));
    cx.run_until_parked();
    right_click(cx, "file-row-1");
    click(cx, "ctx-change-reveal");
    click(cx, "sidebar-tab-history");
    right_click(cx, "commit-metadata");
    assert!(cx.debug_bounds("ctx-commit-copy-sha").is_some());
    click(cx, "ctx-commit-reveal");
    let row = cx.debug_bounds("commit-file-1").expect("second file");
    assert!(row.size.width > px(100.));
    assert!(
        cx.debug_bounds("commit-files")
            .expect("viewport")
            .contains(&row.center())
    );
    right_click(cx, "commit-file-1");
    cx.read(|cx| assert_eq!(view.read(cx).commit_file, 1));
    assert!(cx.debug_bounds("ctx-change-discard").is_none());
    assert!(cx.debug_bounds("ctx-change-stage").is_none());
    click(cx, "ctx-change-copy-rel-path");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("tests/lib.rs")
    );
    right_click(cx, "commit-file-path");
    click(cx, "ctx-change-reveal");
    assert!(cx.debug_bounds("context-menu-popover").is_none());
    assert_eq!(
        *resolved.lock().expect("requests"),
        vec![
            (root.path.clone(), PathBuf::from("src/main.rs")),
            (root.path.clone(), PathBuf::new()),
            (root.path, PathBuf::from("tests/lib.rs")),
        ]
    );
}

#[gpui::test]
fn conflict_menu_keeps_copy_without_ordinary_file_actions(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend.load_snapshot(&backend.repositories()[0]).unwrap();
    Arc::make_mut(&mut snap.changes)[1].unstaged = Some(FileStatus::Conflicted);
    backend.insert_snapshot(snap);
    let (_, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    right_click(cx, "file-row-1");
    assert!(cx.debug_bounds("ctx-change-stage").is_none());
    assert!(cx.debug_bounds("ctx-change-unstage").is_none());
    assert!(cx.debug_bounds("ctx-change-discard").is_none());
    click(cx, "ctx-change-copy-rel-path");
    assert_eq!(ops.calls(), vec![]);
}
