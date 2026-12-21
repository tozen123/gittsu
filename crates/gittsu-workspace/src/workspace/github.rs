//! GitHub sign-in, the active branch's pull request, browser links and the clone picker.
//!
//! Every request runs the injected [`ForgeClient`] on GPUI's background executor. Nothing
//! is requested while signed out, and pull requests are looked up only for a repository
//! whose remote maps to github.com. Each result carries the generation it was started
//! with and the repository and branch it describes, so a late answer never reaches another
//! repository, branch or account. Tokens stay inside [`AccessToken`] and are never shown.

mod render;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gittsu_core::{
    AccessToken, CheckState, CredentialStore, DevicePoll, ForgeAccount, ForgeClient, ForgeError,
    ForgeRepository, GitHubRepo, PullRequest, RepositoryId, RepositorySnapshot, RepositorySummary,
    TextQuery, github_repo_for, pull_request_targets,
};
use gittsu_ui::NoticeTone;
use gpui::{ClipboardItem, Context, Focusable, SharedString, Task, Window};

use super::WorkspaceView;
use super::git_actions::{DialogState, NoticeState};

/// GitHub client and token storage injected by the composition root. Without them every
/// GitHub control stays hidden.
#[derive(Clone)]
pub struct ForgeServices {
    /// Blocking GitHub client, called only on GPUI's background executor.
    pub client: Arc<dyn ForgeClient>,
    /// Storage for the sign-in token, called only on GPUI's background executor.
    pub credentials: Arc<dyn CredentialStore>,
}

/// Sign-in state of the GitHub account.
#[derive(Default)]
pub(super) enum Account {
    /// No token. No GitHub request is made.
    #[default]
    SignedOut,
    /// Reading the saved token and confirming it with GitHub.
    Restoring,
    /// A token is available. `login` is `None` when GitHub could not be reached.
    SignedIn {
        token: AccessToken,
        login: Option<SharedString>,
    },
}

/// Progress of the device-flow dialog.
pub(super) enum SignInStep {
    Requesting,
    Waiting {
        user_code: SharedString,
        verification_uri: SharedString,
        copied: bool,
    },
    Finishing,
    Failed(SharedString),
}

/// Repository and branch a link result describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkKey {
    pub(super) repo: RepositoryId,
    /// Checked-out branch with commits. `None` when detached or unborn.
    pub(super) branch: Option<String>,
    /// Remote the branch pushes to, used to pick the GitHub repository.
    remote: Option<String>,
    /// Branch name on that remote, the pull request head.
    pub(super) head: Option<String>,
    /// Whether the branch tracks a remote branch, so a pull request can be opened.
    pub(super) published: bool,
}

impl LinkKey {
    pub(super) fn of(snapshot: &RepositorySnapshot) -> Self {
        let info = &snapshot.branch;
        let branch = info.name().filter(|_| !info.is_unborn()).map(str::to_owned);
        let target = info.push_target.as_ref();
        Self {
            repo: snapshot.summary.id.clone(),
            remote: target.map(|target| target.remote.clone()),
            head: target
                .map(|target| target.branch.clone())
                .or_else(|| branch.clone()),
            published: info.upstream().is_some(),
            branch,
        }
    }
}

/// Category of a failed pull request lookup so the toolbar can display an accurate label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PullFailureKind {
    RateLimited,
    NotFound,
    Forbidden,
    Other,
}

impl PullFailureKind {
    const fn from_error(error: &ForgeError) -> Self {
        match error {
            ForgeError::RateLimited { .. } => Self::RateLimited,
            ForgeError::NotFound => Self::NotFound,
            ForgeError::Api { status: 403, .. } => Self::Forbidden,
            _ => Self::Other,
        }
    }
}

/// Pull request state of the active branch.
pub(super) enum PullStatus {
    /// Signed out, no branch, or not a GitHub repository: nothing is shown.
    Hidden,
    Loading,
    NoPullRequest,
    Open {
        pull: PullRequest,
        checks: CheckState,
    },
    Failed {
        kind: PullFailureKind,
        message: SharedString,
    },
}

/// What gittsu knows about the active branch on GitHub.
pub(super) struct Link {
    pub(super) key: LinkKey,
    signed_in: bool,
    /// The GitHub repository the push remote maps to, from local configuration.
    pub(super) repo: Option<GitHubRepo>,
    /// Upstream GitHub repository when this repository is a fork with a distinct `upstream` remote.
    pub(super) upstream_repo: Option<GitHubRepo>,
    pub(super) pull: PullStatus,
}

/// Repositories of the signed-in account for the clone picker.
#[derive(Default)]
pub(super) enum RepoList {
    #[default]
    Idle,
    Loading,
    Loaded {
        all: Arc<[ForgeRepository]>,
        /// Indices into `all` matching the filter, prepared when the filter changes.
        shown: Arc<[usize]>,
        /// When this list was fetched, for relative-time display in the picker.
        loaded_at: Instant,
    },
    Failed(SharedString),
}

#[derive(Default)]
pub(super) struct GitHubState {
    pub(super) account: Account,
    account_generation: u64,
    account_task: Option<Task<()>>,
    pub(super) sign_in: Option<SignInStep>,
    sign_in_task: Option<Task<()>>,
    pub(super) link: Option<Link>,
    pub(super) link_generation: u64,
    link_task: Option<Task<()>>,
    pub(super) repos: RepoList,
    repos_generation: u64,
    repos_task: Option<Task<()>>,
    /// Cached `owner/repo` labels resolved locally from `.git/config` for recent repositories.
    pub(super) repo_slugs: HashMap<RepositoryId, SharedString>,
    repo_slugs_task: Option<Task<()>>,
}

impl GitHubState {
    fn token(&self) -> Option<&AccessToken> {
        match &self.account {
            Account::SignedIn { token, .. } => Some(token),
            Account::SignedOut | Account::Restoring => None,
        }
    }

    pub(super) const fn is_signed_in(&self) -> bool {
        matches!(self.account, Account::SignedIn { .. })
    }

    fn next_account(&mut self) -> u64 {
        self.account_generation = self.account_generation.wrapping_add(1);
        self.account_generation
    }
}

/// Outcome of reading the saved token at startup.
enum Restore {
    None,
    SignedIn(AccessToken, Option<String>),
    Expired(Result<(), ForgeError>),
    StoreFailed(ForgeError),
}

pub(super) type PullLookup = Result<Option<(PullRequest, CheckState)>, ForgeError>;

const EXPIRED_CODE: &str = "The code expired before sign-in finished. Try again.";

/// Seconds added to the poll interval on `slow_down`, as RFC 8628 requires.
const SLOW_DOWN_STEP: u64 = 5;

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn forge_notice(title: &str, error: &ForgeError) -> NoticeState {
    NoticeState {
        tone: NoticeTone::Error,
        title: title.to_owned().into(),
        message: Some(error.user_message_at(now_unix()).into()),
        detail: None,
        show_detail: false,
    }
}

fn lookup_pull(
    client: &dyn ForgeClient,
    token: &AccessToken,
    targets: &[(GitHubRepo, String)],
    head: &str,
) -> PullLookup {
    let mut last_not_found = false;
    for (target_repo, head_owner) in targets {
        match client.pull_request(token, target_repo, head_owner, head) {
            Ok(Some(pull)) => {
                // Missing Checks / Status permissions should never hide an open pull request.
                let checks = match client.check_state(token, target_repo, &pull.head_sha) {
                    Ok(state) => state,
                    Err(ForgeError::NotFound | ForgeError::Api { status: 403, .. }) => {
                        CheckState::None
                    }
                    Err(error) => return Err(error),
                };
                return Ok(Some((pull, checks)));
            }
            Ok(None) => {
                last_not_found = false;
            }
            Err(ForgeError::NotFound) => {
                last_not_found = true;
            }
            Err(error) => return Err(error),
        }
    }
    if last_not_found {
        return Err(ForgeError::NotFound);
    }
    Ok(None)
}

impl WorkspaceView {
    /// Whether GitHub services were injected.
    pub(super) const fn github_enabled(&self) -> bool {
        self.services.forge.is_some()
    }

    /// Reads the saved token on a worker and confirms the account with GitHub.
    pub(super) fn restore_github(&mut self, cx: &mut Context<Self>) {
        let Some(forge) = self.services.forge.clone() else {
            return;
        };
        self.github.account = Account::Restoring;
        let generation = self.github.next_account();
        let work = cx.background_executor().spawn(async move {
            let token = match forge.credentials.load() {
                Ok(Some(token)) => token,
                Ok(None) => return Restore::None,
                Err(error) => return Restore::StoreFailed(error),
            };
            match forge.client.account(&token) {
                Ok(account) => Restore::SignedIn(token, Some(account.login)),
                // A revoked token is useless; remove it so it is not tried again.
                Err(ForgeError::Unauthorized) => Restore::Expired(forge.credentials.delete()),
                // Offline: keep the token. A manual refresh asks for the account again.
                Err(_) => Restore::SignedIn(token, None),
            }
        });
        self.github.account_task = Some(cx.spawn(async move |this, cx| {
            let restored = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.github.account_generation != generation {
                    return;
                }
                view.github.account = Account::SignedOut;
                match restored {
                    Restore::None => {}
                    Restore::SignedIn(token, login) => {
                        view.github.account = Account::SignedIn {
                            token,
                            login: login.map(Into::into),
                        };
                    }
                    Restore::Expired(cleared) => view.report_expired(cleared),
                    Restore::StoreFailed(error) => {
                        view.notice =
                            Some(forge_notice("Could not read the GitHub sign-in", &error));
                    }
                }
                view.refresh_github_link(true, cx);
                cx.notify();
            });
        }));
    }

    fn report_expired(&mut self, cleared: Result<(), ForgeError>) {
        self.notice = Some(match cleared {
            Ok(()) => NoticeState {
                tone: NoticeTone::Info,
                title: "GitHub sign-in expired".into(),
                message: Some(
                    "Sign in again from the application menu to see pull requests.".into(),
                ),
                detail: None,
                show_detail: false,
            },
            Err(error) => forge_notice("Could not remove the expired GitHub sign-in", &error),
        });
    }

    /// Connects GitHub from Settings, starting device flow when configured or informing the user.
    pub(super) fn connect_github_from_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(cx);
        if self.github_enabled() {
            self.open_github_sign_in(window, cx);
        } else {
            self.notice = Some(NoticeState {
                tone: NoticeTone::Info,
                title: "GitHub OAuth App not configured in this build".into(),
                message: Some(
                    "Provide GITTSU_GITHUB_CLIENT_ID when building or launching gittsu to connect."
                        .into(),
                ),
                detail: None,
                show_detail: false,
            });
            cx.notify();
        }
    }

    /// Opens the device-flow dialog and requests a code.
    pub fn open_github_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.github_enabled()
            || self.dialog.is_some()
            || !matches!(self.github.account, Account::SignedOut)
        {
            return;
        }
        self.open_menu = None;
        self.return_focus = window.focused(cx);
        self.dialog = Some(DialogState::GitHubSignIn);
        window.focus(&self.cancel_focus, cx);
        self.start_device_flow(cx);
        cx.notify();
    }

    fn sign_in_open(&self, dialog: u64) -> bool {
        self.dialog_generation == dialog && matches!(self.dialog, Some(DialogState::GitHubSignIn))
    }

    /// Requests a device code, shows it and polls until GitHub answers. Closing the dialog
    /// stops the polling at its next step.
    pub(super) fn start_device_flow(&mut self, cx: &mut Context<Self>) {
        let Some(forge) = self.services.forge.clone() else {
            return;
        };
        self.github.sign_in = Some(SignInStep::Requesting);
        let dialog = self.dialog_generation;
        self.github.sign_in_task = Some(cx.spawn(async move |this, cx| {
            let client = Arc::clone(&forge.client);
            let started = cx
                .background_executor()
                .spawn(async move { client.start_device_flow() })
                .await;
            let auth = match started {
                Ok(auth) => auth,
                Err(error) => {
                    let _ = this.update(cx, |view, cx| {
                        view.finish_sign_in(dialog, Err(error.user_message().into()), cx);
                    });
                    return;
                }
            };
            let shown = this
                .update(cx, |view, cx| {
                    if !view.sign_in_open(dialog) {
                        return false;
                    }
                    view.github.sign_in = Some(SignInStep::Waiting {
                        user_code: auth.user_code.clone().into(),
                        verification_uri: auth.verification_uri.clone().into(),
                        copied: false,
                    });
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !shown {
                return;
            }
            let mut interval = auth.interval.max(1);
            let mut waited = 0;
            let outcome: Result<(AccessToken, ForgeAccount), SharedString> = loop {
                if waited >= auth.expires_in {
                    break Err(EXPIRED_CODE.into());
                }
                cx.background_executor()
                    .timer(Duration::from_secs(interval))
                    .await;
                waited += interval;
                if !this
                    .update(cx, |view, _| view.sign_in_open(dialog))
                    .unwrap_or(false)
                {
                    return;
                }
                let client = Arc::clone(&forge.client);
                let code = auth.device_code.clone();
                let poll = cx
                    .background_executor()
                    .spawn(async move { client.poll_device_flow(&code) })
                    .await;
                match poll {
                    Ok(DevicePoll::Pending) => {}
                    Ok(DevicePoll::SlowDown { interval: next }) => {
                        interval = next.max(interval + SLOW_DOWN_STEP);
                    }
                    Ok(DevicePoll::Authorized(token)) => {
                        let _ = this.update(cx, |view, cx| {
                            if view.sign_in_open(dialog) {
                                view.github.sign_in = Some(SignInStep::Finishing);
                                cx.notify();
                            }
                        });
                        let forge = forge.clone();
                        break cx
                            .background_executor()
                            .spawn(async move {
                                let account = forge.client.account(&token)?;
                                forge.credentials.save(&token)?;
                                Ok((token, account))
                            })
                            .await
                            .map_err(|error: ForgeError| error.user_message().into());
                    }
                    Ok(DevicePoll::Expired) => break Err(EXPIRED_CODE.into()),
                    Ok(DevicePoll::Denied) => break Err("Sign-in was declined on GitHub.".into()),
                    Err(error) => break Err(error.user_message().into()),
                }
            };
            let _ = this.update(cx, |view, cx| view.finish_sign_in(dialog, outcome, cx));
        }));
    }

    fn finish_sign_in(
        &mut self,
        dialog: u64,
        outcome: Result<(AccessToken, ForgeAccount), SharedString>,
        cx: &mut Context<Self>,
    ) {
        if !self.sign_in_open(dialog) {
            return;
        }
        match outcome {
            Ok((token, account)) => {
                self.github.next_account();
                self.github.sign_in = None;
                self.github.repos = RepoList::Idle;
                self.notice = Some(NoticeState::success(format!(
                    "Signed in to GitHub as {}",
                    account.login
                )));
                self.github.account = Account::SignedIn {
                    token,
                    login: Some(account.login.into()),
                };
                self.dismiss_dialog(cx);
                self.refresh_github_link(true, cx);
            }
            Err(message) => self.github.sign_in = Some(SignInStep::Failed(message)),
        }
        cx.notify();
    }

    /// Copies the device code to the clipboard.
    pub(super) fn copy_github_code(&mut self, cx: &mut Context<Self>) {
        if let Some(SignInStep::Waiting {
            user_code, copied, ..
        }) = self.github.sign_in.as_mut()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(user_code.to_string()));
            *copied = true;
            cx.notify();
        }
    }

    /// Opens the page where the device code is entered.
    pub(super) fn open_github_verification(&self, cx: &mut Context<Self>) {
        if let Some(SignInStep::Waiting {
            verification_uri, ..
        }) = &self.github.sign_in
            && verification_uri.starts_with("https://")
        {
            cx.open_url(verification_uri);
        }
    }

    /// Resolves `owner/repo` labels for recent repositories from local `.git/config` on a worker.
    pub(super) fn resolve_recent_repo_slugs(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<RepositorySummary> = self
            .repositories
            .iter()
            .filter(|repo| !self.github.repo_slugs.contains_key(&repo.id))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let work = cx.background_executor().spawn(async move {
            let mut resolved = Vec::new();
            for repo in missing {
                if let Ok(remotes) = backend.load_remotes(&repo)
                    && let Some(gh) = github_repo_for(&remotes, None)
                {
                    resolved.push((repo.id, SharedString::from(gh.slug())));
                }
            }
            resolved
        });
        self.github.repo_slugs_task = Some(cx.spawn(async move |this, cx| {
            let resolved = work.await;
            if resolved.is_empty() {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                for (id, slug) in resolved {
                    view.github.repo_slugs.insert(id, slug);
                }
                view.update_repository_rows(cx);
                cx.notify();
            });
        }));
    }

    /// Prompts for confirmation before signing out of GitHub.
    pub fn request_github_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.github.is_signed_in() {
            return;
        }
        self.open_menu = None;
        if self.dialog.is_none() {
            self.return_focus = window.focused(cx);
        }
        self.dialog_generation = self.dialog_generation.wrapping_add(1);
        self.dialog = Some(DialogState::ConfirmGitHubSignOut);
        window.focus(&self.cancel_focus, cx);
        cx.notify();
    }

    /// Confirms the sign-out prompt and clears the GitHub session.
    pub(super) fn confirm_github_sign_out(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.dialog, Some(DialogState::ConfirmGitHubSignOut)) {
            return;
        }
        self.dismiss_dialog(cx);
        self.sign_out_of_github(cx);
    }

    /// Forgets the token here and in Windows Credential Manager.
    pub fn sign_out_of_github(&mut self, cx: &mut Context<Self>) {
        if !self.github.is_signed_in() {
            return;
        }
        self.open_menu = None;
        self.end_github_session(false, cx);
    }

    /// GitHub rejected the token: sign out and say why.
    fn github_session_expired(&mut self, cx: &mut Context<Self>) {
        if self.github.is_signed_in() {
            self.end_github_session(true, cx);
        }
    }

    fn end_github_session(&mut self, expired: bool, cx: &mut Context<Self>) {
        let Some(forge) = self.services.forge.clone() else {
            return;
        };
        let generation = self.github.next_account();
        self.github.account = Account::SignedOut;
        self.github.repos = RepoList::Idle;
        self.github.repos_task = None;
        self.refresh_github_link(true, cx);
        let credentials = Arc::clone(&forge.credentials);
        let work = cx
            .background_executor()
            .spawn(async move { credentials.delete() });
        self.github.account_task = Some(cx.spawn(async move |this, cx| {
            let cleared = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.github.account_generation != generation {
                    return;
                }
                if expired {
                    view.report_expired(cleared);
                } else {
                    view.notice = Some(match cleared {
                        Ok(()) => NoticeState::success("Signed out of GitHub"),
                        Err(error) => forge_notice("Could not remove the GitHub sign-in", &error),
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Maps the active branch to GitHub after a snapshot or account change. Repeated
    /// snapshots of the same branch reuse the result unless `force` is set, so live
    /// refreshes cause no requests.
    pub(super) fn refresh_github_link(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(services) = self.services.forge.clone() else {
            return;
        };
        if force {
            self.retry_github_account(cx);
        }
        let Some(snapshot) = self.state.snapshot() else {
            self.github.link = None;
            self.github.link_task = None;
            return;
        };
        let key = LinkKey::of(snapshot);
        let token = self.github.token().cloned();
        let signed_in = token.is_some();
        if !force
            && self
                .github
                .link
                .as_ref()
                .is_some_and(|link| link.key == key && link.signed_in == signed_in)
        {
            return;
        }
        self.github.link_generation = self.github.link_generation.wrapping_add(1);
        let generation = self.github.link_generation;
        // Keep the shown state of the same branch while it is checked again.
        let (repo, upstream_repo, pull) = match self.github.link.take() {
            Some(link) if link.key == key && link.signed_in == signed_in => {
                (link.repo, link.upstream_repo, link.pull)
            }
            _ => (None, None, PullStatus::Loading),
        };
        self.github.link = Some(Link {
            key: key.clone(),
            signed_in,
            repo,
            upstream_repo,
            pull: if signed_in { pull } else { PullStatus::Hidden },
        });
        let summary = snapshot.summary.clone();
        let backend = Arc::clone(&self.backend);
        let client = Arc::clone(&services.client);
        let lookup = key.clone();
        let work = cx.background_executor().spawn(async move {
            // Local configuration only. The URLs never leave this worker.
            let remotes = backend.load_remotes(&summary).unwrap_or_default();
            let repo = github_repo_for(&remotes, lookup.remote.as_deref());
            let targets = pull_request_targets(&remotes, lookup.remote.as_deref());
            let upstream_repo = targets
                .first()
                .filter(|(first, _)| repo.as_ref().is_some_and(|push| push != first))
                .map(|(first, _)| first.clone());
            let pull = match (&targets.is_empty(), &token, &lookup.branch, &lookup.head) {
                (false, Some(token), Some(_), Some(head)) => {
                    Some(lookup_pull(client.as_ref(), token, &targets, head))
                }
                _ => None,
            };
            (repo, upstream_repo, pull)
        });
        self.github.link_task = Some(cx.spawn(async move |this, cx| {
            let (repo, upstream_repo, pull) = work.await;
            let _ = this.update(cx, |view, cx| {
                view.apply_github_link(generation, &key, repo, upstream_repo, pull, cx);
            });
        }));
    }

    /// Asks for the account again after a startup without network, so the menu can name it.
    pub(super) fn retry_github_account(&mut self, cx: &mut Context<Self>) {
        let (Some(services), Account::SignedIn { token, login: None }) =
            (self.services.forge.clone(), &self.github.account)
        else {
            return;
        };
        let token = token.clone();
        let generation = self.github.account_generation;
        let work = cx
            .background_executor()
            .spawn(async move { services.client.account(&token) });
        self.github.account_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.github.account_generation != generation {
                    return;
                }
                match result {
                    Ok(account) => {
                        if let Account::SignedIn { login, .. } = &mut view.github.account {
                            *login = Some(account.login.into());
                        }
                    }
                    Err(ForgeError::Unauthorized) => view.github_session_expired(cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn apply_github_link(
        &mut self,
        generation: u64,
        key: &LinkKey,
        repo: Option<GitHubRepo>,
        upstream_repo: Option<GitHubRepo>,
        pull: Option<PullLookup>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.github.link_generation
            || self.active_repo_id.as_ref() != Some(&key.repo)
            || self.state.snapshot().map(LinkKey::of).as_ref() != Some(key)
        {
            tracing::debug!("discarding stale GitHub link result");
            return;
        }
        let status = match pull {
            None => PullStatus::Hidden,
            Some(Ok(None)) => PullStatus::NoPullRequest,
            Some(Ok(Some((pull, checks)))) => PullStatus::Open { pull, checks },
            Some(Err(ForgeError::Unauthorized)) => {
                self.github_session_expired(cx);
                return;
            }
            Some(Err(error)) => {
                tracing::warn!(error = %error, "GitHub pull request lookup failed");
                PullStatus::Failed {
                    kind: PullFailureKind::from_error(&error),
                    message: error.user_message_at(now_unix()).into(),
                }
            }
        };
        if let Some(gh) = &repo {
            self.github
                .repo_slugs
                .insert(key.repo.clone(), SharedString::from(gh.slug()));
            self.update_repository_rows(cx);
        }
        if let Some(link) = self.github.link.as_mut() {
            link.repo = repo;
            link.upstream_repo = upstream_repo;
            link.pull = status;
        }
        cx.notify();
    }

    /// Link state for the snapshot on screen, never one left from another repository.
    pub(super) fn active_github_link(&self) -> Option<&Link> {
        let link = self.github.link.as_ref()?;
        let snapshot = self.state.snapshot()?;
        (snapshot.summary.id == link.key.repo).then_some(link)
    }

    /// Opens `url` in the browser and closes the menus.
    pub(super) fn open_in_browser(&mut self, url: &str, cx: &mut Context<Self>) {
        self.open_menu = None;
        cx.open_url(url);
        cx.notify();
    }

    /// Loads the account's repositories for the clone picker once per sign-in, or forces a
    /// fresh load when `reload` is set.
    pub(super) fn load_github_repositories(&mut self, reload: bool, cx: &mut Context<Self>) {
        let (Some(forge), Some(token)) =
            (self.services.forge.clone(), self.github.token().cloned())
        else {
            return;
        };
        if !reload
            && matches!(
                self.github.repos,
                RepoList::Loading | RepoList::Loaded { .. }
            )
        {
            return;
        }
        if reload && matches!(self.github.repos, RepoList::Loading) {
            return;
        }
        self.github.repos = RepoList::Loading;
        self.github.repos_generation = self.github.repos_generation.wrapping_add(1);
        let generation = self.github.repos_generation;
        let account = self.github.account_generation;
        let work = cx
            .background_executor()
            .spawn(async move { forge.client.repositories(&token) });
        self.github.repos_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.github.repos_generation != generation
                    || view.github.account_generation != account
                {
                    return;
                }
                view.github.repos = match result {
                    Ok(repositories) => RepoList::Loaded {
                        all: repositories.into(),
                        shown: Arc::from([]),
                        loaded_at: Instant::now(),
                    },
                    Err(ForgeError::Unauthorized) => {
                        view.github_session_expired(cx);
                        return;
                    }
                    Err(error) => RepoList::Failed(error.user_message_at(now_unix()).into()),
                };
                view.refilter_github_repositories(cx);
            });
        }));
        cx.notify();
    }

    /// Recomputes the shown repositories after the picker filter changes.
    pub(super) fn refilter_github_repositories(&mut self, cx: &mut Context<Self>) {
        let query = TextQuery::new(self.inputs.github_filter.read(cx).text());
        if let RepoList::Loaded { all, shown, .. } = &mut self.github.repos {
            *shown = all
                .iter()
                .enumerate()
                .filter(|(_, repo)| {
                    query.as_ref().is_none_or(|query| {
                        query.matches(&repo.full_name)
                            || repo
                                .description
                                .as_deref()
                                .is_some_and(|text| query.matches(text))
                    })
                })
                .map(|(index, _)| index)
                .collect();
        }
        cx.notify();
    }

    /// Fills the clone dialog from a picked repository.
    pub(super) fn choose_github_repository(&mut self, index: usize, cx: &mut Context<Self>) {
        let RepoList::Loaded { all, .. } = &self.github.repos else {
            return;
        };
        let Some(url) = all.get(index).map(|repo| repo.clone_url.clone()) else {
            return;
        };
        self.inputs
            .clone_url
            .update(cx, |input, cx| input.set_text(url, cx));
        self.on_clone_url_changed(cx);
    }

    /// Prepares the clone picker when the clone dialog opens.
    pub(super) fn reset_github_picker(&mut self, cx: &mut Context<Self>) {
        if !self.github.is_signed_in() {
            return;
        }
        self.inputs
            .github_filter
            .update(cx, |input, cx| input.set_text("", cx));
        self.refilter_github_repositories(cx);
        self.load_github_repositories(false, cx);
    }

    /// Focus stop of the picker filter for dialog Tab order.
    pub(super) fn github_filter_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        self.github
            .is_signed_in()
            .then(|| self.inputs.github_filter.focus_handle(cx))
    }
}
