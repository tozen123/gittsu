//! Pure contracts for connecting a repository to GitHub.
//!
//! The workspace talks to GitHub only through [`ForgeClient`] and stores the sign-in token
//! only through [`CredentialStore`], both injected by the composition root. Nothing here
//! performs I/O. Tokens are wrapped in [`AccessToken`], whose `Debug` output is redacted.

use std::fmt::{self, Write as _};

/// A GitHub repository identified by owner and name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitHubRepo {
    /// Account or organization login.
    pub owner: String,
    /// Repository name without `.git`.
    pub name: String,
}

impl GitHubRepo {
    /// `owner/name`.
    #[must_use]
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// Repository page on `web_base` (for example `https://github.com`).
    #[must_use]
    pub fn web_url(&self, web_base: &str) -> String {
        format!(
            "{}/{}/{}",
            web_base.trim_end_matches('/'),
            self.owner,
            self.name
        )
    }

    /// Branch page on `web_base`.
    #[must_use]
    pub fn branch_url(&self, web_base: &str, branch: &str) -> String {
        format!("{}/tree/{}", self.web_url(web_base), encode_path(branch))
    }

    /// Page that starts a pull request from `branch` into the default branch.
    #[must_use]
    pub fn compare_url(&self, web_base: &str, branch: &str) -> String {
        format!(
            "{}/compare/{}?expand=1",
            self.web_url(web_base),
            encode_path(branch)
        )
    }

    /// Page that starts a pull request from a fork's `head_owner:branch` into this repository.
    #[must_use]
    pub fn fork_compare_url(&self, web_base: &str, head_owner: &str, branch: &str) -> String {
        format!(
            "{}/compare/{}:{}?expand=1",
            self.web_url(web_base),
            encode_path(head_owner),
            encode_path(branch)
        )
    }

    /// Commit page on `web_base`.
    #[must_use]
    pub fn commit_url(&self, web_base: &str, sha: &str) -> String {
        format!("{}/commit/{}", self.web_url(web_base), encode_path(sha))
    }
}

/// Percent-encodes a branch name for a URL path, keeping `/` separators.
#[must_use]
pub fn encode_path(text: &str) -> String {
    encode(text, |b| b == b'/')
}

/// Percent-encodes a value for a URL query component.
#[must_use]
pub fn encode_query(text: &str) -> String {
    encode(text, |_| false)
}

fn encode(text: &str, keep: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') || keep(byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Maps a remote URL to a `github.com` repository. Accepts HTTPS, `ssh://`, `git://` and
/// scp-style (`git@github.com:owner/name.git`) URLs, with or without `.git`. Returns
/// `None` for any other host or a malformed path, so non-GitHub remotes cause no request.
#[must_use]
pub fn parse_github_remote(url: &str) -> Option<GitHubRepo> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "https" | "http" | "ssh" | "git" | "git+ssh"
        ) {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host.split_once(':').map_or(host, |(h, _)| h);
        (host, path)
    } else {
        // scp-style: [user@]host:path, where the path does not start with '/'.
        let (authority, path) = url.split_once(':')?;
        if authority.contains('/') || path.starts_with('/') {
            return None;
        }
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        (host, path)
    };
    let host = host.to_ascii_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    if parts.next().is_some() || !valid_owner(owner) || !valid_name(name) {
        return None;
    }
    Some(GitHubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

fn valid_owner(owner: &str) -> bool {
    (1..=39).contains(&owner.len())
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !owner.starts_with('-')
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

/// A configured remote and its fetch URL, read on a worker. Never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    /// Remote name, such as `origin`.
    pub name: String,
    /// Fetch URL as configured.
    pub fetch_url: String,
}

impl fmt::Debug for RemoteInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // URLs can carry credentials; keep them out of diagnostics.
        f.debug_struct("RemoteInfo")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Picks the GitHub repository for the active branch: the upstream remote first, then
/// `origin`, then the only GitHub remote.
#[must_use]
pub fn github_repo_for(
    remotes: &[RemoteInfo],
    upstream_remote: Option<&str>,
) -> Option<GitHubRepo> {
    let by_name = |name: &str| {
        remotes
            .iter()
            .find(|remote| remote.name == name)
            .and_then(|remote| parse_github_remote(&remote.fetch_url))
    };
    if let Some(found) = upstream_remote.and_then(by_name) {
        return Some(found);
    }
    if let Some(found) = by_name("origin") {
        return Some(found);
    }
    let mut github = remotes
        .iter()
        .filter_map(|remote| parse_github_remote(&remote.fetch_url));
    let first = github.next()?;
    github.all(|other| other == first).then_some(first)
}

/// Returns ordered `(target_repo, head_owner)` pairs for pull request lookup.
///
/// When an `upstream` remote points to a different GitHub repository than the branch's
/// push remote (a fork workflow), the upstream repository is checked first using the fork's
/// owner as `head_owner`, followed by the push repository itself.
#[must_use]
pub fn pull_request_targets(
    remotes: &[RemoteInfo],
    upstream_remote: Option<&str>,
) -> Vec<(GitHubRepo, String)> {
    let Some(push_repo) = github_repo_for(remotes, upstream_remote) else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    if let Some(upstream_repo) = remotes
        .iter()
        .find(|remote| remote.name == "upstream")
        .and_then(|remote| parse_github_remote(&remote.fetch_url))
        && upstream_repo != push_repo
    {
        targets.push((upstream_repo, push_repo.owner.clone()));
    }
    let owner = push_repo.owner.clone();
    targets.push((push_repo, owner));
    targets
}

/// Returns `true` when `branch` is a conventional repository default branch (`main` or `master`).
#[must_use]
pub fn is_default_branch(branch: &str) -> bool {
    matches!(branch, "main" | "master")
}

/// An OAuth access token. `Debug` and `Display` never reveal it.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    /// Wraps a token received from GitHub or the credential store.
    #[must_use]
    pub const fn new(token: String) -> Self {
        Self(token)
    }

    /// The secret, for the `Authorization` header and the credential store only.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken(<redacted>)")
    }
}

/// The device code GitHub issues for one sign-in attempt. Redacted like a token.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceCode(String);

impl DeviceCode {
    /// Wraps the device code from GitHub's response.
    #[must_use]
    pub const fn new(code: String) -> Self {
        Self(code)
    }

    /// The code, for the polling request only.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceCode(<redacted>)")
    }
}

/// The start of an OAuth device flow: the code the user enters on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceAuthorization {
    /// Secret code used to poll for the token.
    pub device_code: DeviceCode,
    /// Short code the user types at `verification_uri`.
    pub user_code: String,
    /// Page where the user enters the code.
    pub verification_uri: String,
    /// Seconds until the codes expire.
    pub expires_in: u64,
    /// Minimum seconds between polls.
    pub interval: u64,
}

/// Result of one device-flow poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// The user has not finished yet; poll again after the interval.
    Pending,
    /// Polling too fast; wait this many seconds between polls from now on.
    SlowDown {
        /// New minimum interval in seconds.
        interval: u64,
    },
    /// The user approved access.
    Authorized(AccessToken),
    /// The codes expired before approval.
    Expired,
    /// The user declined access.
    Denied,
}

/// The signed-in GitHub account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeAccount {
    /// Login name.
    pub login: String,
}

/// A repository the signed-in account can access, for the clone picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeRepository {
    /// `owner/name`.
    pub full_name: String,
    /// HTTPS clone URL.
    pub clone_url: String,
    /// Whether the repository is private.
    pub private: bool,
    /// Short description, if any.
    pub description: Option<String>,
}

/// Combined CI state of a commit, from commit statuses and check runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// No statuses or check runs were reported.
    None,
    /// At least one check is still running and none failed.
    Pending,
    /// Every reported check succeeded or was skipped.
    Success,
    /// At least one check failed, errored, timed out or was cancelled.
    Failure,
}

/// The open pull request for a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    /// Pull request number.
    pub number: u64,
    /// Title.
    pub title: String,
    /// Web page of the pull request.
    pub url: String,
    /// Whether the pull request is a draft.
    pub draft: bool,
    /// Head commit ID, used for the check state.
    pub head_sha: String,
}

/// Failures of GitHub requests and credential storage, with plain-language messages.
/// None of the variants carry tokens, URLs with credentials or response bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForgeError {
    /// The token is missing, revoked or lacks access.
    Unauthorized,
    /// The rate limit is exhausted until the given Unix time.
    RateLimited {
        /// Unix time in seconds when requests are allowed again.
        reset_at: u64,
    },
    /// The resource does not exist or is hidden from this account.
    NotFound,
    /// The network or TLS connection failed.
    Network(String),
    /// GitHub answered with an unexpected status or body.
    Api {
        /// HTTP status code, or 0 for an unreadable body.
        status: u16,
        /// Short description safe to display.
        message: String,
    },
    /// The OS credential store failed.
    Storage(String),
}

impl ForgeError {
    /// Short message for notices.
    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Self::Unauthorized => {
                "GitHub rejected the sign-in. Sign in again to restore access.".to_owned()
            }
            Self::RateLimited { .. } => {
                "GitHub's request limit is reached. gittsu waits until it resets.".to_owned()
            }
            Self::NotFound => "GitHub could not find that repository for this account.".to_owned(),
            Self::Network(detail) => format!("Could not reach GitHub: {detail}"),
            Self::Api { status, message } => format!("GitHub returned {status}: {message}"),
            Self::Storage(detail) => format!("Windows Credential Manager failed: {detail}"),
        }
    }

    /// Short message with a concrete rate-limit reset countdown relative to `now_unix`.
    #[must_use]
    pub fn user_message_at(&self, now_unix: u64) -> String {
        if let Self::RateLimited { reset_at } = self {
            return format_rate_limit_message(*reset_at, now_unix);
        }
        self.user_message()
    }
}

fn format_rate_limit_message(reset_at: u64, now_unix: u64) -> String {
    if reset_at <= now_unix {
        return "GitHub's request limit is reached. Try refreshing in a moment.".to_owned();
    }
    let remaining = reset_at - now_unix;
    let countdown = if remaining < 60 {
        format!("{remaining}s")
    } else if remaining < 3600 {
        let mins = remaining.div_ceil(60);
        format!("{mins}m")
    } else {
        let hours = remaining / 3600;
        let mins = (remaining % 3600).div_ceil(60);
        if mins == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {mins}m")
        }
    };
    format!("GitHub's request limit is reached. Resets in {countdown}.")
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for ForgeError {}

/// Blocking GitHub client. Every method performs network I/O, so the workspace calls it
/// only on GPUI's background executor.
pub trait ForgeClient: Send + Sync {
    /// Web origin used for browser links, such as `https://github.com`.
    fn web_base(&self) -> &str;

    /// Starts the OAuth device flow.
    ///
    /// # Errors
    /// Network failures or an unexpected response.
    fn start_device_flow(&self) -> Result<DeviceAuthorization, ForgeError>;

    /// Polls once for the token of a device flow.
    ///
    /// # Errors
    /// Network failures or an unexpected response. Pending, slow-down, expiry and denial
    /// are reported as [`DevicePoll`] values.
    fn poll_device_flow(&self, code: &DeviceCode) -> Result<DevicePoll, ForgeError>;

    /// The account the token belongs to.
    ///
    /// # Errors
    /// [`ForgeError::Unauthorized`] for a revoked token, or other request failures.
    fn account(&self, token: &AccessToken) -> Result<ForgeAccount, ForgeError>;

    /// Repositories the account can access, most recently updated first, bounded.
    ///
    /// # Errors
    /// Request failures.
    fn repositories(&self, token: &AccessToken) -> Result<Vec<ForgeRepository>, ForgeError>;

    /// The open pull request whose head is `head_owner:branch` in `repo`, if any.
    ///
    /// # Errors
    /// Request failures.
    fn pull_request(
        &self,
        token: &AccessToken,
        repo: &GitHubRepo,
        head_owner: &str,
        branch: &str,
    ) -> Result<Option<PullRequest>, ForgeError>;

    /// Combined status and check-run state of commit `sha` in `repo`.
    ///
    /// # Errors
    /// Request failures.
    fn check_state(
        &self,
        token: &AccessToken,
        repo: &GitHubRepo,
        sha: &str,
    ) -> Result<CheckState, ForgeError>;
}

/// Storage for the GitHub token. Calls may block, so the workspace runs them on workers.
pub trait CredentialStore: Send + Sync {
    /// The saved token, if any.
    ///
    /// # Errors
    /// [`ForgeError::Storage`] when the store cannot be read.
    fn load(&self) -> Result<Option<AccessToken>, ForgeError>;

    /// Saves or replaces the token.
    ///
    /// # Errors
    /// [`ForgeError::Storage`] when the store cannot be written.
    fn save(&self, token: &AccessToken) -> Result<(), ForgeError>;

    /// Removes the token. Removing a missing token succeeds.
    ///
    /// # Errors
    /// [`ForgeError::Storage`] when the store cannot be written.
    fn delete(&self) -> Result<(), ForgeError>;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn repo(owner: &str, name: &str) -> GitHubRepo {
        GitHubRepo {
            owner: owner.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn github_remotes_map_in_every_url_form() {
        for url in [
            "https://github.com/gittsu/gittsu.git",
            "https://github.com/gittsu/gittsu",
            "https://github.com/gittsu/gittsu/",
            "http://www.github.com/gittsu/gittsu.git",
            "https://user:secret@GitHub.com/gittsu/gittsu.git",
            "ssh://git@github.com/gittsu/gittsu.git",
            "ssh://git@github.com:22/gittsu/gittsu",
            "git://github.com/gittsu/gittsu.git",
            "git@github.com:gittsu/gittsu.git",
            "github.com:gittsu/gittsu",
            "  git@github.com:gittsu/gittsu.git\n",
        ] {
            assert_eq!(
                parse_github_remote(url),
                Some(repo("gittsu", "gittsu")),
                "{url}"
            );
        }
        assert_eq!(
            parse_github_remote("https://github.com/a-b/my.repo_x.git"),
            Some(repo("a-b", "my.repo_x"))
        );
        // Hosts compare case-insensitively; owner and name keep their case.
        assert_eq!(
            parse_github_remote("https://GITHUB.COM/Octo-Org/My_App.git"),
            Some(repo("Octo-Org", "My_App"))
        );
    }

    #[test]
    fn other_hosts_and_malformed_paths_are_rejected() {
        for url in [
            "https://gitlab.com/gittsu/gittsu.git",
            "https://github.com.evil.example/gittsu/gittsu",
            "https://evil.example/github.com/gittsu/gittsu",
            "https://evilgithub.com/gittsu/gittsu",
            "git@evilgithub.com:gittsu/gittsu.git",
            "git@gitlab.com:gittsu/gittsu.git",
            "https://github.com/gittsu",
            "https://github.com/gittsu/gittsu/tree/main",
            "https://github.com/-bad/repo",
            "https://github.com/owner/..",
            "https://github.com/own er/repo",
            "file:///C:/repos/gittsu",
            "C:\\repos\\gittsu",
            "../gittsu",
            "",
        ] {
            assert_eq!(parse_github_remote(url), None, "{url}");
        }
    }

    #[test]
    fn remote_choice_prefers_upstream_then_origin_then_a_unique_github_remote() {
        let remote = |name: &str, url: &str| RemoteInfo {
            name: name.to_owned(),
            fetch_url: url.to_owned(),
        };
        let remotes = [
            remote("origin", "https://github.com/me/fork.git"),
            remote("upstream", "git@github.com:org/project.git"),
            remote("mirror", "https://gitlab.com/org/project.git"),
        ];
        assert_eq!(
            github_repo_for(&remotes, Some("upstream")),
            Some(repo("org", "project"))
        );
        assert_eq!(github_repo_for(&remotes, None), Some(repo("me", "fork")));
        assert_eq!(
            github_repo_for(&remotes, Some("mirror")),
            Some(repo("me", "fork"))
        );
        let two = [
            remote("a", "https://github.com/me/one.git"),
            remote("b", "https://github.com/me/two.git"),
        ];
        assert_eq!(github_repo_for(&two, None), None, "ambiguous remotes");
        assert_eq!(github_repo_for(&two[..1], None), Some(repo("me", "one")));
        assert_eq!(github_repo_for(&[], None), None);
    }

    #[test]
    fn links_encode_branch_names() {
        let repo = repo("o", "r");
        assert_eq!(repo.slug(), "o/r");
        assert_eq!(
            repo.web_url("https://github.com/"),
            "https://github.com/o/r"
        );
        assert_eq!(
            repo.branch_url("https://github.com", "feature/a b#1"),
            "https://github.com/o/r/tree/feature/a%20b%231"
        );
        assert_eq!(
            repo.compare_url("https://github.com", "fix/ü"),
            "https://github.com/o/r/compare/fix/%C3%BC?expand=1"
        );
        assert_eq!(encode_query("me:feature/x"), "me%3Afeature%2Fx");
    }

    #[test]
    fn secrets_never_reach_debug_output() {
        let token = AccessToken::new("gho_SYNTHETIC_MARKER".to_owned());
        let code = DeviceCode::new("DEVICE_SYNTHETIC_MARKER".to_owned());
        let remote = RemoteInfo {
            name: "origin".to_owned(),
            fetch_url: "https://user:URL_SYNTHETIC_MARKER@github.com/o/r".to_owned(),
        };
        let debug = format!(
            "{token:?} {code:?} {remote:?} {:?}",
            DevicePoll::Authorized(token.clone())
        );
        assert!(!debug.contains("SYNTHETIC_MARKER"), "{debug}");
        assert_eq!(token.expose(), "gho_SYNTHETIC_MARKER");
    }

    #[test]
    fn fork_pull_request_targets_check_upstream_first_with_fork_owner() {
        let remotes = vec![
            RemoteInfo {
                name: "origin".to_owned(),
                fetch_url: "https://github.com/superdev/githubdesktoppro.git".to_owned(),
            },
            RemoteInfo {
                name: "upstream".to_owned(),
                fetch_url: "https://github.com/upstreamorg/githubdesktoppro.git".to_owned(),
            },
        ];
        assert_eq!(
            pull_request_targets(&remotes, Some("origin")),
            vec![
                (
                    repo("upstreamorg", "githubdesktoppro"),
                    "superdev".to_owned()
                ),
                (repo("superdev", "githubdesktoppro"), "superdev".to_owned()),
            ]
        );
        assert_eq!(
            repo("upstreamorg", "githubdesktoppro").fork_compare_url(
                "https://github.com",
                "superdev",
                "feat/settings"
            ),
            "https://github.com/upstreamorg/githubdesktoppro/compare/superdev:feat/settings?expand=1"
        );
    }

    #[test]
    fn default_branch_and_rate_limit_countdown_format_cleanly() {
        assert!(is_default_branch("main"));
        assert!(is_default_branch("master"));
        assert!(!is_default_branch("feat/settings"));

        assert_eq!(
            ForgeError::RateLimited { reset_at: 1_045 }.user_message_at(1_000),
            "GitHub's request limit is reached. Resets in 45s."
        );
        assert_eq!(
            ForgeError::RateLimited { reset_at: 1_720 }.user_message_at(1_000),
            "GitHub's request limit is reached. Resets in 12m."
        );
        assert_eq!(
            ForgeError::RateLimited { reset_at: 4_900 }.user_message_at(1_000),
            "GitHub's request limit is reached. Resets in 1h 5m."
        );
        assert_eq!(
            ForgeError::RateLimited { reset_at: 900 }.user_message_at(1_000),
            "GitHub's request limit is reached. Try refreshing in a moment."
        );
    }
}
