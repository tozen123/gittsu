//! GitHub sign-in, pull request badge, browser links and clone picker through real GPUI
//! clicks, with a recording forge mock that never touches the network.
use std::time::Duration;

use gittsu_core::mock::{ForgeCall, MemoryCredentialStore, MockForgeClient};
use gittsu_core::{
    CheckState, CredentialStore, DevicePoll, ForgeError, ForgeRepository, GitHubRepo, PullRequest,
    RemoteInfo,
};

use super::*;
use crate::workspace::github::{Account, LinkKey, PullStatus};

const TOKEN: &str = "gho_SYNTHETIC_WORKSPACE_MARKER";

fn github_backend(url: &str) -> MockGitBackend {
    let mut backend = MockGitBackend::standard();
    let id = backend.repositories()[0].id.clone();
    backend.set_remotes(
        &id,
        vec![RemoteInfo {
            name: "origin".to_owned(),
            fetch_url: url.to_owned(),
        }],
    );
    backend
}

fn forge(
    token: Option<&str>,
) -> (
    WorkspaceServices,
    Arc<MockForgeClient>,
    Arc<MemoryCredentialStore>,
) {
    let client = Arc::new(MockForgeClient::new());
    let store = Arc::new(token.map_or_else(MemoryCredentialStore::default, |token| {
        MemoryCredentialStore::with_token(token)
    }));
    let services = WorkspaceServices {
        forge: Some(ForgeServices {
            client: Arc::clone(&client) as Arc<dyn gittsu_core::ForgeClient>,
            credentials: Arc::clone(&store) as Arc<dyn CredentialStore>,
        }),
        default_clone_dir: Some(PathBuf::from("C:\\clones")),
        ..WorkspaceServices::default()
    };
    (services, client, store)
}

fn octo_app() -> GitHubRepo {
    GitHubRepo {
        owner: "octo".to_owned(),
        name: "app".to_owned(),
    }
}

fn pull(number: u64) -> PullRequest {
    PullRequest {
        number,
        title: "Add feature".to_owned(),
        url: format!("https://github.com/octo/app/pull/{number}"),
        draft: false,
        head_sha: "abc123".to_owned(),
    }
}

fn pull_requests(client: &MockForgeClient) -> usize {
    client
        .calls()
        .iter()
        .filter(|call| matches!(call, ForgeCall::PullRequest(..)))
        .count()
}

fn open_app_menu(cx: &mut VisualTestContext) {
    click(cx, "toolbar-app-menu");
}

fn signed_in_login(
    view: &gpui::Entity<WorkspaceView>,
    cx: &mut VisualTestContext,
) -> Option<String> {
    cx.read(|cx| match &view.read(cx).github.account {
        Account::SignedIn { login, .. } => login.as_ref().map(ToString::to_string),
        Account::SignedOut | Account::Restoring => None,
    })
}

#[gpui::test]
fn signed_out_and_non_github_repositories_make_no_requests(cx: &mut TestAppContext) {
    let (services, client, _) = forge(None);
    let (_view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert_eq!(client.calls(), Vec::new(), "signed out: no GitHub request");
    assert!(cx.debug_bounds("toolbar-pull-request").is_none());
    assert!(
        cx.debug_bounds("toolbar-github-sign-in").is_some(),
        "signed-out prompt is shown for GitHub repositories"
    );

    // Links need only the local remote, so they work while signed out.
    // On the default branch (`main`), Create Pull Request is hidden.
    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-create-pull-request").is_none());
    click(cx, "branch-menu-open-github");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/octo/app/tree/main")
    );
    assert_eq!(client.calls(), Vec::new());

    open_app_menu(cx);
    assert!(cx.debug_bounds("app-menu-github-sign-in").is_some());
}

#[gpui::test]
fn a_non_github_remote_is_never_looked_up(cx: &mut TestAppContext) {
    let (services, client, _) = forge(Some(TOKEN));
    let (_view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://gitlab.com/octo/app.git"),
        services,
    );
    assert_eq!(client.calls(), vec![ForgeCall::Account]);
    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-popover").is_some());
    assert!(cx.debug_bounds("branch-menu-open-github").is_none());
}

#[gpui::test]
fn the_badge_shows_the_branch_pull_request_and_opens_it(cx: &mut TestAppContext) {
    let (services, client, _) = forge(Some(TOKEN));
    client.set_pull_request(&octo_app(), "main", pull(42));
    client.set_check_state("abc123", CheckState::Failure);
    let (view, _ops, cx) =
        workspace_with_operations(cx, github_backend("git@github.com:octo/app.git"), services);
    assert_eq!(
        client.calls(),
        vec![
            ForgeCall::Account,
            ForgeCall::PullRequest("octo/app".to_owned(), "main".to_owned()),
            ForgeCall::CheckState("abc123".to_owned()),
        ]
    );
    assert_eq!(signed_in_login(&view, cx).as_deref(), Some("octo-tester"));

    // The badge fits next to the utilities in a narrow window.
    cx.simulate_resize(gpui::size(px(900.), px(460.)));
    cx.run_until_parked();
    let badge = cx.debug_bounds("toolbar-pull-request").expect("badge");
    assert!(badge.right() <= px(900.) && badge.size.width >= px(48.));
    assert_eq!(
        badge.size.height,
        px(ControlMetrics::COMPACT_CONTROL_HEIGHT)
    );
    click(cx, "toolbar-pull-request");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/octo/app/pull/42")
    );

    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-create-pull-request").is_none());
    click(cx, "branch-menu-open-pull-request");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/octo/app/pull/42")
    );

    // A live refresh of the same branch reuses the result; a manual refresh asks again.
    view.update(cx, |ws, cx| ws.load_active_repository(true, cx));
    cx.run_until_parked();
    assert_eq!(pull_requests(&client), 1);
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    assert_eq!(pull_requests(&client), 2);
}

#[gpui::test]
fn a_late_pull_request_never_reaches_another_repository(cx: &mut TestAppContext) {
    let (services, client, _) = forge(Some(TOKEN));
    client.set_pull_request(&octo_app(), "main", pull(7));
    let (view, _ops, cx) =
        workspace_with_operations(cx, github_backend("https://github.com/octo/app"), services);
    assert!(cx.debug_bounds("toolbar-pull-request").is_some());

    // Start a lookup for the active repository and switch away before it completes.
    view.update(cx, |ws, cx| {
        ws.refresh_github_link(true, cx);
        ws.select_repository(RepositoryId::new("test:clean"), cx);
    });
    cx.run_until_parked();
    assert_eq!(pull_requests(&client), 2, "the late lookup ran");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.active_repo_id(), Some(&RepositoryId::new("test:clean")));
        let link = ws.active_github_link().expect("clean repository link");
        assert_eq!(link.key.repo, RepositoryId::new("test:clean"));
        assert!(link.repo.is_none(), "no remote maps to GitHub");
        assert!(matches!(link.pull, PullStatus::Hidden));
    });
    assert!(cx.debug_bounds("toolbar-pull-request").is_none());

    // Whatever order the workers finish in, the guards decide. A result for the other
    // repository is dropped even with the current generation ...
    let active = github_backend("https://github.com/octo/app")
        .load_snapshot(&MockGitBackend::standard().repositories()[0])
        .expect("active fixture");
    let key = LinkKey::of(&active);
    let late = || Some(Ok(Some((pull(99), CheckState::Success))));
    view.update(cx, |ws, cx| {
        let generation = ws.github.link_generation;
        ws.apply_github_link(generation, &key, Some(octo_app()), None, late(), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("toolbar-pull-request").is_none());

    // ... and an older generation for the right repository and branch is dropped too.
    view.update(cx, |ws, cx| ws.select_repository(key.repo.clone(), cx));
    cx.run_until_parked();
    view.update(cx, |ws, cx| {
        let stale = ws.github.link_generation.wrapping_sub(1);
        ws.apply_github_link(stale, &key, Some(octo_app()), None, late(), cx);
    });
    cx.run_until_parked();
    let shown = cx.read(
        |cx| match view.read(cx).active_github_link().map(|link| &link.pull) {
            Some(PullStatus::Open { pull, .. }) => Some(pull.number),
            _ => None,
        },
    );
    assert_eq!(shown, Some(7), "the current result stays");
}

#[gpui::test]
fn device_flow_sign_in_shows_the_code_and_saves_the_token(cx: &mut TestAppContext) {
    let (services, client, store) = forge(None);
    client.set_pull_request(&octo_app(), "main", pull(3));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    open_app_menu(cx);
    click(cx, "app-menu-github-sign-in");
    let code = cx.debug_bounds("github-user-code").expect("code is shown");
    assert!(code.size.width > px(40.));
    assert_eq!(client.calls(), vec![ForgeCall::StartDeviceFlow]);

    click(cx, "github-copy-code");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(MockForgeClient::USER_CODE.to_owned())
    );
    click(cx, "github-open-verification");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/login/device")
    );

    // Polls wait for the server interval.
    cx.executor().advance_clock(Duration::from_secs(4));
    cx.run_until_parked();
    assert_eq!(client.calls().len(), 1);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(client.calls().last(), Some(&ForgeCall::PollDeviceFlow));

    client.push_poll(Ok(DevicePoll::Authorized(gittsu_core::AccessToken::new(
        TOKEN.to_owned(),
    ))));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(cx.debug_bounds("github-sign-in-dialog").is_none());
    assert_eq!(
        store.token().map(|t| t.expose().to_owned()).as_deref(),
        Some(TOKEN)
    );
    assert_eq!(signed_in_login(&view, cx).as_deref(), Some("octo-tester"));
    cx.read(|cx| {
        let title = view.read(cx).notice_title().unwrap_or_default().to_owned();
        assert_eq!(title, "Signed in to GitHub as octo-tester");
        assert!(!title.contains("SYNTHETIC"));
    });
    assert!(cx.debug_bounds("toolbar-pull-request").is_some());

    // Signing out prompts for confirmation first; Cancel keeps the session, Confirm clears it.
    let before = client.calls().len();
    open_app_menu(cx);
    assert!(cx.debug_bounds("app-menu-github-account").is_some());
    click(cx, "app-menu-github-sign-out");
    assert!(cx.debug_bounds("github-sign-out-dialog").is_some());
    click(cx, "github-sign-out-cancel");
    assert!(cx.debug_bounds("github-sign-out-dialog").is_none());
    assert!(store.token().is_some(), "cancelling sign-out keeps token");
    assert!(cx.debug_bounds("toolbar-pull-request").is_some());

    open_app_menu(cx);
    click(cx, "app-menu-github-sign-out");
    assert!(cx.debug_bounds("github-sign-out-dialog").is_some());
    click(cx, "github-sign-out-confirm");
    assert!(cx.debug_bounds("github-sign-out-dialog").is_none());
    assert_eq!(store.token(), None);
    assert!(cx.debug_bounds("toolbar-pull-request").is_none());
    assert_eq!(client.calls().len(), before);
}

#[gpui::test]
fn slow_down_cancel_and_denial_store_nothing(cx: &mut TestAppContext) {
    let (services, client, store) = forge(None);
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    let polls = |client: &MockForgeClient| {
        client
            .calls()
            .iter()
            .filter(|call| **call == ForgeCall::PollDeviceFlow)
            .count()
    };

    // slow_down stretches the interval by at least five seconds.
    open_app_menu(cx);
    click(cx, "app-menu-github-sign-in");
    client.push_poll(Ok(DevicePoll::SlowDown { interval: 10 }));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(polls(&client), 1);
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert_eq!(polls(&client), 1);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(polls(&client), 2);

    // Cancel stops polling.
    click(cx, "github-sign-in-cancel");
    assert!(cx.debug_bounds("github-sign-in-dialog").is_none());
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(polls(&client), 2);

    // Denial explains itself and can be retried.
    open_app_menu(cx);
    click(cx, "app-menu-github-sign-in");
    client.push_poll(Ok(DevicePoll::Denied));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(cx.debug_bounds("dialog-error").is_some());
    assert!(cx.debug_bounds("github-sign-in-retry").is_some());
    assert_eq!(store.token(), None);
    assert!(cx.read(|cx| !view.read(cx).github.is_signed_in()));
}

#[gpui::test]
fn a_rejected_token_signs_out_and_clears_the_store(cx: &mut TestAppContext) {
    let (services, client, store) = forge(Some(TOKEN));
    client.set_account(Err(ForgeError::Unauthorized));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert_eq!(store.token(), None);
    assert_eq!(client.calls(), vec![ForgeCall::Account]);
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(!ws.github.is_signed_in());
        assert_eq!(ws.notice_title(), Some("GitHub sign-in expired"));
    });
}

#[gpui::test]
fn a_token_revoked_later_is_noticed_by_the_lookup(cx: &mut TestAppContext) {
    let (services, client, store) = forge(Some(TOKEN));
    client.set_pull_request_error(Some(ForgeError::Unauthorized));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert_eq!(store.token(), None);
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(!ws.github.is_signed_in());
        assert_eq!(ws.notice_title(), Some("GitHub sign-in expired"));
    });
}

#[gpui::test]
fn a_failed_lookup_is_shown_without_hiding_the_branch(cx: &mut TestAppContext) {
    let (services, client, store) = forge(Some(TOKEN));
    client.set_pull_request_error(Some(ForgeError::RateLimited { reset_at: 1 }));
    let (_view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert!(cx.debug_bounds("toolbar-pull-request-error").is_some());
    assert!(store.token().is_some(), "a rate limit keeps the sign-in");
    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-open-github").is_some());
}

#[gpui::test]
fn the_clone_picker_lists_filters_and_fills_the_url(cx: &mut TestAppContext) {
    let (services, client, _) = forge(Some(TOKEN));
    let repository = |name: &str, description: Option<&str>, private| ForgeRepository {
        full_name: format!("octo/{name}"),
        clone_url: format!("https://github.com/octo/{name}.git"),
        private,
        description: description.map(str::to_owned),
    };
    client.set_repositories(Ok(vec![
        repository("app", Some("Desktop client"), false),
        repository("tools", Some("Build scripts"), true),
        repository("docs", None, false),
    ]));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    open_app_menu(cx);
    click(cx, "app-menu-clone-repo");
    assert_eq!(client.calls().last(), Some(&ForgeCall::Repositories));
    for row in ["github-repo-0", "github-repo-1", "github-repo-2"] {
        let bounds = cx.debug_bounds(row).expect("picker row");
        assert_eq!(bounds.size.height, px(40.));
    }

    click(cx, "github-repos-filter");
    cx.simulate_input("script");
    cx.run_until_parked();
    assert!(cx.debug_bounds("github-repo-1").is_none());
    click(cx, "github-repo-0");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(
            ws.inputs.clone_url.read(cx).text(),
            "https://github.com/octo/tools.git"
        );
        assert_eq!(ws.inputs.clone_path.read(cx).text(), "C:\\clones\\tools");
    });

    // Reopening reuses the list for this sign-in.
    click(cx, "clone-cancel");
    open_app_menu(cx);
    click(cx, "app-menu-clone-repo");
    let lists = client
        .calls()
        .iter()
        .filter(|call| **call == ForgeCall::Repositories)
        .count();
    assert_eq!(lists, 1);
    assert!(
        cx.debug_bounds("github-repo-2").is_some(),
        "filter was reset"
    );
}

#[gpui::test]
fn local_edits_wait_while_the_sign_in_dialog_is_open(cx: &mut TestAppContext) {
    let initial = make_snapshot("repo:a", "a", &["file"]);
    let repos = vec![initial.summary.clone()];
    let backend = Arc::new(SequencedBackend::new(vec![
        Ok(initial.clone()),
        Ok(initial.clone()),
        Ok(initial),
    ]));
    let (services, client, _) = forge(None);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend.clone(), repos, services, window, cx)
    });
    cx.run_until_parked();
    let changed = backend.signals.lock().expect("lock")[0].clone();
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_github_sign_in(window, cx)));
    cx.run_until_parked();

    // A save elsewhere must not close the dialog while the user enters the code.
    changed(std::time::Instant::now().into());
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.request_generation(), 1);
        assert!(matches!(ws.dialog, Some(DialogState::GitHubSignIn)));
    });
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(client.calls().last(), Some(&ForgeCall::PollDeviceFlow));

    // Closing it applies the deferred refresh.
    view.update(cx, |ws, cx| assert!(ws.close_dialog(cx)));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).request_generation(), 2));
}

#[gpui::test]
fn an_offline_start_names_the_account_after_a_manual_refresh(cx: &mut TestAppContext) {
    let (services, client, store) = forge(Some(TOKEN));
    client.set_account(Err(ForgeError::Network("offline".to_owned())));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert!(
        store.token().is_some(),
        "a network failure keeps the sign-in"
    );
    assert!(cx.read(|cx| view.read(cx).github.is_signed_in()));
    assert_eq!(signed_in_login(&view, cx), None);

    client.set_account(Ok(gittsu_core::ForgeAccount {
        login: "octo-tester".to_owned(),
    }));
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();
    assert_eq!(signed_in_login(&view, cx).as_deref(), Some("octo-tester"));
}

#[gpui::test]
fn fork_pull_requests_and_owner_repo_header_and_branch_menu_hints_work(cx: &mut TestAppContext) {
    let mut backend = MockGitBackend::standard();
    let repo_id = backend.repositories()[0].id.clone();
    let mut snap = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("active");
    snap.branch = gittsu_core::BranchInfo {
        push_target: Some(gittsu_core::PushTarget {
            remote: "origin".to_owned(),
            branch: "feat/fork-pr".to_owned(),
            tracking: gittsu_core::Tracking::Known,
            outgoing: Some(0),
            fingerprint: [0; 32],
        }),
        ..gittsu_core::BranchInfo::named("feat/fork-pr", None, 0, 0)
    };
    backend.insert_snapshot(snap);
    backend.set_remotes(
        &repo_id,
        vec![
            RemoteInfo {
                name: "origin".to_owned(),
                fetch_url: "https://github.com/superdev/githubdesktoppro.git".to_owned(),
            },
            RemoteInfo {
                name: "upstream".to_owned(),
                fetch_url: "https://github.com/upstreamorg/githubdesktoppro.git".to_owned(),
            },
        ],
    );

    let (services, client, _) = forge(Some(TOKEN));
    let (view, _ops, cx) = workspace_with_operations(cx, backend, services);

    // Repository header shows `owner/repo` format when linked to GitHub.
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).displayed_repository_name(),
            "superdev/githubdesktoppro"
        );
    });

    // Unpublished feature branch shows Create Pull Request with inline publish hint.
    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-create-pull-request").is_some());
    assert!(cx.debug_bounds("branch-menu-publish-hint").is_some());
    click(cx, "toolbar-branch-selector");

    // When an upstream PR exists for the fork branch, it is found and shown in toolbar + branch menu.
    client.set_pull_request(
        &GitHubRepo {
            owner: "upstreamorg".to_owned(),
            name: "githubdesktoppro".to_owned(),
        },
        "superdev:feat/fork-pr",
        PullRequest {
            number: 88,
            title: "Add settings dialog".to_owned(),
            url: "https://github.com/upstreamorg/githubdesktoppro/pull/88".to_owned(),
            draft: true,
            head_sha: "deadbeef".to_owned(),
        },
    );
    client.set_check_state("deadbeef", CheckState::Success);
    view.update(cx, WorkspaceView::refresh);
    cx.run_until_parked();

    assert!(cx.debug_bounds("toolbar-pull-request").is_some());
    click(cx, "toolbar-branch-selector");
    assert!(cx.debug_bounds("branch-menu-open-pull-request").is_some());
    assert!(cx.debug_bounds("branch-menu-pr-meta").is_some());
}

#[gpui::test]
fn clone_picker_reload_and_offline_retry_work(cx: &mut TestAppContext) {
    let (services, client, _) = forge(Some(TOKEN));
    client.set_account(Err(ForgeError::Network("offline".to_owned())));
    client.set_repositories(Ok(vec![ForgeRepository {
        full_name: "octo/alpha".to_owned(),
        clone_url: "https://github.com/octo/alpha.git".to_owned(),
        private: false,
        description: None,
    }]));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );

    // Offline retry button in the app menu retries account lookup.
    open_app_menu(cx);
    assert!(cx.debug_bounds("app-menu-github-retry").is_some());
    client.set_account(Ok(gittsu_core::ForgeAccount {
        login: "superdev".to_owned(),
    }));
    click(cx, "app-menu-github-retry");
    assert_eq!(signed_in_login(&view, cx).as_deref(), Some("superdev"));

    // Clone picker shows loaded timestamp and reloads on refresh click.
    click(cx, "app-menu-clone-repo");
    assert!(cx.debug_bounds("github-repos-loaded-at").is_some());
    assert!(cx.debug_bounds("github-repos-refresh").is_some());
    let before = client
        .calls()
        .iter()
        .filter(|call| **call == ForgeCall::Repositories)
        .count();
    click(cx, "github-repos-refresh");
    let after = client
        .calls()
        .iter()
        .filter(|call| **call == ForgeCall::Repositories)
        .count();
    assert_eq!(after, before + 1);
}

#[gpui::test]
fn settings_dialog_navigates_sections_and_persists_preferences(cx: &mut TestAppContext) {
    let saved = Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let saved_clone = Arc::clone(&saved);
    let (mut services, _client, _) = forge(None);
    services.save_setting = Some(Arc::new(move |key: &str, value: &str| {
        saved_clone
            .lock()
            .expect("lock")
            .push((key.to_owned(), value.to_owned()));
    }));
    services.git_version = Some("2.49.0.windows.1".to_owned());

    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );

    open_app_menu(cx);
    click(cx, "app-menu-settings");
    assert!(cx.debug_bounds("settings-dialog").is_some());
    assert!(cx.debug_bounds("settings-github-connect").is_some());

    // Switch through left navigation bar sections.
    click(cx, "settings-nav-appearance");
    click(cx, "settings-theme-light");
    cx.read(|cx| assert_eq!(view.read(cx).theme_mode(), ThemeMode::Light));

    click(cx, "settings-nav-diff");
    click(cx, "settings-diff-split");
    click(cx, "settings-syntax-off");
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.diff_view_mode(), DiffViewMode::Split);
        assert!(!ws.syntax_highlighting());
    });

    for nav in [
        "settings-nav-cloning",
        "settings-nav-git",
        "settings-nav-shortcuts",
        "settings-nav-about",
    ] {
        click(cx, nav);
        assert!(cx.debug_bounds("settings-section-title").is_some());
    }

    click(cx, "settings-close");
    assert!(cx.debug_bounds("settings-dialog").is_none());

    let recorded = saved.lock().expect("lock").clone();
    assert!(recorded.contains(&("diff_view".to_owned(), "split".to_owned())));
    assert!(recorded.contains(&("syntax_highlighting".to_owned(), "false".to_owned())));
}

#[gpui::test]
fn sign_out_from_settings_prompts_before_clearing_token(cx: &mut TestAppContext) {
    let (services, _client, store) = forge(Some(TOKEN));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );

    open_app_menu(cx);
    click(cx, "app-menu-settings");
    assert!(cx.debug_bounds("settings-github-sign-out").is_some());
    click(cx, "settings-github-sign-out");
    assert!(cx.debug_bounds("github-sign-out-dialog").is_some());
    click(cx, "github-sign-out-cancel");
    assert!(store.token().is_some());
    assert!(cx.read(|cx| view.read(cx).github.is_signed_in()));

    open_app_menu(cx);
    click(cx, "app-menu-settings");
    click(cx, "settings-github-sign-out");
    click(cx, "github-sign-out-confirm");
    assert_eq!(store.token(), None);
    assert!(cx.read(|cx| !view.read(cx).github.is_signed_in()));
}

#[gpui::test]
fn pr_lookup_error_distinguishes_permission_denied_and_retries_on_click(cx: &mut TestAppContext) {
    let (services, client, _store) = forge(Some(TOKEN));
    client.set_pull_request_error(Some(ForgeError::Api {
        status: 403,
        message: "Resource not accessible by integration".to_owned(),
    }));
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        github_backend("https://github.com/octo/app.git"),
        services,
    );
    assert!(cx.debug_bounds("toolbar-pull-request-error").is_some());
    cx.read(|cx| {
        let link = view.read(cx).active_github_link().expect("link");
        assert!(matches!(
            link.pull,
            PullStatus::Failed {
                kind: crate::workspace::github::PullFailureKind::Forbidden,
                ..
            }
        ));
    });

    // Clicking the error badge retries the lookup and shows the PR once access succeeds.
    client.set_pull_request_error(None);
    client.set_pull_request(&octo_app(), "main", pull(19));
    click(cx, "toolbar-pull-request-error");
    assert!(cx.debug_bounds("toolbar-pull-request").is_some());
    assert!(cx.debug_bounds("toolbar-pull-request-error").is_none());
}

#[gpui::test]
fn recent_repositories_resolve_github_owner_repo_slugs(cx: &mut TestAppContext) {
    let (services, _client, _store) = forge(None);
    let (view, _ops, cx) = workspace_with_operations(
        cx,
        {
            let mut backend = github_backend("https://github.com/superdev/githubdesktoppro.git");
            let other = backend.repositories()[1].id.clone();
            backend.set_remotes(
                &other,
                vec![RemoteInfo {
                    name: "origin".into(),
                    fetch_url: "https://github.com/example/other.git".into(),
                }],
            );
            backend
        },
        services,
    );
    cx.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(ws.github.repo_slugs.len(), 1);
        assert_eq!(ws.displayed_repository_name(), "superdev/githubdesktoppro");
        let active_id = ws.active_repo_id().expect("active id");
        assert_eq!(
            ws.github.repo_slugs.get(active_id).map(AsRef::as_ref),
            Some("superdev/githubdesktoppro")
        );
    });
    click(cx, "toolbar-repo-selector");
    assert!(cx.debug_bounds("repo-menu-item-0").is_some());
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .github
                .repo_slugs
                .values()
                .any(|slug| slug.as_ref() == "example/other")
        );
    });
}
