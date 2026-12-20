use super::*;

#[gpui::test]
fn commit_uses_typed_summary_and_description_then_clears_them(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    // Without a summary, Ctrl+Enter does nothing.
    cx.dispatch_action(CommitChanges);
    cx.run_until_parked();
    assert_eq!(ops.calls(), Vec::new());

    let summary_focus = cx.read(|cx| view.read(cx).inputs.commit_summary.focus_handle(cx));
    cx.update(|window, cx| window.focus(&summary_focus, cx));
    cx.run_until_parked();
    cx.simulate_input("Fix the parser");
    let description_focus = cx.read(|cx| view.read(cx).inputs.commit_description.focus_handle(cx));
    cx.update(|window, cx| window.focus(&description_focus, cx));
    cx.run_until_parked();
    cx.simulate_input("First line");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Second line");
    cx.run_until_parked();

    cx.dispatch_action(CommitChanges);
    cx.run_until_parked();
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Commit(CommitMessage::new(
            "Fix the parser",
            "First line\nSecond line"
        ))]
    );
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "");
        assert_eq!(ws.inputs.commit_description.read(cx).text(), "");
        assert_eq!(ws.notice_title(), Some("Commit created. HEAD at c0ffee1"));
    });
}

#[gpui::test]
fn failed_commit_keeps_the_message_and_reports_the_error(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    ops.fail_next(
        "commit",
        GitError::CommandFailed {
            operation: "commit",
            message: "Hook declined".to_owned(),
            detail: "error: hook declined".to_owned(),
        },
    );
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |input, cx| input.set_text("Keep me", cx));
        assert!(ws.commit(cx));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.notice_title(), Some("Git command failed"));
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "Keep me");
    });
}

#[gpui::test]
fn discarding_requires_explicit_confirmation(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    view.update(cx, |ws, cx| ws.request_discard(None, cx));
    cx.run_until_parked();
    assert!(
        ops.calls().is_empty(),
        "opening the dialog discards nothing"
    );
    click(cx, "discard-cancel");
    cx.read(|cx| assert!(view.read(cx).dialog.is_none()));
    assert_eq!(ops.calls(), Vec::new());

    // Escape also dismisses without discarding.
    view.update(cx, |ws, cx| ws.request_discard(None, cx));
    cx.dispatch_action(ClearSelection);
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).dialog.is_none()));
    assert_eq!(ops.calls(), Vec::new());

    click(cx, "diff-discard-file");
    click(cx, "discard-confirm");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Discard(vec![PathBuf::from(
            "src/lib.rs"
        )])]
    );
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).notice_title(),
            Some("Discarded changes in 1 file")
        );
    });
}

#[gpui::test]
fn sync_button_pushes_and_reports_failures(cx: &mut TestAppContext) {
    // The fixture branch is one commit ahead of origin/main, so the action is Push.
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    assert!(cx.debug_bounds("toolbar-sync-action-count").is_some());
    click(cx, "toolbar-sync-action");
    assert_eq!(ops.calls(), vec![MockOperationCall::Push]);
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), Some("Pushed to origin")));

    assert!(cx.debug_bounds("operation-notice").is_none());
    ops.fail_next(
        "push",
        GitError::SyncRejected {
            reason: "The remote has commits you don't have.".to_owned(),
            detail: "! [rejected]".to_owned(),
        },
    );
    click(cx, "toolbar-sync-action");
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), Some("Sync rejected")));
    cx.read(|cx| assert_eq!(view.read(cx).status_bar_message(), "Sync rejected"));
    assert!(cx.debug_bounds("operation-notice").is_none());
    let bar = cx.debug_bounds("workspace-status-bar").expect("status bar");
    let activity = cx.debug_bounds("status-bar-activity").expect("status");
    assert!(bar.contains(&activity.center()));
    click(cx, "notice-toggle-details");
    assert!(cx.debug_bounds("status-details").is_some());
    click(cx, "notice-dismiss");
    assert!(cx.debug_bounds("status-details").is_none());
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), None));
}

#[gpui::test]
fn cancelling_a_remote_operation_reports_cancellation(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        assert!(ws.fetch(cx));
        assert_eq!(ws.running_operation_kind(), Some(OperationKind::Fetch));
        ws.cancel_operation(cx);
    });
    cx.run_until_parked();
    assert!(
        ops.calls().is_empty(),
        "a cancelled fetch is never recorded"
    );
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(!ws.is_operation_running());
        assert_eq!(ws.status_bar_message(), "Operation cancelled");
        assert_eq!(ws.notice_title(), Some("Operation cancelled"));
    });
}

#[gpui::test]
fn branch_menu_switches_branches_and_creates_new_ones(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let active = backend.repositories()[0].id.clone();
    backend.set_branches(
        &active,
        vec![
            BranchSummary {
                name: "main".to_owned(),
                kind: BranchKind::Local,
                is_current: true,
                upstream: Some("origin/main".to_owned()),
            },
            BranchSummary {
                name: "feature".to_owned(),
                kind: BranchKind::Local,
                is_current: false,
                upstream: None,
            },
            BranchSummary {
                name: "origin/release".to_owned(),
                kind: BranchKind::Remote,
                is_current: false,
                upstream: None,
            },
        ],
    );
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());

    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    view.update(cx, |ws, cx| {
        ws.sidebar_width = ControlMetrics::SIDEBAR_MAX_WIDTH;
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "toolbar-branch-selector");
    cx.read(|cx| assert!(view.read(cx).is_menu_open(OpenMenu::Branch)));
    let menu = cx.debug_bounds("branch-menu-popover").expect("branch menu");
    assert!(menu.right() <= px(900.) && menu.bottom() <= px(460.));
    // The current branch is inert.
    click(cx, "branch-item-0");
    assert_eq!(ops.calls(), Vec::new());
    click(cx, "branch-item-1");
    assert!(cx.debug_bounds("switch-dialog").is_some());
    cx.update(|window, cx| assert!(view.read(cx).cancel_focus.is_focused(window)));
    click(cx, "switch-stay");
    assert_eq!(ops.calls(), vec![]);
    click(cx, "toolbar-branch-selector");
    click(cx, "branch-item-2");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("switch-dialog").is_none());
    assert_eq!(ops.calls(), vec![]);
    click(cx, "toolbar-branch-selector");
    click(cx, "branch-item-2");
    assert_eq!(ops.calls(), vec![]);
    click(cx, "switch-bring");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::SwitchBranch("origin/release".to_owned())]
    );
    cx.read(|cx| assert!(!view.read(cx).is_menu_open(OpenMenu::Branch)));

    cx.dispatch_action(NewBranch);
    cx.run_until_parked();
    cx.simulate_input("bad name");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).dialog,
            Some(DialogState::NewBranch { error: Some(_), .. })
        ));
    });
    assert_eq!(ops.calls().len(), 1, "invalid names never reach Git");

    view.update(cx, |ws, cx| {
        ws.inputs
            .branch_name
            .update(cx, |input, cx| input.set_text("feature/x", cx));
    });
    click(cx, "new-branch-create");
    click(cx, "switch-bring");
    assert_eq!(
        ops.calls().last(),
        Some(&MockOperationCall::CreateBranch("feature/x".to_owned()))
    );
    cx.read(|cx| assert!(view.read(cx).dialog.is_none()));
}

#[gpui::test]
fn clone_dialog_derives_destination_clones_and_opens_the_repository(cx: &mut TestAppContext) {
    let services = WorkspaceServices {
        default_clone_dir: Some(PathBuf::from("/virtual/clones")),
        ..WorkspaceServices::default()
    };
    let (view, ops, cx) = workspace_with_operations(cx, MockGitBackend::standard(), services);

    cx.dispatch_action(CloneRepository);
    cx.run_until_parked();
    cx.simulate_input("https://example.com/team/widgets.git");
    cx.run_until_parked();
    let expected = PathBuf::from("/virtual/clones").join("widgets");
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).inputs.clone_path.read(cx).text(),
            expected.display().to_string()
        );
    });

    click(cx, "clone-start");
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::Clone(
            "https://example.com/team/widgets.git".to_owned(),
            expected.clone()
        )]
    );
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(ws.dialog.is_none());
        assert!(
            ws.notice_title()
                .is_some_and(|title| title.starts_with("Cloned "))
        );
        assert_eq!(
            ws.active_repository().map(|repo| repo.path.clone()),
            Some(expected)
        );
    });
}

#[gpui::test]
fn without_git_operations_the_workspace_stays_read_only(cx: &mut TestAppContext) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();
    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    view.update(cx, |ws, cx| {
        assert!(!ws.git_operations_available());
        assert!(!ws.toggle_all_staged(cx));
        assert_eq!(ws.hunk_action_label(), None);
        assert_eq!(ws.notice_title(), Some("Git unavailable"));
    });
}

#[gpui::test]
fn discard_is_modal_and_bound_to_the_original_snapshot(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut other = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("active");
    other.summary = backend.repositories()[1].clone();
    let id = other.summary.id.clone();
    let path = other.summary.path.clone();
    backend.insert_snapshot(other);
    let services = WorkspaceServices {
        pick_folder: Some(Arc::new(move |_| Some(path.clone()))),
        ..WorkspaceServices::default()
    };
    let (view, ops, cx) = workspace_with_operations(cx, backend, services);
    let initial = cx.read(|cx| view.read(cx).active_repo_id.clone());
    click(cx, "diff-discard-file");
    cx.simulate_keystrokes("ctrl-o ctrl-enter ctrl-shift-n");
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id, initial);
        assert!(matches!(
            ws.dialog,
            Some(DialogState::ConfirmDiscard {
                review: Some(_),
                ..
            })
        ));
    });
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|window, cx| assert!(view.read(cx).confirm_focus.is_focused(window)));
    view.update(cx, |ws, cx| ws.select_repository(id.clone(), cx));
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert!(ws.dialog.is_none());
        assert!(!ws.confirm_discard(cx));
        ws.request_discard(None, cx);
        ws.refresh(cx);
        assert!(!ws.confirm_discard(cx));
        assert!(!ws.stage_paths(vec!["a".into()], cx));
    });
    cx.run_until_parked();
    assert_eq!(ops.calls(), vec![]);
    click(cx, "diff-discard-file");
    click(cx, "discard-confirm");
    assert_eq!(ops.repositories(), vec![Some(id)]);
}

#[gpui::test]
fn commit_completion_preserves_new_edits_and_other_repository_drafts(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let a = backend.repositories()[0].id.clone();
    let b = backend.repositories()[1].id.clone();
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("first", cx));
        assert!(ws.commit(cx));
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("second", cx));
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "second");
        assert!(ws.commit(cx));
        ws.select_repository(b, cx);
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "");
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("other", cx));
    });
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "other");
        assert_eq!(ws.notice_title(), None);
        ws.select_repository(a.clone(), cx);
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "");
        assert_eq!(ws.notice_title(), Some("Commit created. HEAD at c0ffee1"));
    });
    assert_eq!(ops.repositories(), vec![Some(a.clone()), Some(a)]);
}

#[gpui::test]
fn conflicts_disable_commit_even_with_a_valid_draft(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("active");
    Arc::make_mut(&mut snap.changes)[0].staged = Some(FileStatus::Conflicted);
    backend.insert_snapshot(snap);
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |input, cx| input.set_text("valid", cx));
        assert_eq!(
            ws.commit_blocker(cx),
            Some("Resolve all conflicts before committing")
        );
        assert!(!ws.commit(cx));
    });
    assert_eq!(ops.calls(), vec![]);
}

#[gpui::test]
fn sync_progress_is_bounded_cancellable_and_clears_on_completion(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    let idle = cx.debug_bounds("toolbar-sync-action").expect("idle sync");
    for kind in [
        OperationKind::Fetch,
        OperationKind::Pull,
        OperationKind::Push,
    ] {
        let token = gittsu_core::CancellationToken::new();
        view.update(cx, |ws, cx| {
            ws.operation = Some(RunningOperation {
                kind,
                label: "Transferring a long remote name".into(),
                cancel: Some(token.clone()),
                progress: None,
            });
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("sync-progress").is_some());
        assert!(cx.debug_bounds("sync-progress-track").is_none());
        assert!(cx.debug_bounds("toolbar-sync-action-count").is_none());
        view.update(cx, |ws, cx| {
            cx.set_reduce_motion(kind == OperationKind::Pull);
            ws.operation.as_mut().expect("running").progress =
                Some(gittsu_core::OperationProgress {
                    phase: "Receiving objects".into(),
                    percent: Some(42),
                });
            cx.notify();
        });
        cx.run_until_parked();
        let track = cx
            .debug_bounds("sync-progress-track")
            .expect("measured progress");
        assert!(track.size.width > px(0.) && idle.contains(&track.center()));
        let cancel = cx.debug_bounds("toolbar-cancel-operation").expect("cancel");
        assert!(idle.contains(&cancel.center()));
        click(cx, "toolbar-cancel-operation");
        assert!(token.is_cancelled());
        assert!(cx.debug_bounds("sync-progress-track").is_none());
        cx.read(|cx| assert_eq!(view.read(cx).status_bar_message(), "Cancelling…"));
        view.update(cx, |ws, cx| {
            ws.operation = None;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("sync-progress").is_none());
        assert!(cx.debug_bounds("toolbar-sync-action-count").is_some());
    }
    assert_eq!(ops.calls(), Vec::<MockOperationCall>::new());
}

#[gpui::test]
fn stale_and_uncertain_commits_retain_the_draft_until_reviewed_retry(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("reviewed", cx));
        ws.inputs
            .commit_description
            .update(cx, |i, cx| i.set_text("body", cx));
        cx.notify();
    });
    cx.run_until_parked();
    let generation = cx.read(|cx| view.read(cx).request_generation());
    ops.fail_next(
        "commit",
        GitError::StaleContent {
            reason: "Refresh and review".into(),
        },
    );
    click(cx, "commit-submit");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(ws.request_generation() > generation);
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "reviewed");
        assert_eq!(ws.inputs.commit_description.read(cx).text(), "body");
    });
    ops.fail_next("commit", GitError::CommitUncertain);
    cx.dispatch_action(CommitChanges);
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.notice_title(), Some("Commit outcome unknown"));
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "reviewed");
    });
    assert_eq!(ops.calls().len(), 2);
    click(cx, "commit-submit");
    assert_eq!(ops.calls().len(), 3);
    cx.read(|cx| assert_eq!(view.read(cx).inputs.commit_summary.read(cx).text(), ""));
}

#[gpui::test]
fn fork_counts_follow_the_action_even_when_upstream_ahead_is_zero(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    let mut target = snap.branch.push_target.take().expect("target");
    target.remote = "fork".into();
    target.outgoing = Some(7);
    snap.branch = BranchInfo::named("main", Some("origin/stable".into()), 0, 0);
    snap.branch.push_target = Some(target.clone());
    backend.insert_snapshot(snap.clone());
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    assert!(cx.debug_bounds("toolbar-sync-action-count").is_some());
    click(cx, "toolbar-sync-action");
    assert_eq!(ops.calls(), vec![MockOperationCall::Push]);
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), Some("Pushed to fork")));
    for (tracking, expected) in [
        (gittsu_core::Tracking::Capped, MockOperationCall::Push),
        (gittsu_core::Tracking::Unknown, MockOperationCall::Fetch),
    ] {
        target.tracking = tracking;
        target.outgoing = None;
        snap.branch.push_target = Some(target.clone());
        view.update(cx, |ws, cx| {
            ws.state.apply_snapshot(snap.clone());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("toolbar-sync-action-count").is_none());
        click(cx, "toolbar-sync-action");
        assert_eq!(ops.calls().last(), Some(&expected));
    }
}

#[gpui::test]
fn unchanged_submitted_revision_survives_round_trip_until_completion(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let a = backend.repositories()[0].id.clone();
    let b = backend.repositories()[1].id.clone();
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("submitted", cx));
        assert!(ws.commit(cx));
        ws.select_repository(b, cx);
        ws.select_repository(a.clone(), cx);
        assert_eq!(ws.inputs.commit_summary.read(cx).text(), "submitted");
    });
    cx.run_until_parked();
    assert_eq!(ops.repositories(), vec![Some(a)]);
    cx.read(|cx| assert_eq!(view.read(cx).inputs.commit_summary.read(cx).text(), ""));
}

#[gpui::test]
fn missing_review_blocks_both_commit_routes(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    snap.commit_review = None;
    backend.insert_snapshot(snap);
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.inputs
            .commit_summary
            .update(cx, |i, cx| i.set_text("draft", cx));
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "commit-submit");
    cx.dispatch_action(CommitChanges);
    cx.run_until_parked();
    assert_eq!(ops.calls(), vec![]);
}

#[gpui::test]
fn startup_reads_before_git_detection_and_enables_writes_without_reloading(
    cx: &mut TestAppContext,
) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert!(ws.state.snapshot().is_some());
        assert!(!ws.git_operations_available());
        let generation = ws.request_generation;
        ws.enable_git_operations(Arc::new(MockGitOperations::new()), "2.49".into(), cx);
        assert!(ws.git_operations_available());
        assert_eq!(ws.request_generation, generation);
        assert_eq!(ws.services.git_version.as_deref(), Some("2.49"));
    });
}

#[gpui::test]
fn unstaged_only_switches_directly_and_refresh_invalidates_staged_prompt(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[1])
        .expect("second repo");
    let other = snap.summary.id.clone();
    snap.changes = Arc::from([make_change("only.txt", FileDiff::Pending)]);
    backend.insert_snapshot(snap);
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    let branch = BranchSummary {
        name: "topic".into(),
        kind: BranchKind::Local,
        is_current: false,
        upstream: None,
    };
    view.update(cx, |ws, cx| {
        assert!(ws.switch_branch(branch.clone(), cx));
        assert!(matches!(ws.dialog, Some(DialogState::ConfirmSwitch { .. })));
        ws.refresh(cx);
        assert!(!ws.confirm_branch_change(cx));
    });
    cx.run_until_parked();
    assert_eq!(ops.calls(), vec![]);
    view.update(cx, |ws, cx| ws.select_repository(other, cx));
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        assert_eq!(ws.staged_file_count(), 0);
        assert!(ws.switch_branch(branch, cx));
        assert!(ws.dialog.is_none());
    });
    cx.run_until_parked();
    assert_eq!(
        ops.calls(),
        vec![MockOperationCall::SwitchBranch("topic".into())]
    );
}
