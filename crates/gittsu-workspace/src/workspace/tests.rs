use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use gittsu_core::mock::{MockGitBackend, MockGitOperations, MockOperationCall};
use gittsu_core::{
    BranchInfo, BranchKind, BranchSummary, CommitHistory, CommitMessage, DiffHunk, DiffLine,
    DiffLineKind, LoadState,
};
use gpui::{Focusable, TestAppContext, VisualTestContext};

use super::*;
use crate::default_keybindings;

fn make_change(path: &str, diff: FileDiff) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        previous_path: None,
        staged: None,
        unstaged: Some(FileStatus::Modified),
        diff,
    }
}

fn make_snapshot(id: &str, name: &str, files: &[&str]) -> RepositorySnapshot {
    RepositorySnapshot {
        summary: RepositorySummary {
            id: RepositoryId::new(id),
            name: name.to_owned(),
            path: PathBuf::from(format!("/virtual/{name}")),
        },
        branch: BranchInfo::named("main", None, 0, 0),
        changes: Arc::from(
            files
                .iter()
                .map(|path| {
                    make_change(
                        path,
                        FileDiff::Unavailable {
                            reason: "test".to_owned(),
                        },
                    )
                })
                .collect::<Vec<_>>(),
        ),
        history: CommitHistory::Available(Arc::from(Vec::new())),
    }
}

struct SequencedBackend {
    responses: Mutex<Vec<Result<RepositorySnapshot, GitError>>>,
}

impl SequencedBackend {
    fn new(responses: Vec<Result<RepositorySnapshot, GitError>>) -> Self {
        Self {
            responses: Mutex::new(responses),
        }
    }
}

impl GitBackend for SequencedBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        Err(GitError::RepositoryNotFound {
            path: path.to_path_buf(),
        })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        let mut guard = self.responses.lock().expect("lock poisoned");
        if guard.is_empty() {
            return Err(GitError::RepositoryNotFound {
                path: summary.path.clone(),
            });
        }
        guard.remove(0)
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        Ok(FileDiff::Unavailable {
            reason: "test".to_owned(),
        })
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        Ok(CommitDetail {
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Unavailable {
                reason: "test".to_owned(),
            },
        })
    }
}

struct CountingBackend {
    alpha: RepositorySnapshot,
    beta: RepositorySnapshot,
    alpha_calls: Arc<AtomicUsize>,
    beta_calls: Arc<AtomicUsize>,
}

impl GitBackend for CountingBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        Err(GitError::RepositoryNotFound {
            path: path.to_path_buf(),
        })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        if summary.id == self.alpha.summary.id {
            self.alpha_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.alpha.clone())
        } else {
            self.beta_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.beta.clone())
        }
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        Ok(FileDiff::Unavailable {
            reason: "test".to_owned(),
        })
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        Ok(CommitDetail {
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Unavailable {
                reason: "test".to_owned(),
            },
        })
    }
}

struct LazyDiffBackend {
    snapshot: RepositorySnapshot,
    diff_calls: Arc<AtomicUsize>,
    commit_calls: Arc<AtomicUsize>,
}

impl GitBackend for LazyDiffBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        if path == self.snapshot.summary.path {
            Ok(self.snapshot.summary.clone())
        } else {
            Err(GitError::RepositoryNotFound {
                path: path.to_path_buf(),
            })
        }
    }

    fn load_snapshot(&self, _summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        Ok(self.snapshot.clone())
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        self.diff_calls.fetch_add(1, Ordering::SeqCst);
        Ok(FileDiff::unified(Arc::from(vec![DiffHunk {
            header: "@@ -1,1 +1,1 @@".to_owned(),
            lines: Arc::from(vec![DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                content: "loaded on demand".to_owned(),
            }]),
        }])))
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        self.commit_calls.fetch_add(1, Ordering::SeqCst);
        Ok(CommitDetail {
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from(vec![PathBuf::from("src/lib.rs")]),
            diff: FileDiff::unified(Arc::from(vec![DiffHunk {
                header: "@@ -1,1 +1,1 @@ src/lib.rs".to_owned(),
                lines: Arc::from(vec![DiffLine {
                    kind: DiffLineKind::Added,
                    old_line: None,
                    new_line: Some(1),
                    content: "commit line".to_owned(),
                }]),
            }])),
        })
    }
}

#[gpui::test]
fn changes_history_switching_and_selection_work(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(default_keybindings()));

    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state().active_tab(), SidebarTab::Changes);
        assert!(ws.state().snapshot().is_some());
        assert!(ws.state().selected_file().is_some());
    });

    let first_file = cx.read(|cx| view.read(cx).state().selected_file().map(Path::to_path_buf));
    cx.dispatch_action(SelectNextItem);
    cx.run_until_parked();

    let second_file = cx.read(|cx| view.read(cx).state().selected_file().map(Path::to_path_buf));
    assert_ne!(first_file, second_file);

    cx.dispatch_action(ShowHistory);
    cx.run_until_parked();

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.state().active_tab(), SidebarTab::History);
        assert!(ws.state().selected_commit().is_some());
    });

    let first_commit = cx.read(|cx| view.read(cx).state().selected_commit().map(str::to_owned));
    cx.dispatch_action(SelectNextItem);
    cx.run_until_parked();
    let second_commit = cx.read(|cx| view.read(cx).state().selected_commit().map(str::to_owned));
    assert_ne!(first_commit, second_commit);

    cx.dispatch_action(ShowChanges);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).state().active_tab(), SidebarTab::Changes);
    });
}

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
fn toggle_theme_action_switches_between_dark_and_light_modes(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(default_keybindings()));

    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    // The default preference follows the OS; the test window reports a light appearance.
    cx.read(|cx| {
        assert_eq!(view.read(cx).theme_preference(), ThemePreference::System);
        assert_eq!(view.read(cx).theme_mode(), ThemeMode::Light);
    });

    cx.dispatch_action(ToggleTheme);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).theme_mode(), ThemeMode::Dark);
        assert_eq!(view.read(cx).theme_preference(), ThemePreference::Dark);
    });

    cx.dispatch_action(ToggleTheme);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).theme_mode(), ThemeMode::Light);
    });
}

#[gpui::test]
fn loads_pending_file_and_commit_diffs_on_demand_and_records_opened_repo(cx: &mut TestAppContext) {
    let diff_calls = Arc::new(AtomicUsize::new(0));
    let commit_calls = Arc::new(AtomicUsize::new(0));
    let recorded_paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    let repo_path = PathBuf::from("/virtual/lazy-repo");
    let snapshot = RepositorySnapshot {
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
            body: None,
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
    view.update(cx, WorkspaceView::open_repository_dialog);
    cx.run_until_parked();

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
        assert_eq!(detail.changed_files.len(), 1);
    });
}

#[gpui::test]
fn header_sections_toggle_repo_menu_and_keep_disabled_sync_inert(cx: &mut TestAppContext) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    let repo_bounds = cx
        .debug_bounds("toolbar-repo-selector")
        .expect("repository section should render");
    let branch_bounds = cx
        .debug_bounds("toolbar-branch-selector")
        .expect("branch section should render");
    let sync_bounds = cx
        .debug_bounds("toolbar-sync-action")
        .expect("sync section should render");

    // Sections sit left-to-right: repository, branch, sync; repository spans the sidebar.
    assert!(repo_bounds.origin.x < branch_bounds.origin.x);
    assert!(branch_bounds.origin.x < sync_bounds.origin.x);
    assert_eq!(repo_bounds.size.width, px(ControlMetrics::SIDEBAR_WIDTH));

    cx.simulate_click(repo_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).is_menu_open(OpenMenu::Repository)));

    cx.simulate_click(repo_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| assert!(!view.read(cx).is_menu_open(OpenMenu::Repository)));

    // Disabled branch and sync sections must not open menus or change state.
    cx.simulate_click(branch_bounds.center(), gpui::Modifiers::none());
    cx.simulate_click(sync_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| assert!(!view.read(cx).is_menu_open(OpenMenu::Repository)));
}

#[gpui::test]
fn toggling_theme_preserves_the_single_resolved_font_family(cx: &mut TestAppContext) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    let initial = cx.read(|cx| view.read(cx).theme.typography.font_family);
    assert!(Typography::FONT_FAMILY_CANDIDATES.contains(&initial));

    view.update(cx, WorkspaceView::toggle_theme);
    cx.read(|cx| {
        let theme = view.read(cx).theme;
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.typography.font_family, initial);
    });
}

#[test]
fn sidebar_width_is_clamped_to_min_max_and_main_pane_room() {
    let (min, max) = (
        ControlMetrics::SIDEBAR_MIN_WIDTH,
        ControlMetrics::SIDEBAR_MAX_WIDTH,
    );
    assert!((clamp_sidebar_width(50.0, 1600.0) - min).abs() < f32::EPSILON);
    assert!((clamp_sidebar_width(400.0, 1600.0) - 400.0).abs() < f32::EPSILON);
    assert!((clamp_sidebar_width(5000.0, 1600.0) - max).abs() < f32::EPSILON);
    // Narrow window: the main pane keeps its minimum width.
    let narrow = 900.0;
    let expected = narrow - ControlMetrics::MAIN_PANE_MIN_WIDTH;
    assert!((clamp_sidebar_width(800.0, narrow) - expected).abs() < f32::EPSILON);
    // Window too small for both minimums: never below the sidebar minimum.
    assert!((clamp_sidebar_width(800.0, 300.0) - min).abs() < f32::EPSILON);
}

#[gpui::test]
fn dragging_the_sidebar_handle_resizes_sidebar_and_repo_section(cx: &mut TestAppContext) {
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    let handle = cx
        .debug_bounds("sidebar-resize-handle")
        .expect("sidebar resize handle should render");
    let start = handle.center();
    let target = gpui::point(start.x + px(120.0), start.y);

    cx.simulate_mouse_down(start, MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(target, MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(target, MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();

    let width = cx.read(|cx| view.read(cx).sidebar_width());
    let window_width = cx.update(|window, _| f32::from(window.viewport_size().width));
    let expected = clamp_sidebar_width(f32::from(target.x), window_width);
    assert!(
        (width - expected).abs() < 0.5,
        "width {width} != {expected}"
    );
    assert!(width > ControlMetrics::SIDEBAR_WIDTH);
    cx.read(|cx| assert!(!view.read(cx).sidebar_resizing));

    let repo_bounds = cx
        .debug_bounds("toolbar-repo-selector")
        .expect("repository section should render");
    assert!((f32::from(repo_bounds.size.width) - width).abs() < 0.5);

    // Moving after release must not resize any further.
    cx.simulate_mouse_move(
        gpui::point(target.x + px(80.0), target.y),
        None,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    let after = cx.read(|cx| view.read(cx).sidebar_width());
    assert!((after - width).abs() < f32::EPSILON);
}

#[gpui::test]
fn hamburger_menu_switches_appearance_and_closes(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(default_keybindings()));
    let backend = Arc::new(MockGitBackend::standard());
    let repos = backend.repositories().to_vec();

    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, repos, window, cx));
    cx.run_until_parked();

    let menu_button = cx
        .debug_bounds("toolbar-app-menu")
        .expect("hamburger button should render");
    cx.simulate_click(menu_button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).is_menu_open(OpenMenu::App)));

    let light = cx
        .debug_bounds("app-menu-theme-light")
        .expect("light appearance item should render");
    cx.simulate_click(light.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| {
        let view = view.read(cx);
        assert_eq!(view.theme_mode(), ThemeMode::Light);
        assert!(
            !view.is_menu_open(OpenMenu::App),
            "choosing an item closes the menu"
        );
    });

    // Escape closes an open menu without touching the selection.
    cx.simulate_click(menu_button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.dispatch_action(ClearSelection);
    cx.run_until_parked();
    cx.read(|cx| assert!(!view.read(cx).is_menu_open(OpenMenu::App)));

    // Clicking outside the menu (on the backdrop) closes it too.
    cx.simulate_click(menu_button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let dark = cx
        .debug_bounds("app-menu-theme-dark")
        .expect("dark appearance item should render");
    let outside = gpui::point(dark.origin.x - px(200.0), dark.origin.y + px(200.0));
    cx.simulate_click(outside, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| {
        let view = view.read(cx);
        assert!(!view.is_menu_open(OpenMenu::App));
        assert_eq!(view.theme_mode(), ThemeMode::Light);
    });
}

fn workspace_with_operations(
    cx: &mut TestAppContext,
    backend: MockGitBackend,
    services: WorkspaceServices,
) -> (
    gpui::Entity<WorkspaceView>,
    Arc<MockGitOperations>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.bind_keys(default_keybindings());
        cx.bind_keys(gittsu_ui::text_input::keybindings());
    });
    let ops = Arc::new(MockGitOperations::new());
    let services = WorkspaceServices {
        git_operations: Some(Arc::clone(&ops) as Arc<dyn GitOperations>),
        ..services
    };
    let repos = backend.repositories().to_vec();
    let backend = Arc::new(backend);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend, repos, services, window, cx)
    });
    cx.run_until_parked();
    (view, ops, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("selector should render");
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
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
fn switch_repositories_before_the_first_commit(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("active repository fixture");
    snapshot.branch = gittsu_core::BranchInfo::unborn("main");
    snapshot.history = CommitHistory::Available(Arc::from([]));
    for change in Arc::make_mut(&mut snapshot.changes) {
        change.staged = Some(FileStatus::Added);
        change.unstaged = None;
    }
    backend.insert_snapshot(snapshot);
    let target = backend.repositories()[1].id.clone();
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).commit_blocker(cx),
            Some("Enter a commit summary")
        );
    });
    click(cx, "toolbar-repo-selector");
    click(cx, "repo-menu-item-1");
    cx.read(|cx| {
        assert_eq!(view.read(cx).active_repo_id.as_ref(), Some(&target));
        assert!(view.read(cx).open_menu.is_none());
    });
    assert_eq!(ops.calls(), Vec::<MockOperationCall>::new());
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
        assert_eq!(ws.notice_title(), Some("Committed c0ffee1 to main"));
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

#[gpui::test]
fn sync_button_pushes_and_reports_failures(cx: &mut TestAppContext) {
    // The fixture branch is one commit ahead of origin/main, so the action is Push.
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    click(cx, "toolbar-sync-action");
    assert_eq!(ops.calls(), vec![MockOperationCall::Push]);
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), Some("Pushed to origin")));

    ops.fail_next(
        "push",
        GitError::SyncRejected {
            reason: "The remote has commits you don't have.".to_owned(),
            detail: "! [rejected]".to_owned(),
        },
    );
    click(cx, "toolbar-sync-action");
    cx.read(|cx| assert_eq!(view.read(cx).notice_title(), Some("Sync rejected")));
    click(cx, "notice-dismiss");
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

    click(cx, "toolbar-branch-selector");
    cx.read(|cx| assert!(view.read(cx).is_menu_open(OpenMenu::Branch)));
    // The current branch is inert.
    click(cx, "branch-item-0");
    assert_eq!(ops.calls(), Vec::new());
    click(cx, "branch-item-2");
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
            Some(DialogState::NewBranch { error: Some(_) })
        ));
    });
    assert_eq!(ops.calls().len(), 1, "invalid names never reach Git");

    view.update(cx, |ws, cx| {
        ws.inputs
            .branch_name
            .update(cx, |input, cx| input.set_text("feature/x", cx));
    });
    click(cx, "new-branch-create");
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
        assert_eq!(
            ws.last_activity.as_ref().map(|a| a.verb.as_ref()),
            Some("Cloned")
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
fn choosing_an_appearance_persists_the_preference(cx: &mut TestAppContext) {
    let saved: Arc<Mutex<Vec<ThemePreference>>> = Arc::default();
    let saved_ref = Arc::clone(&saved);
    let services = WorkspaceServices {
        theme_preference: ThemePreference::Dark,
        save_theme_preference: Some(Arc::new(move |preference| {
            saved_ref.lock().expect("lock").push(preference);
        })),
        ..WorkspaceServices::default()
    };
    let (view, _ops, cx) = workspace_with_operations(cx, MockGitBackend::standard(), services);
    cx.read(|cx| assert_eq!(view.read(cx).theme_mode(), ThemeMode::Dark));

    click(cx, "toolbar-app-menu");
    click(cx, "app-menu-theme-system");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.theme_preference(), ThemePreference::System);
        // The test window reports a light system appearance.
        assert_eq!(ws.theme_mode(), ThemeMode::Light);
        assert_eq!(
            ws.inputs.commit_summary.read(cx).theme_mode(),
            ThemeMode::Light,
            "inputs follow the theme"
        );
    });
    assert_eq!(
        saved.lock().expect("lock").as_slice(),
        &[ThemePreference::System]
    );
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
        assert_eq!(ws.notice_title(), Some("Committed c0ffee1 to main"));
    });
    assert_eq!(ops.repositories(), vec![Some(a.clone()), Some(a)]);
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
fn modal_focus_cycles_and_restores_the_originating_control(cx: &mut TestAppContext) {
    let (view, ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    let origin = cx.read(|cx| view.read(cx).inputs.commit_summary.focus_handle(cx));
    for shortcut in ["ctrl-shift-n", "ctrl-shift-o", "discard"] {
        cx.update(|window, cx| window.focus(&origin, cx));
        if shortcut == "discard" {
            view.update(cx, |ws, cx| ws.request_discard(None, cx));
        } else {
            cx.simulate_keystrokes(shortcut);
        }
        cx.run_until_parked();
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(view.read(cx).confirm_focus.is_focused(window), "{shortcut}");
        });
        cx.simulate_keystrokes("tab escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(view.read(cx).dialog.is_none());
            assert!(origin.is_focused(window), "{shortcut}");
        });
    }
    assert_eq!(ops.calls(), vec![]);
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
fn diff_view_mode_switches_between_unified_and_split_on_changes_and_history(
    cx: &mut TestAppContext,
) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());

    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.diff_view_mode(), DiffViewMode::Unified);
        assert!(!ws.cached_diff_rows.is_empty());
        assert!(matches!(ws.split, loading::SplitProjection::Idle));
    });

    click(cx, "file-diff-view-split");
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
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.diff_view_mode(), DiffViewMode::Split);
        assert!(ws.split.rows().is_some_and(|rows| !rows.is_empty()));
    });
}

#[gpui::test]
fn status_bar_reports_fetch_activity_preserves_per_repo_and_toggles_diff_mode(
    cx: &mut TestAppContext,
) {
    let backend = MockGitBackend::standard();
    let first_id = backend.repositories()[0].id.clone();
    let second_id = backend.repositories()[1].id.clone();
    let (view, _ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());

    cx.read(|cx| {
        assert_eq!(view.read(cx).status_bar_message(), "Ready");
    });

    view.update(cx, |ws, cx| {
        assert!(ws.fetch(cx));
    });
    cx.run_until_parked();

    cx.read(|cx| {
        assert_eq!(view.read(cx).status_bar_message(), "Fetched just now");
    });

    // Switching to another repository isolates its status, and switching back restores it.
    view.update(cx, |ws, cx| ws.select_repository(second_id, cx));
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).status_bar_message(), "Ready");
    });

    view.update(cx, |ws, cx| ws.select_repository(first_id, cx));
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(view.read(cx).status_bar_message(), "Fetched just now");
    });

    click(cx, "status-bar-diff-mode");
    cx.read(|cx| {
        assert_eq!(view.read(cx).diff_view_mode(), DiffViewMode::Split);
    });
}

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
    commits[0].parents = (1..=8).map(|i| format!("commit-{i}")).collect();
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
    assert!(row.size.width > viewport.size.width);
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
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    cx.read(|cx| assert!(Arc::ptr_eq(&before, &view.read(cx).cached_commit_graph)));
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
fn switching_repository_invalidates_pending_split_projection(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let clean = backend.repositories()[1].id.clone();
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.set_diff_view_mode(DiffViewMode::Split, cx);
        assert!(matches!(
            ws.split,
            loading::SplitProjection::Preparing { .. }
        ));
        ws.select_repository(clean, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).split,
            loading::SplitProjection::Idle
        ));
    });
}
