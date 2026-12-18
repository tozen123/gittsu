//! The client against a scripted local HTTP server: no network access.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use super::*;

const TOKEN: &str = "gho_SYNTHETIC_TOKEN_MARKER";

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Recorded {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

fn reply(status: u16, body: &str) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

impl Reply {
    fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }
}

struct Server {
    base: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serves one scripted reply per connection, in order, then stops.
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let thread = std::thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut parts = line.split_whitespace();
                let method = parts.next().unwrap_or_default().to_owned();
                let target = parts.next().unwrap_or_default().to_owned();
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let header = header.trim_end();
                    if header.is_empty() {
                        break;
                    }
                    if let Some((key, value)) = header.split_once(':') {
                        headers.push((key.trim().to_ascii_lowercase(), value.trim().to_owned()));
                    }
                }
                let length = headers
                    .iter()
                    .find(|(key, _)| key == "content-length")
                    .and_then(|(_, value)| value.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                recorded.lock().unwrap().push(Recorded {
                    method,
                    target,
                    headers,
                    body: String::from_utf8(body).unwrap(),
                });
                let mut out = stream;
                let mut head = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    reply.status,
                    reply.body.len()
                );
                for (name, value) in &reply.headers {
                    head.push_str(name);
                    head.push_str(": ");
                    head.push_str(value);
                    head.push_str("\r\n");
                }
                head.push_str("\r\n");
                out.write_all(head.as_bytes()).unwrap();
                out.write_all(reply.body.as_bytes()).unwrap();
                out.flush().unwrap();
            }
        });
        Self {
            base,
            requests,
            thread: Some(thread),
        }
    }

    fn client(&self) -> GitHubClient {
        GitHubClient::new(GitHubConfig {
            client_id: "Iv1.synthetic".to_owned(),
            api_base: self.base.clone(),
            web_base: self.base.clone(),
        })
    }

    fn requests(&mut self) -> Vec<Recorded> {
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
        self.requests.lock().unwrap().clone()
    }
}

fn token() -> AccessToken {
    AccessToken::new(TOKEN.to_owned())
}

fn repo() -> GitHubRepo {
    GitHubRepo {
        owner: "octo".to_owned(),
        name: "app".to_owned(),
    }
}

#[test]
fn device_flow_reports_every_poll_outcome() {
    let mut server = Server::start(vec![
        reply(
            200,
            r#"{"device_code":"dc","user_code":"ABCD-1234","verification_uri":"https://github.com/login/device","expires_in":899,"interval":5}"#,
        ),
        reply(200, r#"{"error":"authorization_pending"}"#),
        reply(200, r#"{"error":"slow_down","interval":10}"#),
        reply(200, r#"{"error":"access_denied"}"#),
        reply(200, r#"{"error":"expired_token"}"#),
        reply(
            200,
            r#"{"access_token":"gho_new","token_type":"bearer","scope":"repo"}"#,
        ),
    ]);
    let client = server.client();
    let auth = client.start_device_flow().unwrap();
    assert_eq!(auth.user_code, "ABCD-1234");
    assert_eq!(auth.interval, 5);
    assert_eq!(auth.expires_in, 899);
    let code = auth.device_code;
    assert_eq!(client.poll_device_flow(&code).unwrap(), DevicePoll::Pending);
    assert_eq!(
        client.poll_device_flow(&code).unwrap(),
        DevicePoll::SlowDown { interval: 10 }
    );
    assert_eq!(client.poll_device_flow(&code).unwrap(), DevicePoll::Denied);
    assert_eq!(client.poll_device_flow(&code).unwrap(), DevicePoll::Expired);
    assert_eq!(
        client.poll_device_flow(&code).unwrap(),
        DevicePoll::Authorized(AccessToken::new("gho_new".to_owned()))
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/login/device/code");
    assert_eq!(requests[0].header("accept"), Some("application/json"));
    assert!(requests[0].body.contains("client_id=Iv1.synthetic"));
    assert!(requests[0].body.contains("scope=repo"));
    assert_eq!(requests[1].target, "/login/oauth/access_token");
    assert!(requests[1].body.contains("device_code=dc"));
    assert!(
        requests[1]
            .body
            .contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
    );
    assert!(requests.iter().all(|r| r.header("authorization").is_none()));
}

#[test]
fn etag_responses_are_revalidated_and_reused() {
    let mut server = Server::start(vec![
        reply(200, r#"{"login":"octo"}"#).header("ETag", "\"v1\""),
        reply(304, ""),
    ]);
    let client = server.client();
    assert_eq!(client.account(&token()).unwrap().login, "octo");
    assert_eq!(client.account(&token()).unwrap().login, "octo");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].target, "/user");
    assert_eq!(
        requests[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(requests[0].header("user-agent"), Some("gittsu"));
    assert_eq!(
        requests[0].header("x-github-api-version"),
        Some(API_VERSION)
    );
    assert_eq!(requests[0].header("if-none-match"), None);
    assert_eq!(requests[1].header("if-none-match"), Some("\"v1\""));
}

#[test]
fn cached_bodies_never_cross_tokens() {
    let mut server = Server::start(vec![
        reply(200, r#"{"login":"first"}"#).header("ETag", "\"v1\""),
        reply(200, r#"{"login":"second"}"#),
    ]);
    let client = server.client();
    assert_eq!(client.account(&token()).unwrap().login, "first");
    let other = AccessToken::new("gho_other".to_owned());
    assert_eq!(client.account(&other).unwrap().login, "second");
    assert_eq!(server.requests()[1].header("if-none-match"), None);
}

#[test]
fn an_exhausted_rate_limit_blocks_requests_until_reset() {
    let reset = (now() + 3600).to_string();
    let mut server = Server::start(vec![
        reply(200, r#"{"login":"octo"}"#)
            .header("X-RateLimit-Remaining", "0")
            .header("X-RateLimit-Reset", &reset),
    ]);
    let client = server.client();
    assert!(client.account(&token()).is_ok());
    let error = client.account(&token()).unwrap_err();
    assert!(matches!(error, ForgeError::RateLimited { reset_at } if reset_at.to_string() == reset));
    assert_eq!(
        server.requests().len(),
        1,
        "the second call never left the client"
    );
}

#[test]
fn status_codes_map_to_plain_errors_without_secrets() {
    let mut server = Server::start(vec![
        reply(401, r#"{"message":"Bad credentials"}"#),
        reply(404, r#"{"message":"Not Found"}"#),
        reply(403, r#"{"message":"rate limited"}"#)
            .header("X-RateLimit-Remaining", "0")
            .header("X-RateLimit-Reset", "1"),
        reply(500, r#"{"message":"boom"}"#),
    ]);
    let client = server.client();
    let errors = [
        client.account(&token()).unwrap_err(),
        client.account(&token()).unwrap_err(),
        client.account(&token()).unwrap_err(),
        client.account(&token()).unwrap_err(),
    ];
    assert_eq!(errors[0], ForgeError::Unauthorized);
    assert_eq!(errors[1], ForgeError::NotFound);
    assert!(matches!(errors[2], ForgeError::RateLimited { reset_at: 1 }));
    assert_eq!(
        errors[3],
        ForgeError::Api {
            status: 500,
            message: "boom".to_owned()
        }
    );
    for error in &errors {
        let text = format!("{error} {error:?}");
        assert!(!text.contains("SYNTHETIC"), "{text}");
    }
    assert!(!format!("{client:?}").contains("Iv1"));
    server.requests();
}

#[test]
fn html_error_pages_and_malformed_json_stay_typed() {
    let mut server = Server::start(vec![
        reply(401, "<html>Unauthorized</html>"),
        reply(502, "<html>Bad gateway</html>"),
        reply(200, r#"{"login": "#),
        reply(200, r#"{"id": 1}"#),
    ]);
    let client = server.client();
    assert_eq!(client.account(&token()), Err(ForgeError::Unauthorized));
    assert_eq!(
        client.account(&token()),
        Err(ForgeError::Api {
            status: 502,
            message: "Request failed".to_owned()
        })
    );
    assert!(matches!(
        client.account(&token()),
        Err(ForgeError::Api { status: 200, .. })
    ));
    assert!(matches!(
        client.account(&token()),
        Err(ForgeError::Api { status: 200, .. })
    ));
    server.requests();
}

#[test]
fn unreachable_hosts_report_a_network_error_without_the_url() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let client = GitHubClient::new(GitHubConfig {
        client_id: "id".to_owned(),
        api_base: base.clone(),
        web_base: base.clone(),
    });
    let error = client
        .pull_request(&token(), &repo(), "octo", "secret-branch")
        .unwrap_err();
    assert!(matches!(error, ForgeError::Network(_)));
    let text = format!("{error} {error:?}");
    assert!(
        !text.contains("secret-branch") && !text.contains(&base),
        "{text}"
    );
}

#[test]
fn pull_requests_are_found_by_encoded_head_branch() {
    let mut server = Server::start(vec![
        reply(
            200,
            r#"[{"number":42,"title":"Add find","html_url":"https://github.com/octo/app/pull/42","draft":true,"head":{"sha":"abc123"}}]"#,
        ),
        reply(200, "[]"),
    ]);
    let client = server.client();
    let pull = client
        .pull_request(&token(), &repo(), "octo", "feature/find & more")
        .unwrap()
        .unwrap();
    assert_eq!(pull.number, 42);
    assert_eq!(pull.title, "Add find");
    assert!(pull.draft);
    assert_eq!(pull.head_sha, "abc123");
    assert_eq!(
        client
            .pull_request(&token(), &repo(), "octo", "main")
            .unwrap(),
        None
    );
    let requests = server.requests();
    assert_eq!(
        requests[0].target,
        "/repos/octo/app/pulls?head=octo%3Afeature%2Ffind%20%26%20more&state=open&per_page=1"
    );
}

#[test]
fn check_state_combines_statuses_and_check_runs() {
    let mut server = Server::start(vec![
        reply(200, r#"{"state":"success","total_count":1}"#),
        reply(
            200,
            r#"{"total_count":2,"check_runs":[{"status":"completed","conclusion":"success"},{"status":"in_progress","conclusion":null}]}"#,
        ),
    ]);
    let client = server.client();
    assert_eq!(
        client.check_state(&token(), &repo(), "abc123").unwrap(),
        CheckState::Pending
    );
    let requests = server.requests();
    assert_eq!(requests[0].target, "/repos/octo/app/commits/abc123/status");
    assert_eq!(
        requests[1].target,
        "/repos/octo/app/commits/abc123/check-runs?per_page=100"
    );
    assert!(client.check_state(&token(), &repo(), "../x").is_err());

    let status =
        |state: &str, count: u64| serde_json::json!({"state": state, "total_count": count});
    let runs = |items: Value| serde_json::json!({ "check_runs": items });
    let none = runs(serde_json::json!([]));
    assert_eq!(
        combine_checks(&status("pending", 0), &none),
        CheckState::None
    );
    assert_eq!(
        combine_checks(&status("success", 2), &none),
        CheckState::Success
    );
    assert_eq!(
        combine_checks(&status("error", 1), &none),
        CheckState::Failure
    );
    assert_eq!(
        combine_checks(&status("pending", 1), &none),
        CheckState::Pending
    );
    let failed = runs(serde_json::json!([
        {"status": "completed", "conclusion": "timed_out"},
        {"status": "queued", "conclusion": null}
    ]));
    assert_eq!(
        combine_checks(&status("success", 1), &failed),
        CheckState::Failure
    );
    let skipped = runs(serde_json::json!([
        {"status": "completed", "conclusion": "skipped"},
        {"status": "completed", "conclusion": "neutral"}
    ]));
    assert_eq!(
        combine_checks(&status("pending", 0), &skipped),
        CheckState::Success
    );
}

#[test]
fn repositories_are_paginated_and_bounded() {
    let page = |count: usize, offset: usize| {
        let items: Vec<String> = (0..count)
            .map(|i| {
                format!(
                    r#"{{"full_name":"octo/r{n}","clone_url":"https://github.com/octo/r{n}.git","private":{p},"description":null}}"#,
                    n = offset + i,
                    p = i % 2 == 0
                )
            })
            .collect();
        format!("[{}]", items.join(","))
    };
    let mut server = Server::start(vec![reply(200, &page(100, 0)), reply(200, &page(1, 100))]);
    let client = server.client();
    let repositories = client.repositories(&token()).unwrap();
    assert_eq!(repositories.len(), 101);
    assert_eq!(repositories[100].full_name, "octo/r100");
    assert!(repositories[0].private);
    let requests = server.requests();
    assert_eq!(
        requests[1].target,
        "/user/repos?per_page=100&sort=updated&page=2"
    );
}
