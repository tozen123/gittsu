use super::*;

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
fn header_menus_dim_only_the_workspace_until_dismissed(cx: &mut TestAppContext) {
    let (_, _, cx) =
        workspace_with_operations(cx, MockGitBackend::standard(), WorkspaceServices::default());
    cx.simulate_resize(gpui::size(px(1000.), px(600.)));
    cx.run_until_parked();
    for selector in [
        "toolbar-repo-selector",
        "toolbar-branch-selector",
        "toolbar-app-menu",
    ] {
        click(cx, selector);
        let overlay = cx
            .debug_bounds("header-menu-overlay")
            .expect("menu overlay");
        assert_eq!(
            overlay.origin,
            gpui::point(px(0.), px(ControlMetrics::TOOLBAR_HEIGHT))
        );
        assert_eq!(overlay.bottom_right(), gpui::point(px(1000.), px(600.)));
        cx.simulate_click(gpui::point(px(12.), px(590.)), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("header-menu-overlay").is_none());
    }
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
fn sync_fetches_without_a_badge_when_the_upstream_matches(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let clean = backend.repositories()[1].id.clone();
    let (view, ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| ws.select_repository(clean, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toolbar-sync-action-count").is_none());
    assert!(cx.debug_bounds("status-bar-diff-mode").is_none());
    click(cx, "toolbar-sync-action");
    assert_eq!(ops.calls(), vec![MockOperationCall::Fetch]);
    assert!(cx.debug_bounds("operation-notice").is_none());
}

#[gpui::test]
fn status_bar_preserves_fetch_activity_per_repository(cx: &mut TestAppContext) {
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

    let bar = cx.debug_bounds("workspace-status-bar").expect("status bar");
    assert_eq!(bar.size.height, px(ControlMetrics::STATUS_BAR_HEIGHT));
    assert!(cx.debug_bounds("status-bar-diff-mode").is_none());
}

#[gpui::test]
fn repository_picker_survives_refresh_but_yields_to_newer_navigation(cx: &mut TestAppContext) {
    let backend = MockGitBackend::standard();
    let first = backend.repositories()[0].id.clone();
    let second = backend.repositories()[1].clone();
    let path = second.path.clone();
    let services = WorkspaceServices {
        pick_folder: Some(Arc::new(move |_| Some(path.clone()))),
        ..WorkspaceServices::default()
    };
    let (view, _, cx) = workspace_with_operations(cx, backend, services);
    // Returning focus from a native picker can start a read before its result is delivered.
    view.update(cx, |ws, cx| {
        ws.open_repository_dialog(cx);
        ws.refresh(cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id(), Some(&second.id));
        assert_eq!(ws.state().snapshot().expect("opened").summary.id, second.id);
    });
    view.update(cx, |ws, cx| {
        ws.open_repository_dialog(cx);
        ws.select_repository(first.clone(), cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&first)));
    // Returning to the origin must not make an older picker valid again.
    view.update(cx, |ws, cx| {
        ws.open_repository_dialog(cx);
        ws.select_repository(second.id.clone(), cx);
        ws.select_repository(first.clone(), cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&first)));
}

#[gpui::test]
fn open_repository_routes_stay_reachable_with_twenty_recents(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    for i in 3..20 {
        backend.insert_snapshot(make_snapshot(
            &format!("repo:{i}"),
            &format!("repo-{i}"),
            &[],
        ));
    }
    let first = backend.repositories()[0].clone();
    let second = backend.repositories()[1].clone();
    let choices = Mutex::new(vec![
        None,
        Some(second.path.clone()),
        Some(first.path.clone()),
        Some(second.path.clone()),
    ]);
    let services = WorkspaceServices {
        pick_folder: Some(Arc::new(move |_| {
            choices
                .lock()
                .expect("choices")
                .pop()
                .expect("picker invocation")
        })),
        ..WorkspaceServices::default()
    };
    let (view, _, cx) = workspace_with_operations(cx, backend, services);
    cx.simulate_resize(gpui::size(px(960.), px(480.)));
    cx.run_until_parked();
    click(cx, "toolbar-repo-selector");
    let list = cx.debug_bounds("repo-menu-list").expect("recent list");
    click(cx, "repo-menu-add");
    let open = cx
        .debug_bounds("repo-menu-open-folder")
        .expect("open button");
    assert!(list.size.height > px(40.) && list.bottom() <= px(480.));
    assert!(open.bottom() <= cx.debug_bounds("repo-menu-list").expect("list").top());
    assert!(open.bottom() <= px(480.));
    click(cx, "repo-menu-open-folder");
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&second.id)));
    click(cx, "toolbar-app-menu");
    click(cx, "app-menu-open-repo");
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&first.id)));
    cx.simulate_keystrokes("ctrl-o");
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&second.id)));
    click(cx, "toolbar-repo-selector");
    click(cx, "repo-menu-add");
    click(cx, "repo-menu-open-folder");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(ws.open_menu.is_none());
        assert_eq!(
            ws.state()
                .snapshot()
                .expect("cancel preserves checkout")
                .summary
                .id,
            second.id
        );
    });
}

#[gpui::test]
fn repository_picker_filters_grouped_rows_and_opens_clone(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    for i in 3..20 {
        let snapshot = make_snapshot(&format!("repo:{i}"), &format!("checkout-{i}"), &[]);
        let id = snapshot.summary.id.clone();
        backend.insert_snapshot(snapshot);
        backend.set_remotes(
            &id,
            vec![gittsu_core::RemoteInfo {
                name: "origin".into(),
                fetch_url: format!("https://github.com/team/project-{i}.git"),
            }],
        );
    }
    let target = backend.repositories()[19].id.clone();
    let (view, _, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    cx.run_until_parked();
    click(cx, "toolbar-repo-selector");
    cx.simulate_input("TEAM/project-19");
    cx.run_until_parked();
    let list = cx.debug_bounds("repo-menu-list").expect("filtered list");
    let row = cx
        .debug_bounds("repo-menu-item-19")
        .expect("matching repository");
    let name = cx.debug_bounds("repo-menu-name-19").expect("usable name");
    assert!(list.contains(&row.center()) && row.size.height == px(ControlMetrics::CONTROL_HEIGHT));
    assert!(name.size.width > px(100.) && row.contains(&name.center()));
    assert!(cx.debug_bounds("repo-menu-item-0").is_none());
    click(cx, "repo-menu-item-19");
    cx.read(|cx| assert_eq!(view.read(cx).active_repo_id(), Some(&target)));
    click(cx, "toolbar-repo-selector");
    cx.simulate_input("not-in-list");
    cx.run_until_parked();
    assert!(cx.debug_bounds("repo-menu-empty").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("repo-menu-list").is_none());
    click(cx, "toolbar-repo-selector");
    assert!(cx.debug_bounds("repo-menu-item-0").is_some());
    click(cx, "repo-menu-add");
    click(cx, "repo-menu-clone");
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).dialog,
            Some(DialogState::Clone { .. })
        ));
    });
}
