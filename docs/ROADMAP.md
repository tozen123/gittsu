# Roadmap and implementation plan

gittsu ships in small, verifiable milestones. Windows is the only supported platform until the core workflow is complete and tested there. This file holds the plan for the next two milestones. Each task names its owner module, the invariant it must keep and the evidence that closes it. Follow [architecture](ARCHITECTURE.md), [coding standards](CODING_STANDARDS.md) and [testing strategy](TESTING_STRATEGY.md) for every task.

## Milestone 0.5 — Polish and Windows verification

Goal: make long review sessions faster to read and navigate without weakening the responsiveness and data-safety rules of 0.4.2.

### 0.5.1 Diff syntax highlighting

| Decision | Reason |
| --- | --- |
| Table-driven lexer in `gittsu-core::syntax`, no new dependency | Pure and testable like `graph.rs`. A grammar engine such as `syntect` or tree-sitter would add megabytes and native build steps for a diff viewer that only needs lexical classes |
| Six token classes: keyword, type, string, number, comment, function | Enough to separate structure from data. More classes add color noise against the Git semantic colors |
| Language from the file extension or well-known file name | Diffs have no editor context. Unknown files render as plain text |
| Lexer state per side and per line, built on a worker | Block comments and multi-line strings span lines. The old side (context and removed lines) and the new side (context and added lines) are separate files |

Tasks:

1. `gittsu-core::syntax`: `Language::from_path`, `LexState`, `highlight_line(language, text, state) -> (spans, next_state)` and `SyntaxIndex::build(language, hunks)` that records the start state of every diff line on its side. Cover Rust, C, C++, C#, Go, Java, Kotlin, Swift, JavaScript, TypeScript, Python, Ruby, PHP, shell, PowerShell, SQL, CSS, HTML and XML, JSON, TOML, YAML, Markdown fences excluded.
2. `gittsu-ui::ThemeColors`: `syntax_keyword`, `syntax_type`, `syntax_string`, `syntax_number`, `syntax_comment`, `syntax_function` for both themes.
3. `gittsu-workspace/diff_viewer`: build the index beside the split projection (same generation, repository and shared hunk allocation checks). Render visible rows with `StyledText` runs. Until the index is ready, rows render as today. Removed and added lines keep their tinted background and sigil; the sigil keeps the Git color.
4. Apply to unified, split and commit inspector diffs, which share the row renderers.

Acceptance:

- Spans never split a UTF-8 character or exceed the line. Lexing a line is linear in its length.
- A block comment opened on a removed line does not color the following added line.
- Every syntax token reaches 4.5:1 against `surface`, `diff_added_background` and `diff_removed_background` in both themes (extend the existing contrast test).
- No highlighting work runs in `render` beyond lexing the visible rows. Building the index for the 200,000-line fixture is measured and runs off the UI thread.

### 0.5.2 Search and filtering

1. **Changes filter.** A filter field above the file list matches the repository-relative path, case-insensitively. The header checkbox, the count and Discard all apply to the visible files and say so. Escape in the field clears it. The selection survives filtering when the file stays visible. The filter is per repository session and survives refreshes.
2. **History filter.** A filter field matches subject, author or a commit ID prefix within the loaded commits. While a filter is active the graph column is hidden, because lanes cannot be drawn faithfully for a subset, and a note reports `N of M loaded commits`.
3. **Find in diff.** `Ctrl+F` opens a find bar over the diff pane. Matching runs on a worker keyed by the diff generation and query. Matches are highlighted in visible rows. Enter and F3 go to the next match, Shift+Enter and Shift+F3 to the previous one, scrolling the row into view. The bar shows `k of n`, keeps working in both layouts and closes with Escape.

Acceptance: real clicks and keystrokes through GPUI; filtered staging acts only on visible files; a stale search result after a diff change is discarded; focus returns to the diff after the find bar closes.

### 0.5.3 Performance on large repositories

1. Add `tracing` spans with elapsed times for discovery, watch registration, status, history and graph preparation on the load worker. No paths or names in the fields.
2. Profile the 500- and 10,000-file smoke fixtures and the gittsu repository itself. Optimize the dominant phase without changing results.
3. Repeat the 0.4.2 measurement plan and record results, including targets that are still missed.

### 0.5.4 Windows build verification and polish

1. Fix corrupted text in the UI (an ellipsis saved as Windows-1252 mojibake) and in documentation tables, and add a test that rejects mojibake in source strings.
2. Bump the workspace to 0.5.0. Run the mandatory verification sequence, the release build and the visible and hidden smoke runs.

## Milestone 0.6 — GitHub integration

Goal: connect a repository to GitHub without giving gittsu any hidden network activity or weakening credential safety.

| Decision | Reason |
| --- | --- |
| New `gittsu-github` crate depends only on `gittsu-core`, `ureq` (native TLS through Schannel) and `serde_json` | Blocking HTTP fits the existing worker model. Schannel uses the Windows certificate store and adds little to the executable. Responses are read as `serde_json::Value`, so no derive dependency is needed |
| Forge contracts live in `gittsu-core::forge` | The workspace stays independent of the HTTP client, as it is of `gix` |
| Tokens stored by `gittsu-platform` in Windows Credential Manager through `keyring-core` and `windows-native-keyring-store` | The token never touches settings files or logs. These crates keep `unsafe` out of gittsu, which forbids it. `gittsu-platform` cannot depend on `gittsu-core`, so the composition root adapts it to the core trait |
| OAuth device flow with a configurable OAuth App client ID | Device flow needs no redirect server or client secret. The client ID comes from `GITTSU_GITHUB_CLIENT_ID` at build time or run time. Without it the GitHub features stay hidden |
| GitHub requests only after an explicit sign-in, and only for repositories whose remote maps to `github.com` | Matches the privacy statement: no background network traffic for local-only use |

Tasks:

1. **Core contracts** (`gittsu-core::forge`): `GitHubRepo { owner, name }` and `parse_github_remote(url)` for HTTPS, `ssh://`, scp-style and `git://` URLs with or without `.git`; `DeviceAuthorization`, `DevicePoll`, `ForgeAccount`, `ForgeRepository`, `PullRequest`, `CheckState`, `ForgeError`; trait `ForgeClient` (blocking, called on workers) and trait `CredentialStore`; recording mocks behind `test-support`.
2. **Remote URLs** (`GitBackend::load_remotes`, default empty): read configured remote names and fetch URLs on a worker. Never logged.
3. **`gittsu-github`**: device code request and polling (`authorization_pending`, `slow_down`, `expired_token`, `access_denied`); `GET /user`, `GET /user/repos` (paginated), pull request for `owner:branch`, combined status and check runs for the head commit. Track `x-ratelimit-remaining` and `x-ratelimit-reset` and refuse further calls until reset instead of hitting the limit. Cache `ETag` responses and send `If-None-Match`; a `304` reuses the cached body. Base URLs are injectable so tests run against a local server. Tokens never appear in `Debug`, errors or logs.
4. **`gittsu-platform`**: `SecretStore` over Windows Credential Manager (`load`, `save`, `delete`).
5. **Composition**: `gittsu-app` builds the client when a client ID is configured, adapts the secret store and injects `forge: Option<ForgeServices>` (client and credential store) into `WorkspaceServices`. Isolated smoke profiles never use it.
6. **Workspace**:
   - App menu: `Sign in to GitHub…` opens a dialog with the user code, a Copy button and `Open github.com/login/device`; polling runs on a worker, respects the server interval and can be cancelled. Signed in: account name and `Sign out`.
   - After a snapshot is accepted for a GitHub repository on a named branch, load the open pull request and the head commit's check state on a worker, with the repository, branch and generation checks used elsewhere. The toolbar shows `#123` with a check, cross or pending icon; clicking opens the pull request.
   - `Open on GitHub` and `Create Pull Request` (compare URL for the current branch) in the branch menu, opened with GPUI's `open_url`.
   - Clone dialog: a `GitHub` list of the signed-in user's repositories with a filter; choosing one fills the URL and destination.

Acceptance:

- Remote mapping covers the URL forms above, rejects lookalike hosts (`github.com.evil.example`, `evilgithub.com`) and keeps owner and name case.
- Client tests against a local server cover device flow states, `slow_down` interval growth, 401 handling (token cleared, signed-out state), rate-limit refusal and reset, `ETag` reuse with `304`, pagination and malformed JSON.
- Workspace tests with a recording forge mock cover sign-in success, cancellation and denial, a stale pull request result after a branch switch, the toolbar badge states and the clone picker.
- No GitHub request occurs while signed out or for a non-GitHub repository (asserted with the recording mock). Tokens are absent from logs and error details (synthetic marker test).
- Architecture tests admit `gittsu-github` with its allowed dependencies and keep `gittsu-workspace` free of it.

## Order and status

| Step | Status |
| --- | --- |
| 0.5.4 text corruption fix | Done: two UI strings and two documentation tables fixed, with an architecture test rejecting mojibake |
| 0.5.1 syntax highlighting | Done: 21 languages, worker indexing above 2,000 lines, stale results tested |
| 0.5.2 search and filtering | Done: Changes and History filters, Ctrl+F find in both layouts, GPUI tests |
| 0.5.3 performance work | Done: worker and UI-thread phase logging, the load starts on a worker immediately, measurements in `PERFORMANCE.md`. The 10,000-file and visible launches still miss 500 ms because window creation dominates |
| 0.5.4 version and verification | Done: version 0.5.0, mandatory verification, release build, hidden and visible smoke runs |
| 0.6 tasks 1–6 | Done: core contracts and mocks, `load_remotes`, `gittsu-github` with 10 local-server tests, Credential Manager storage, composition, sign-in, badge, branch links and clone picker with 10 GPUI tests. Not verified against live github.com, because that needs a registered OAuth App client ID |

Each step lands with its tests and documentation before the next starts. Status is updated here only with verified results.
