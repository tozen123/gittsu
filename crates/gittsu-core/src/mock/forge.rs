//! Recording GitHub client and in-memory credential store for workspace tests.
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};

use crate::forge::{
    AccessToken, CheckState, CredentialStore, DeviceAuthorization, DeviceCode, DevicePoll,
    ForgeAccount, ForgeClient, ForgeError, ForgeRepository, GitHubRepo, PullRequest,
};

/// One recorded [`ForgeClient`] request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForgeCall {
    /// [`ForgeClient::start_device_flow`].
    StartDeviceFlow,
    /// [`ForgeClient::poll_device_flow`].
    PollDeviceFlow,
    /// [`ForgeClient::account`].
    Account,
    /// [`ForgeClient::repositories`].
    Repositories,
    /// [`ForgeClient::pull_request`] with the repository slug and branch.
    PullRequest(String, String),
    /// [`ForgeClient::check_state`] with the commit ID.
    CheckState(String),
}

/// Scripted [`ForgeClient`] that records every call and never touches the network.
#[derive(Debug)]
pub struct MockForgeClient {
    calls: Mutex<Vec<ForgeCall>>,
    polls: Mutex<VecDeque<Result<DevicePoll, ForgeError>>>,
    account: Mutex<Result<ForgeAccount, ForgeError>>,
    repositories: Mutex<Result<Vec<ForgeRepository>, ForgeError>>,
    pull_requests: Mutex<HashMap<(String, String), PullRequest>>,
    pull_error: Mutex<Option<ForgeError>>,
    checks: Mutex<HashMap<String, CheckState>>,
}

impl Default for MockForgeClient {
    fn default() -> Self {
        Self {
            calls: Mutex::default(),
            polls: Mutex::default(),
            account: Mutex::new(Ok(ForgeAccount {
                login: "octo-tester".to_owned(),
            })),
            repositories: Mutex::new(Ok(Vec::new())),
            pull_requests: Mutex::default(),
            pull_error: Mutex::default(),
            checks: Mutex::default(),
        }
    }
}

impl MockForgeClient {
    /// Device code returned by [`ForgeClient::start_device_flow`].
    pub const USER_CODE: &'static str = "WDJB-MJHT";

    /// Creates a client with a signed-in account `octo-tester` and no pull requests.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls made so far.
    #[must_use]
    pub fn calls(&self) -> Vec<ForgeCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Queues the result of the next device-flow poll. Without one, polls stay pending.
    pub fn push_poll(&self, poll: Result<DevicePoll, ForgeError>) {
        self.polls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(poll);
    }

    /// Sets the result of [`ForgeClient::account`].
    pub fn set_account(&self, account: Result<ForgeAccount, ForgeError>) {
        *self.account.lock().unwrap_or_else(PoisonError::into_inner) = account;
    }

    /// Sets the result of [`ForgeClient::repositories`].
    pub fn set_repositories(&self, repositories: Result<Vec<ForgeRepository>, ForgeError>) {
        *self
            .repositories
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = repositories;
    }

    /// Adds the open pull request for `branch` in `repo`.
    pub fn set_pull_request(&self, repo: &GitHubRepo, branch: &str, pull: PullRequest) {
        self.pull_requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((repo.slug(), branch.to_owned()), pull);
    }

    /// Makes every pull request lookup fail with `error`, or succeed again with `None`.
    pub fn set_pull_request_error(&self, error: Option<ForgeError>) {
        *self
            .pull_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = error;
    }

    /// Sets the check state of commit `sha`.
    pub fn set_check_state(&self, sha: &str, state: CheckState) {
        self.checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(sha.to_owned(), state);
    }

    fn record(&self, call: ForgeCall) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl ForgeClient for MockForgeClient {
    fn web_base(&self) -> &'static str {
        "https://github.com"
    }

    fn start_device_flow(&self) -> Result<DeviceAuthorization, ForgeError> {
        self.record(ForgeCall::StartDeviceFlow);
        Ok(DeviceAuthorization {
            device_code: DeviceCode::new("mock-device-code".to_owned()),
            user_code: Self::USER_CODE.to_owned(),
            verification_uri: "https://github.com/login/device".to_owned(),
            expires_in: 900,
            interval: 5,
        })
    }

    fn poll_device_flow(&self, _code: &DeviceCode) -> Result<DevicePoll, ForgeError> {
        self.record(ForgeCall::PollDeviceFlow);
        self.polls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Ok(DevicePoll::Pending))
    }

    fn account(&self, _token: &AccessToken) -> Result<ForgeAccount, ForgeError> {
        self.record(ForgeCall::Account);
        self.account
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn repositories(&self, _token: &AccessToken) -> Result<Vec<ForgeRepository>, ForgeError> {
        self.record(ForgeCall::Repositories);
        self.repositories
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn pull_request(
        &self,
        _token: &AccessToken,
        repo: &GitHubRepo,
        head_owner: &str,
        branch: &str,
    ) -> Result<Option<PullRequest>, ForgeError> {
        self.record(ForgeCall::PullRequest(repo.slug(), branch.to_owned()));
        if let Some(error) = self
            .pull_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Err(error);
        }
        let guard = self
            .pull_requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(guard
            .get(&(repo.slug(), format!("{head_owner}:{branch}")))
            .or_else(|| guard.get(&(repo.slug(), branch.to_owned())))
            .cloned())
    }

    fn check_state(
        &self,
        _token: &AccessToken,
        _repo: &GitHubRepo,
        sha: &str,
    ) -> Result<CheckState, ForgeError> {
        self.record(ForgeCall::CheckState(sha.to_owned()));
        Ok(self
            .checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(sha)
            .copied()
            .unwrap_or(CheckState::None))
    }
}

/// In-memory [`CredentialStore`].
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    token: Mutex<Option<AccessToken>>,
}

impl MemoryCredentialStore {
    /// A store that already holds `token`.
    #[must_use]
    pub fn with_token(token: &str) -> Self {
        Self {
            token: Mutex::new(Some(AccessToken::new(token.to_owned()))),
        }
    }

    /// The stored token, if any.
    #[must_use]
    pub fn token(&self) -> Option<AccessToken> {
        self.token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn load(&self) -> Result<Option<AccessToken>, ForgeError> {
        Ok(self.token())
    }

    fn save(&self, token: &AccessToken) -> Result<(), ForgeError> {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(token.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), ForgeError> {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}
