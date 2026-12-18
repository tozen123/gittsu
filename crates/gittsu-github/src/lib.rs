//! Blocking GitHub client for gittsu: OAuth device flow and the few REST reads the
//! workspace needs.
//!
//! Every call blocks, so the workspace runs them on GPUI's background executor. TLS uses
//! the operating system through `native-tls`, which is Schannel and the Windows certificate
//! store on Windows. The client tracks GitHub's rate limit and refuses further requests
//! until the reset instead of exceeding it, and it revalidates cached responses with
//! `ETag` / `If-None-Match`. Tokens travel only in the `Authorization` header and never
//! appear in errors, `Debug` output or logs.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gittsu_core::forge::{
    AccessToken, CheckState, DeviceAuthorization, DeviceCode, DevicePoll, ForgeAccount,
    ForgeClient, ForgeError, ForgeRepository, GitHubRepo, PullRequest, encode_path, encode_query,
};
use serde_json::Value;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// OAuth scope requested at sign-in. Pull requests and checks of private repositories
/// require `repo` for OAuth Apps; gittsu only reads with it.
pub const OAUTH_SCOPE: &str = "repo";

/// Most repositories listed in the clone picker (five pages of 100).
pub const MAX_REPOSITORIES: usize = 500;

const PAGE_SIZE: usize = 100;
const API_VERSION: &str = "2022-11-28";
const MAX_MESSAGE: usize = 160;

/// Where the client sends requests. Tests point both bases at a local server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubConfig {
    /// OAuth App client ID (public, not a secret).
    pub client_id: String,
    /// REST API origin, normally `https://api.github.com`.
    pub api_base: String,
    /// Web origin for OAuth and browser links, normally `https://github.com`.
    pub web_base: String,
}

impl GitHubConfig {
    /// Configuration for github.com with the given OAuth App client ID.
    #[must_use]
    pub fn github_com(client_id: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            api_base: "https://api.github.com".to_owned(),
            web_base: "https://github.com".to_owned(),
        }
    }
}

#[derive(Default)]
struct RateLimit {
    remaining: Option<u64>,
    reset_at: u64,
}

struct Cached {
    token: u64,
    etag: String,
    body: Value,
}

/// [`ForgeClient`] for GitHub's REST API.
pub struct GitHubClient {
    config: GitHubConfig,
    agent: ureq::Agent,
    rate: Mutex<RateLimit>,
    cache: Mutex<HashMap<String, Cached>>,
}

impl std::fmt::Debug for GitHubClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubClient").finish_non_exhaustive()
    }
}

impl GitHubClient {
    /// Creates a client. No request is made until a method is called.
    #[must_use]
    pub fn new(config: GitHubConfig) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(3)
            // A generic client name; no user or machine details.
            .user_agent("gittsu")
            .build()
            .into();
        Self {
            config,
            agent,
            rate: Mutex::default(),
            cache: Mutex::default(),
        }
    }

    fn api_url(&self, path: &str) -> String {
        format!("{}{path}", self.config.api_base.trim_end_matches('/'))
    }

    fn web_url(&self, path: &str) -> String {
        format!("{}{path}", self.config.web_base.trim_end_matches('/'))
    }

    /// Refuses a request while the limit is exhausted and the reset is in the future.
    fn check_rate_limit(&self) -> Result<(), ForgeError> {
        let rate = self.rate.lock().unwrap_or_else(PoisonError::into_inner);
        if rate.remaining == Some(0) && now() < rate.reset_at {
            return Err(ForgeError::RateLimited {
                reset_at: rate.reset_at,
            });
        }
        Ok(())
    }

    fn record_rate_limit(&self, headers: &ureq::http::HeaderMap) {
        let number = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
        };
        if let (Some(remaining), Some(reset_at)) =
            (number("x-ratelimit-remaining"), number("x-ratelimit-reset"))
        {
            let mut rate = self.rate.lock().unwrap_or_else(PoisonError::into_inner);
            rate.remaining = Some(remaining);
            rate.reset_at = reset_at;
        }
    }

    /// Authenticated GET returning JSON, revalidated with the cached `ETag`.
    fn get(&self, token: &AccessToken, path: &str) -> Result<Value, ForgeError> {
        self.check_rate_limit()?;
        let url = self.api_url(path);
        let fingerprint = fingerprint(token);
        let etag = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&url)
            .filter(|cached| cached.token == fingerprint)
            .map(|cached| cached.etag.clone());
        let mut request = self
            .agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header("Authorization", format!("Bearer {}", token.expose()));
        if let Some(etag) = &etag {
            request = request.header("If-None-Match", etag);
        }
        let mut response = request.call().map_err(|error| network_error(&error))?;
        self.record_rate_limit(response.headers());
        let status = response.status().as_u16();
        if status == 304 {
            if let Some(cached) = self
                .cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&url)
                .filter(|cached| cached.token == fingerprint)
            {
                return Ok(cached.body.clone());
            }
            return Err(ForgeError::Api {
                status,
                message: "Not modified, but nothing was cached".to_owned(),
            });
        }
        let new_etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let text = read_text(&mut response)?;
        if status != 200 {
            return Err(self.status_error(status, &text));
        }
        let body = parse_json(&text, status)?;
        if let Some(etag) = new_etag {
            self.cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    url,
                    Cached {
                        token: fingerprint,
                        etag,
                        body: body.clone(),
                    },
                );
        }
        Ok(body)
    }

    /// Form POST to the OAuth endpoints, which answer in JSON when asked.
    fn post_form(&self, path: &str, form: &[(&str, &str)]) -> Result<Value, ForgeError> {
        let mut response = self
            .agent
            .post(&self.web_url(path))
            .header("Accept", "application/json")
            .send_form(form.iter().copied())
            .map_err(|error| network_error(&error))?;
        let status = response.status().as_u16();
        let text = read_text(&mut response)?;
        if status != 200 {
            return Err(self.status_error(status, &text));
        }
        parse_json(&text, status)
    }

    /// Maps an error status to a [`ForgeError`]. The body may be HTML or empty, so it only
    /// supplies the message when it is JSON.
    fn status_error(&self, status: u16, text: &str) -> ForgeError {
        let body = serde_json::from_str(text).unwrap_or(Value::Null);
        match status {
            401 => ForgeError::Unauthorized,
            404 => ForgeError::NotFound,
            403 | 429 => {
                let rate = self.rate.lock().unwrap_or_else(PoisonError::into_inner);
                if rate.remaining == Some(0) || status == 429 {
                    ForgeError::RateLimited {
                        reset_at: rate.reset_at,
                    }
                } else {
                    ForgeError::Api {
                        status,
                        message: message_of(&body),
                    }
                }
            }
            _ => ForgeError::Api {
                status,
                message: message_of(&body),
            },
        }
    }
}

impl ForgeClient for GitHubClient {
    fn web_base(&self) -> &str {
        &self.config.web_base
    }

    fn start_device_flow(&self) -> Result<DeviceAuthorization, ForgeError> {
        let body = self.post_form(
            "/login/device/code",
            &[
                ("client_id", self.config.client_id.as_str()),
                ("scope", OAUTH_SCOPE),
            ],
        )?;
        Ok(DeviceAuthorization {
            device_code: DeviceCode::new(string(&body, "device_code")?),
            user_code: string(&body, "user_code")?,
            verification_uri: string(&body, "verification_uri")?,
            expires_in: body["expires_in"].as_u64().unwrap_or(900),
            interval: body["interval"].as_u64().unwrap_or(5).max(1),
        })
    }

    fn poll_device_flow(&self, code: &DeviceCode) -> Result<DevicePoll, ForgeError> {
        let body = self.post_form(
            "/login/oauth/access_token",
            &[
                ("client_id", self.config.client_id.as_str()),
                ("device_code", code.expose()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        if let Some(token) = body["access_token"].as_str().filter(|t| !t.is_empty()) {
            return Ok(DevicePoll::Authorized(AccessToken::new(token.to_owned())));
        }
        match body["error"].as_str() {
            Some("authorization_pending") => Ok(DevicePoll::Pending),
            Some("slow_down") => Ok(DevicePoll::SlowDown {
                interval: body["interval"].as_u64().unwrap_or(10).max(1),
            }),
            Some("expired_token") => Ok(DevicePoll::Expired),
            Some("access_denied") => Ok(DevicePoll::Denied),
            Some("incorrect_client_credentials" | "unsupported_grant_type") => {
                Err(ForgeError::Api {
                    status: 400,
                    message: "The GitHub OAuth App is not configured for device flow".to_owned(),
                })
            }
            _ => Err(ForgeError::Api {
                status: 200,
                message: "Unexpected sign-in response".to_owned(),
            }),
        }
    }

    fn account(&self, token: &AccessToken) -> Result<ForgeAccount, ForgeError> {
        let body = self.get(token, "/user")?;
        Ok(ForgeAccount {
            login: string(&body, "login")?,
        })
    }

    fn repositories(&self, token: &AccessToken) -> Result<Vec<ForgeRepository>, ForgeError> {
        let mut repositories = Vec::new();
        for page in 1..=MAX_REPOSITORIES / PAGE_SIZE {
            let body = self.get(
                token,
                &format!("/user/repos?per_page={PAGE_SIZE}&sort=updated&page={page}"),
            )?;
            let Some(items) = body.as_array() else {
                return Err(unexpected());
            };
            for item in items {
                repositories.push(ForgeRepository {
                    full_name: string(item, "full_name")?,
                    clone_url: string(item, "clone_url")?,
                    private: item["private"].as_bool().unwrap_or(false),
                    description: item["description"].as_str().map(str::to_owned),
                });
            }
            if items.len() < PAGE_SIZE {
                break;
            }
        }
        Ok(repositories)
    }

    fn pull_request(
        &self,
        token: &AccessToken,
        repo: &GitHubRepo,
        head_owner: &str,
        branch: &str,
    ) -> Result<Option<PullRequest>, ForgeError> {
        let head = encode_query(&format!("{head_owner}:{branch}"));
        let body = self.get(
            token,
            &format!(
                "/repos/{}/{}/pulls?head={head}&state=open&per_page=1",
                encode_path(&repo.owner),
                encode_path(&repo.name)
            ),
        )?;
        let Some(first) = body.as_array().ok_or_else(unexpected)?.first() else {
            return Ok(None);
        };
        Ok(Some(PullRequest {
            number: first["number"].as_u64().ok_or_else(unexpected)?,
            title: string(first, "title")?,
            url: string(first, "html_url")?,
            draft: first["draft"].as_bool().unwrap_or(false),
            head_sha: first["head"]["sha"]
                .as_str()
                .ok_or_else(unexpected)?
                .to_owned(),
        }))
    }

    fn check_state(
        &self,
        token: &AccessToken,
        repo: &GitHubRepo,
        sha: &str,
    ) -> Result<CheckState, ForgeError> {
        if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(unexpected());
        }
        let base = format!(
            "/repos/{}/{}/commits/{sha}",
            encode_path(&repo.owner),
            encode_path(&repo.name)
        );
        let status = self.get(token, &format!("{base}/status"))?;
        let runs = self.get(token, &format!("{base}/check-runs?per_page=100"))?;
        Ok(combine_checks(&status, &runs))
    }
}

/// Combines the legacy commit status with check runs into one state.
fn combine_checks(status: &Value, runs: &Value) -> CheckState {
    let statuses = status["total_count"].as_u64().unwrap_or(0) > 0;
    let status_state = status["state"].as_str().unwrap_or("");
    let runs = runs["check_runs"].as_array().map_or(&[][..], Vec::as_slice);
    let failed = (statuses && matches!(status_state, "failure" | "error"))
        || runs.iter().any(|run| {
            matches!(
                run["conclusion"].as_str(),
                Some("failure" | "cancelled" | "timed_out" | "action_required" | "startup_failure")
            )
        });
    if failed {
        return CheckState::Failure;
    }
    let pending = (statuses && status_state == "pending")
        || runs
            .iter()
            .any(|run| run["status"].as_str() != Some("completed"));
    if pending {
        CheckState::Pending
    } else if statuses || !runs.is_empty() {
        CheckState::Success
    } else {
        CheckState::None
    }
}

fn read_text(response: &mut ureq::http::Response<ureq::Body>) -> Result<String, ForgeError> {
    response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_string()
        .map_err(|error| network_error(&error))
}

fn parse_json(text: &str, status: u16) -> Result<Value, ForgeError> {
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(text).map_err(|_| ForgeError::Api {
        status,
        message: "GitHub sent a response gittsu could not read".to_owned(),
    })
}

fn string(value: &Value, key: &str) -> Result<String, ForgeError> {
    value[key]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(unexpected)
}

fn message_of(body: &Value) -> String {
    let message = body["message"]
        .as_str()
        .or_else(|| body["error_description"].as_str())
        .unwrap_or("Request failed");
    message.chars().take(MAX_MESSAGE).collect()
}

fn unexpected() -> ForgeError {
    ForgeError::Api {
        status: 200,
        message: "GitHub sent an unexpected response".to_owned(),
    }
}

/// Describes a transport failure without the URL, which can name repositories.
fn network_error(error: &ureq::Error) -> ForgeError {
    let detail = match error {
        ureq::Error::Timeout(_) => "the request timed out",
        ureq::Error::HostNotFound => "the host name could not be resolved",
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => "the connection failed",
        ureq::Error::Tls(_) | ureq::Error::NativeTls(_) => "the secure connection failed",
        ureq::Error::BodyExceedsLimit(_) => "the response was too large",
        _ => "the request failed",
    };
    ForgeError::Network(detail.to_owned())
}

/// In-memory identity of a token so cached responses never cross accounts.
fn fingerprint(token: &AccessToken) -> u64 {
    let mut hasher = DefaultHasher::new();
    token.expose().hash(&mut hasher);
    hasher.finish()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
