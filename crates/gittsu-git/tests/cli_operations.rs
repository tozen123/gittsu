//! Integration tests for [`CliGitOperations`] against isolated temporary repositories
//! and local bare remotes. Nothing here touches a user repository or the network.
//!
//! Prerequisite: Git 2.30+ on `PATH`. Configuration is isolated with
//! `GIT_CONFIG_NOSYSTEM=1` and a temporary global config holding a test identity.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gittsu_core::{
    BranchKind, CancellationToken, CommitMessage, DiffSide, FileChange, FileDiff, FileStatus,
    GitBackend, GitError, GitOperations, HunkSelection, OperationContext, OperationProgress,
    RepositorySnapshot, RepositorySummary,
};
use gittsu_git::{CliGitOperations, GixGitBackend};
use tempfile::TempDir;

/// Shared isolated Git configuration for fixture commands and the adapter under test.
struct Sandbox {
    root: TempDir,
    config_file: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root = TempDir::new().expect("temp root");
        let config_file = root.path().join("gitconfig");
        fs::write(
            &config_file,
            "[user]\n\tname = gittsu Test\n\temail = test@gittsu.dev\n\
             [commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n\
             [init]\n\tdefaultBranch = main\n[protocol \"file\"]\n\tallow = always\n",
        )
        .expect("write gitconfig");
        Self { root, config_file }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn ops(&self) -> CliGitOperations {
        CliGitOperations::detect()
            .expect("git 2.30+ must be installed for integration tests")
            .with_environment([
                ("GIT_CONFIG_NOSYSTEM", "1".into()),
                (
                    "GIT_CONFIG_GLOBAL",
                    self.config_file.clone().into_os_string(),
                ),
            ])
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.config_file)
            .args(args)
            .output()
            .expect("git must be available");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Creates a working repository `name` with one commit of `files`.
    fn repo(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.path(name);
        fs::create_dir_all(&dir).expect("repo dir");
        self.git(&dir, &["init", "-q"]);
        for (rel, content) in files {
            write(&dir, rel, content);
        }
        self.git(&dir, &["add", "."]);
        self.git(&dir, &["commit", "-q", "-m", "initial"]);
        dir
    }
}

fn write(dir: &Path, rel: &str, content: &str) {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("parent dirs");
    }
    fs::write(full, content).expect("write file");
}

fn summary(path: &Path) -> RepositorySummary {
    GixGitBackend::new()
        .discover_repository(path)
        .expect("discover")
}

fn snapshot(path: &Path) -> RepositorySnapshot {
    GixGitBackend::new()
        .load_snapshot(&summary(path))
        .expect("snapshot")
}

fn change(snapshot: &RepositorySnapshot, path: &str) -> Option<FileChange> {
    snapshot
        .changes
        .iter()
        .find(|change| change.path == Path::new(path))
        .cloned()
}

fn statuses(path: &Path, file: &str) -> (Option<FileStatus>, Option<FileStatus>) {
    change(&snapshot(path), file).map_or((None, None), |c| (c.staged, c.unstaged))
}

fn reviewed(repo: &Path, file: &str, side: DiffSide) -> HunkSelection {
    let diff = GixGitBackend::new()
        .load_file_diff(
            &summary(repo),
            &change(&snapshot(repo), file).expect("changed file"),
            side,
        )
        .expect("diff");
    let (hunks, review) = match diff {
        FileDiff::Unified { hunks, review, .. } => (hunks, review),
        _ => (Arc::from([]), None),
    };
    let review = review.expect("reviewable diff");
    HunkSelection {
        path: file.into(),
        side,
        hunk_index: 0,
        expected_header: hunks[0].header.clone(),
        review,
    }
}

fn hunk_headers(repo: &Path, file: &str, side: DiffSide) -> Vec<String> {
    let summary = summary(repo);
    let Some(change) = change(&snapshot(repo), file) else {
        return Vec::new();
    };
    let diff = GixGitBackend::new()
        .load_file_diff(&summary, &change, side)
        .expect("diff");
    let FileDiff::Unified { hunks, .. } = diff else {
        return Vec::new();
    };
    hunks.iter().map(|h| h.header.clone()).collect()
}

fn numbered_lines(count: usize) -> String {
    (1..=count).fold(String::new(), |mut text, i| {
        text.push_str("line ");
        text.push_str(&i.to_string());
        text.push('\n');
        text
    })
}

#[test]
fn stages_and_unstages_paths_keeping_sides_independent() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("work", &[("a.txt", "a\n"), ("gone.txt", "bye\n")]);
    write(&repo, "a.txt", "a changed\n");
    write(&repo, "new file [1].txt", "new\n");
    fs::remove_file(repo.join("gone.txt")).expect("delete");
    let ops = sandbox.ops();
    let repo_summary = summary(&repo);
    let paths = vec![
        PathBuf::from("a.txt"),
        PathBuf::from("new file [1].txt"),
        PathBuf::from("gone.txt"),
    ];

    ops.stage_paths(&repo_summary, &paths, &OperationContext::detached())?;
    assert_eq!(statuses(&repo, "a.txt"), (Some(FileStatus::Modified), None));
    assert_eq!(
        statuses(&repo, "new file [1].txt"),
        (Some(FileStatus::Added), None)
    );
    assert_eq!(
        statuses(&repo, "gone.txt"),
        (Some(FileStatus::Deleted), None)
    );

    ops.unstage_paths(&repo_summary, &paths, &OperationContext::detached())?;
    assert_eq!(statuses(&repo, "a.txt"), (None, Some(FileStatus::Modified)));
    assert_eq!(
        statuses(&repo, "new file [1].txt"),
        (None, Some(FileStatus::Untracked))
    );
    assert_eq!(
        statuses(&repo, "gone.txt"),
        (None, Some(FileStatus::Deleted))
    );
    Ok(())
}

#[test]
fn unstages_paths_on_an_unborn_branch() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.path("fresh");
    fs::create_dir_all(&repo).expect("dir");
    sandbox.git(&repo, &["init", "-q"]);
    write(&repo, "first.txt", "hello\n");
    let ops = sandbox.ops();
    let repo_summary = summary(&repo);

    ops.stage_paths(
        &repo_summary,
        &[PathBuf::from("first.txt")],
        &OperationContext::detached(),
    )?;
    assert_eq!(
        statuses(&repo, "first.txt"),
        (Some(FileStatus::Added), None)
    );
    ops.unstage_paths(
        &repo_summary,
        &[PathBuf::from("first.txt")],
        &OperationContext::detached(),
    )?;
    assert_eq!(
        statuses(&repo, "first.txt"),
        (None, Some(FileStatus::Untracked))
    );
    Ok(())
}

#[test]
fn stages_and_unstages_a_single_hunk() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let original = numbered_lines(30);
    let repo = sandbox.repo("work", &[("notes.txt", &original)]);
    let edited = original
        .replace("line 2\n", "line 2 edited\n")
        .replace("line 28\n", "line 28 edited\n");
    write(&repo, "notes.txt", &edited);
    let ops = sandbox.ops();
    let repo_summary = summary(&repo);

    let unstaged = hunk_headers(&repo, "notes.txt", DiffSide::Unstaged);
    assert_eq!(
        unstaged.len(),
        2,
        "two separate hunks expected: {unstaged:?}"
    );

    ops.apply_hunk(
        &repo_summary,
        &HunkSelection {
            path: PathBuf::from("notes.txt"),
            side: DiffSide::Unstaged,
            hunk_index: 0,
            review: reviewed(&repo, "notes.txt", DiffSide::Unstaged).review,
            expected_header: unstaged[0].clone(),
        },
        &OperationContext::detached(),
    )?;
    let staged_blob = sandbox.git(&repo, &["show", ":notes.txt"]);
    assert!(staged_blob.contains("line 2 edited\n"));
    assert!(
        staged_blob.contains("line 28\n"),
        "second hunk must stay unstaged"
    );
    assert_eq!(hunk_headers(&repo, "notes.txt", DiffSide::Staged).len(), 1);
    assert_eq!(
        hunk_headers(&repo, "notes.txt", DiffSide::Unstaged).len(),
        1
    );
    assert_eq!(
        fs::read_to_string(repo.join("notes.txt")).expect("read"),
        edited
    );

    let staged = hunk_headers(&repo, "notes.txt", DiffSide::Staged);
    ops.apply_hunk(
        &repo_summary,
        &HunkSelection {
            path: PathBuf::from("notes.txt"),
            side: DiffSide::Staged,
            hunk_index: 0,
            review: reviewed(&repo, "notes.txt", DiffSide::Staged).review,
            expected_header: staged[0].clone(),
        },
        &OperationContext::detached(),
    )?;
    assert_eq!(sandbox.git(&repo, &["show", ":notes.txt"]), original);
    assert_eq!(
        statuses(&repo, "notes.txt"),
        (None, Some(FileStatus::Modified))
    );
    Ok(())
}

#[test]
fn refuses_stale_hunks_without_touching_the_index() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("work", &[("notes.txt", &numbered_lines(10))]);
    write(
        &repo,
        "notes.txt",
        &numbered_lines(10).replace("line 5\n", "line 5 edited\n"),
    );
    let index_before = sandbox.git(&repo, &["ls-files", "-s"]);

    let result = sandbox.ops().apply_hunk(
        &summary(&repo),
        &HunkSelection {
            path: PathBuf::from("notes.txt"),
            side: DiffSide::Unstaged,
            hunk_index: 0,
            review: reviewed(&repo, "notes.txt", DiffSide::Unstaged).review,
            expected_header: "@@ -1,3 +1,3 @@".to_owned(),
        },
        &OperationContext::detached(),
    );
    assert!(
        matches!(result, Err(GitError::StaleContent { .. })),
        "{result:?}"
    );
    let missing = sandbox.ops().apply_hunk(
        &summary(&repo),
        &HunkSelection {
            path: PathBuf::from("notes.txt"),
            side: DiffSide::Unstaged,
            hunk_index: 4,
            review: reviewed(&repo, "notes.txt", DiffSide::Unstaged).review,
            expected_header: "@@ -2,7 +2,7 @@".to_owned(),
        },
        &OperationContext::detached(),
    );
    assert!(matches!(missing, Err(GitError::StaleContent { .. })));
    assert_eq!(sandbox.git(&repo, &["ls-files", "-s"]), index_before);
}

/// Regression: with `core.autocrlf=true` the working tree holds CRLF while the index
/// holds LF. The diff must compare cleaned content (one changed line, not the whole
/// file), and a staged hunk must store LF line endings.
#[test]
fn autocrlf_working_tree_diffs_and_stages_clean_content() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.path("crlf");
    fs::create_dir_all(&repo).expect("dir");
    sandbox.git(&repo, &["init", "-q"]);
    sandbox.git(&repo, &["config", "core.autocrlf", "true"]);
    write(&repo, "doc.txt", "one\r\ntwo\r\nthree\r\n");
    sandbox.git(&repo, &["add", "doc.txt"]);
    sandbox.git(&repo, &["commit", "-q", "-m", "crlf"]);
    write(&repo, "doc.txt", "one\r\nTWO\r\nthree\r\n");

    let repo_summary = summary(&repo);
    let doc = change(&snapshot(&repo), "doc.txt").expect("doc change");
    let FileDiff::Unified {
        hunks,
        additions,
        deletions,
        review,
    } = GixGitBackend::new().load_file_diff(&repo_summary, &doc, DiffSide::Unstaged)?
    else {
        return Err(GitError::InvalidInput {
            reason: "expected a unified diff".to_owned(),
        });
    };
    assert_eq!((additions, deletions), (1, 1));

    sandbox.ops().apply_hunk(
        &repo_summary,
        &HunkSelection {
            path: PathBuf::from("doc.txt"),
            side: DiffSide::Unstaged,
            hunk_index: 0,
            review: review.expect("file digest"),
            expected_header: hunks[0].header.clone(),
        },
        &OperationContext::detached(),
    )?;
    assert_eq!(
        sandbox.git(&repo, &["show", ":doc.txt"]),
        "one\nTWO\nthree\n"
    );
    Ok(())
}

#[test]
fn discards_working_tree_changes_but_keeps_staged_and_ignored_files() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo(
        "work",
        &[
            ("tracked.txt", "v1\n"),
            ("mixed.txt", "v1\n"),
            (".gitignore", "*.log\n"),
        ],
    );
    write(&repo, "tracked.txt", "v2\n");
    write(&repo, "mixed.txt", "v2 staged\n");
    sandbox.git(&repo, &["add", "mixed.txt"]);
    write(&repo, "mixed.txt", "v3 unstaged\n");
    write(&repo, "scratch/new.txt", "untracked\n");
    write(&repo, "debug.log", "ignored\n");

    let snap = snapshot(&repo);
    let targets: Vec<FileChange> = snap
        .changes
        .iter()
        .filter(|c| c.has_unstaged())
        .cloned()
        .collect();
    sandbox.ops().discard_changes(
        &summary(&repo),
        &targets,
        sandbox.ops().review_discard(&summary(&repo), &targets)?,
        &OperationContext::detached(),
    )?;

    assert_eq!(
        fs::read_to_string(repo.join("tracked.txt")).expect("read"),
        "v1\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("mixed.txt")).expect("read"),
        "v2 staged\n"
    );
    assert_eq!(
        statuses(&repo, "mixed.txt"),
        (Some(FileStatus::Modified), None)
    );
    assert!(!repo.join("scratch").join("new.txt").exists());
    assert!(
        repo.join("debug.log").exists(),
        "ignored files are never deleted"
    );
    Ok(())
}

#[test]
fn commits_staged_changes_with_summary_and_description() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("work", &[("a.txt", "a\n")]);
    let ops = sandbox.ops();
    let repo_summary = summary(&repo);

    let nothing = ops.commit(
        &repo_summary,
        snapshot(&repo).commit_review.expect("review"),
        &CommitMessage::new("Empty", ""),
        &OperationContext::detached(),
    );
    assert!(
        matches!(nothing, Err(GitError::InvalidInput { .. })),
        "{nothing:?}"
    );
    let blank = ops.commit(
        &repo_summary,
        snapshot(&repo).commit_review.expect("review"),
        &CommitMessage::new("   ", "body"),
        &OperationContext::detached(),
    );
    assert!(matches!(blank, Err(GitError::InvalidInput { .. })));

    write(&repo, "a.txt", "a2\n");
    ops.stage_paths(
        &repo_summary,
        &[PathBuf::from("a.txt")],
        &OperationContext::detached(),
    )?;
    let outcome = ops.commit(
        &repo_summary,
        snapshot(&repo).commit_review.expect("review"),
        &CommitMessage::new("Update a", "Explain why.\n\nSecond paragraph."),
        &OperationContext::detached(),
    )?;
    assert_ne!(outcome.short_id, "");
    assert_eq!(
        sandbox.git(&repo, &["log", "-1", "--format=%B"]).trim_end(),
        "Update a\n\nExplain why.\n\nSecond paragraph."
    );
    assert_eq!(
        sandbox.git(&repo, &["rev-parse", "--short", "HEAD"]).trim(),
        outcome.short_id
    );
    assert!(snapshot(&repo).changes.is_empty());
    Ok(())
}

#[test]
fn creates_lists_and_switches_branches_safely() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("work", &[("a.txt", "main\n")]);
    let ops = sandbox.ops();
    let repo_summary = summary(&repo);

    assert!(matches!(
        ops.create_branch(
            &repo_summary,
            "bad name",
            snapshot(&repo_summary.path).commit_review.expect("review"),
            &OperationContext::detached()
        ),
        Err(GitError::InvalidInput { .. })
    ));
    ops.create_branch(
        &repo_summary,
        "feature/x",
        snapshot(&repo_summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    )?;
    assert!(matches!(
        ops.create_branch(
            &repo_summary,
            "main",
            snapshot(&repo_summary.path).commit_review.expect("review"),
            &OperationContext::detached()
        ),
        Err(GitError::InvalidInput { .. })
    ));

    let branches = GixGitBackend::new().load_branches(&repo_summary)?;
    let names: Vec<(&str, bool)> = branches
        .iter()
        .map(|b| (b.name.as_str(), b.is_current))
        .collect();
    assert_eq!(names, vec![("feature/x", true), ("main", false)]);

    write(&repo, "a.txt", "feature\n");
    sandbox.git(&repo, &["commit", "-q", "-am", "feature change"]);
    write(&repo, "a.txt", "uncommitted\n");
    let conflict = ops.switch_branch(
        &repo_summary,
        &branches[1],
        snapshot(&repo_summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    );
    assert!(
        matches!(conflict, Err(GitError::LocalChangesConflict { .. })),
        "{conflict:?}"
    );
    assert_eq!(
        fs::read_to_string(repo.join("a.txt")).expect("read"),
        "uncommitted\n",
        "a refused switch must leave local changes untouched"
    );

    sandbox.git(&repo, &["checkout", "--", "a.txt"]);
    ops.switch_branch(
        &repo_summary,
        &branches[1],
        snapshot(&repo_summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    )?;
    assert_eq!(
        fs::read_to_string(repo.join("a.txt")).expect("read"),
        "main\n"
    );
    Ok(())
}

fn recording_context() -> (OperationContext, Arc<Mutex<Vec<OperationProgress>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let ctx = OperationContext::new(
        CancellationToken::new(),
        Arc::new(move |progress| sink.lock().expect("progress lock").push(progress)),
    );
    (ctx, events)
}

#[test]
fn clones_pushes_fetches_pulls_and_publishes_with_a_local_remote() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let seed = sandbox.repo("seed", &[("readme.md", "hello\n")]);
    let remote = sandbox.path("remote.git");
    sandbox.git(
        sandbox.root.path(),
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().expect("utf8"),
            remote.to_str().expect("utf8"),
        ],
    );
    let url = remote.to_string_lossy().into_owned();
    let ops = sandbox.ops();

    let (ctx, progress) = recording_context();
    let alice = ops.clone_repository(&url, &sandbox.path("alice"), &ctx)?;
    assert!(alice.join("readme.md").exists());
    assert_ne!(
        progress.lock().expect("lock").len(),
        0,
        "clone reports progress"
    );
    let bob = ops.clone_repository(&url, &sandbox.path("bob"), &OperationContext::detached())?;

    // Push from alice.
    write(&alice, "readme.md", "hello from alice\n");
    let alice_summary = summary(&alice);
    ops.stage_paths(
        &alice_summary,
        &[PathBuf::from("readme.md")],
        &OperationContext::detached(),
    )?;
    ops.commit(
        &alice_summary,
        snapshot(&alice).commit_review.expect("review"),
        &CommitMessage::new("Alice edit", ""),
        &OperationContext::detached(),
    )?;
    assert_eq!(snapshot(&alice).branch.sync_label(), "↑1 ↓0");
    ops.push(
        &alice_summary,
        &snapshot(&alice).branch,
        &OperationContext::detached(),
    )?;
    assert_eq!(snapshot(&alice).branch.sync_label(), "Up to date");

    // Bob fetches (behind by one), then fast-forwards.
    let bob_summary = summary(&bob);
    ops.fetch(&bob_summary, &OperationContext::detached())?;
    assert_eq!(snapshot(&bob).branch.sync_label(), "↑0 ↓1");
    ops.pull(&bob_summary, &OperationContext::detached())?;
    assert_eq!(
        fs::read_to_string(bob.join("readme.md")).expect("read"),
        "hello from alice\n"
    );

    // Bob publishes a new branch; it gains an upstream.
    ops.create_branch(
        &bob_summary,
        "topic",
        snapshot(&bob_summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    )?;
    write(&bob, "topic.txt", "topic\n");
    ops.stage_paths(
        &bob_summary,
        &[PathBuf::from("topic.txt")],
        &OperationContext::detached(),
    )?;
    ops.commit(
        &bob_summary,
        snapshot(&bob).commit_review.expect("review"),
        &CommitMessage::new("Topic", ""),
        &OperationContext::detached(),
    )?;
    ops.push(
        &bob_summary,
        &snapshot(&bob).branch,
        &OperationContext::detached(),
    )?;
    assert_eq!(snapshot(&bob).branch.upstream(), Some("origin/topic"));

    // Alice sees bob's branch as a remote branch after fetching.
    ops.fetch(&alice_summary, &OperationContext::detached())?;
    let alice_branches = GixGitBackend::new().load_branches(&alice_summary)?;
    assert!(
        alice_branches
            .iter()
            .any(|b| b.kind == BranchKind::Remote && b.name == "origin/topic")
    );
    ops.switch_branch(
        &alice_summary,
        alice_branches
            .iter()
            .find(|b| b.name == "origin/topic")
            .expect("topic branch"),
        snapshot(&alice_summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    )?;
    assert_eq!(snapshot(&alice).branch.upstream(), Some("origin/topic"));
    Ok(())
}

#[test]
fn rejects_diverged_pull_and_outdated_push() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let seed = sandbox.repo("seed", &[("a.txt", "a\n")]);
    let remote = sandbox.path("remote.git");
    sandbox.git(
        sandbox.root.path(),
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().expect("utf8"),
            remote.to_str().expect("utf8"),
        ],
    );
    let url = remote.to_string_lossy().into_owned();
    let ops = sandbox.ops();
    let ctx = OperationContext::detached();
    let one = ops.clone_repository(&url, &sandbox.path("one"), &ctx)?;
    let two = ops.clone_repository(&url, &sandbox.path("two"), &ctx)?;

    write(&one, "one.txt", "1\n");
    sandbox.git(&one, &["add", "."]);
    sandbox.git(&one, &["commit", "-q", "-m", "one"]);
    ops.push(&summary(&one), &snapshot(&one).branch, &ctx)?;

    write(&two, "two.txt", "2\n");
    sandbox.git(&two, &["add", "."]);
    sandbox.git(&two, &["commit", "-q", "-m", "two"]);
    let push = ops.push(&summary(&two), &snapshot(&two).branch, &ctx);
    assert!(
        matches!(push, Err(GitError::SyncRejected { .. })),
        "{push:?}"
    );

    ops.fetch(&summary(&two), &ctx)?;
    let pull = ops.pull(&summary(&two), &ctx);
    assert!(
        matches!(pull, Err(GitError::SyncRejected { .. })),
        "{pull:?}"
    );
    assert!(
        two.join("two.txt").exists(),
        "a refused pull changes nothing"
    );
    Ok(())
}

#[test]
fn push_without_any_remote_is_rejected_before_running_git() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("solo", &[("a.txt", "a\n")]);
    let result = sandbox.ops().push(
        &summary(&repo),
        &snapshot(&repo).branch,
        &OperationContext::detached(),
    );
    assert!(
        matches!(result, Err(GitError::SyncRejected { .. })),
        "{result:?}"
    );
}

#[test]
fn clone_refuses_non_empty_destination_and_cleans_up_failures() {
    let sandbox = Sandbox::new();
    let occupied = sandbox.path("occupied");
    write(&occupied, "keep.txt", "keep\n");
    let ops = sandbox.ops();
    let ctx = OperationContext::detached();

    let result = ops.clone_repository("https://example.invalid/x.git", &occupied, &ctx);
    assert!(matches!(result, Err(GitError::InvalidInput { .. })));
    assert!(occupied.join("keep.txt").exists());

    let missing = sandbox.path("does-not-exist.git");
    let target = sandbox.path("failed-clone");
    let failed = ops.clone_repository(&missing.to_string_lossy(), &target, &ctx);
    assert!(failed.is_err());
    assert!(!target.exists(), "a failed clone leaves no folder behind");
}

#[test]
fn cancellation_stops_a_running_clone() {
    let sandbox = Sandbox::new();
    // An SSH transport that never answers keeps `git clone` waiting until cancelled.
    // Let the shell consume Git's host and command arguments so sleep only sees its duration.
    let ops = sandbox.ops().with_environment([
        ("GIT_SSH_VARIANT", "ssh"),
        ("GIT_SSH_COMMAND", "sh -c 'exec sleep 3'"),
    ]);
    let cancel = CancellationToken::new();
    let ctx = OperationContext::new(cancel.clone(), Arc::new(|_| {}));
    let target = sandbox.path("cancelled");
    fs::create_dir(&target).expect("existing empty destination");
    let destination = target.clone();
    let parent = sandbox.root.path().to_owned();
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !fs::read_dir(&parent)
            .expect("parent")
            .flatten()
            .any(|entry| entry.path().join("repository/.git").is_dir())
        {
            assert!(Instant::now() < deadline, "clone never started");
            std::thread::yield_now();
        }
        write(&destination, "independent.txt", "keep");
        cancel.cancel();
    });
    let started = Instant::now();
    let result = ops.clone_repository("ssh://git@example.invalid/repo.git", &target, &ctx);
    canceller.join().expect("canceller");

    assert!(
        matches!(result, Err(GitError::OperationCancelled)),
        "{result:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "cancel is prompt"
    );

    assert_eq!(
        fs::read_to_string(target.join("independent.txt")).expect("concurrent file"),
        "keep"
    );
    let precancelled = CancellationToken::new();
    precancelled.cancel();
    let target = sandbox.path("never");
    let result = sandbox.ops().clone_repository(
        "https://example.invalid/x.git",
        &target,
        &OperationContext::new(precancelled, Arc::new(|_| {})),
    );
    assert!(matches!(result, Err(GitError::OperationCancelled)));
    assert!(!target.exists());
}

#[test]
fn same_range_edits_and_concurrent_index_updates_are_refused() -> Result<(), GitError> {
    let s = Sandbox::new();
    let repo = s.repo("review", &[("file", "a\nbase\nz")]);
    let ops = s.ops();
    for side in [DiffSide::Unstaged, DiffSide::Staged] {
        write(&repo, "file", "a\nseen\nz");
        if side == DiffSide::Staged {
            s.git(&repo, &["add", "file"]);
        }
        let selection = reviewed(&repo, "file", side);
        write(&repo, "file", "a\nunseen\nz");
        if side == DiffSide::Staged {
            s.git(&repo, &["add", "file"]);
        }
        let before = fs::read(repo.join(".git/index")).expect("index");
        assert!(matches!(
            ops.apply_hunk(&summary(&repo), &selection, &OperationContext::detached()),
            Err(GitError::StaleContent { .. })
        ));
        assert_eq!(
            fs::read(repo.join(".git/index")).expect("unchanged"),
            before
        );
    }
    let current = reviewed(&repo, "file", DiffSide::Staged);
    write(&repo, ".git/index.lock", "other writer");
    assert!(
        ops.apply_hunk(&summary(&repo), &current, &OperationContext::detached())
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(repo.join(".git/index.lock")).expect("other lock"),
        "other writer"
    );
    fs::remove_file(repo.join(".git/index.lock")).expect("fixture lock");
    ops.apply_hunk(&summary(&repo), &current, &OperationContext::detached())?;
    assert_eq!(s.git(&repo, &["show", ":file"]), "a\nbase\nz");
    Ok(())
}

#[test]
fn discard_rejects_new_edits_before_any_file_is_touched() -> Result<(), GitError> {
    let s = Sandbox::new();
    let repo = s.repo("review", &[("tracked", "base")]);
    write(&repo, "tracked", "keep");
    write(&repo, "temp", "prev");
    let snap = snapshot(&repo);
    let ops = s.ops();
    let review = ops.review_discard(&snap.summary, &snap.changes)?;
    write(&repo, "temp", "next");
    assert!(matches!(
        ops.discard_changes(
            &snap.summary,
            &snap.changes,
            review,
            &OperationContext::detached()
        ),
        Err(GitError::StaleContent { .. })
    ));
    assert_eq!(fs::read_to_string(repo.join("temp")).expect("new"), "next");
    assert_eq!(
        fs::read_to_string(repo.join("tracked")).expect("tracked"),
        "keep"
    );
    Ok(())
}

#[test]
fn push_uses_reviewed_fork_and_rejects_configuration_changes() -> Result<(), GitError> {
    let s = Sandbox::new();
    let repo = s.repo("work", &[("file", "base\n")]);
    for name in ["origin", "fork"] {
        s.git(s.root.path(), &["init", "--bare", "-q", name]);
        s.git(
            &repo,
            &["remote", "add", name, s.path(name).to_str().expect("utf8")],
        );
    }
    s.git(&repo, &["push", "-q", "-u", "origin", "main"]);
    let old = s.git(&repo, &["rev-parse", "main"]);
    write(&repo, "file", "new\n");
    s.git(&repo, &["commit", "-qam", "change"]);
    let initial = snapshot(&repo);
    s.git(&repo, &["config", "branch.main.pushRemote", "fork"]);
    let ops = s.ops();
    let ctx = OperationContext::detached();
    assert!(matches!(
        ops.push(&initial.summary, &initial.branch, &ctx),
        Err(GitError::StaleContent { .. })
    ));
    let missing = snapshot(&repo);
    assert_eq!(missing.branch.sync_action().title(), "Fetch origin");
    assert_eq!(
        missing.branch.push_target.as_ref().expect("fork").outgoing,
        None
    );
    s.git(&repo, &["push", "-q", "fork", "HEAD~1:refs/heads/main"]);
    let snap = snapshot(&repo);
    assert_eq!(snap.branch.sync_action().title(), "Push fork");
    ops.push(&snap.summary, &snap.branch, &ctx)?;
    assert_eq!(snapshot(&repo).branch.sync_action().title(), "Fetch origin");
    assert_eq!(
        s.git(&s.path("fork"), &["rev-parse", "main"]),
        s.git(&repo, &["rev-parse", "main"])
    );
    assert_eq!(s.git(&s.path("origin"), &["rev-parse", "main"]), old);
    for name in ["origin", "fork"] {
        s.git(&repo, &["push", name, "main:topic"]);
    }
    let branch = GixGitBackend::new()
        .load_branches(&snap.summary)?
        .into_iter()
        .find(|b| b.name == "fork/topic")
        .expect("topic");
    ops.switch_branch(
        &snap.summary,
        &branch,
        snapshot(&snap.summary.path).commit_review.expect("review"),
        &OperationContext::detached(),
    )?;
    assert_eq!(snapshot(&repo).branch.upstream(), Some("fork/topic"));
    Ok(())
}

#[test]
fn local_cancellation_and_missing_nested_checkout_preserve_both_indexes() {
    let s = Sandbox::new();
    let outer = s.repo("outer", &[("a", "main")]);
    let nested = s.repo("outer/nested", &[("a", "inner")]);
    write(&nested, "a", "new");
    let outer_index = fs::read(outer.join(".git/index")).expect("outer index");
    let inner_index = fs::read(nested.join(".git/index")).expect("nested index");
    let subfolder = nested.join("sub");
    fs::create_dir(&subfolder).expect("subdirectory");
    let repo = summary(&subfolder);
    assert_eq!(repo.path, nested.canonicalize().expect("canonical path"));
    let snap = snapshot(&nested);
    let parent_tip = s.git(&outer, &["rev-parse", "HEAD"]);
    let ops = s.ops().with_environment([("EXAMPLE", "synthetic-marker")]);
    assert!(!format!("{ops:?}").contains("synthetic-marker"));
    let paths = [PathBuf::from("a")];
    let ctx = OperationContext::detached();
    ctx.cancel.cancel();
    assert!(matches!(
        ops.stage_paths(&repo, &paths, &ctx),
        Err(GitError::OperationCancelled)
    ));
    assert_eq!(
        fs::read(nested.join(".git/index")).expect("after cancel"),
        inner_index
    );
    fs::rename(nested.join(".git"), s.path("saved-index")).expect("simulate removed checkout");
    let backend = GixGitBackend::new();
    assert!(backend.load_snapshot(&repo).is_err());
    assert!(backend.load_branches(&repo).is_err());
    assert!(
        backend
            .load_commit_detail(&repo, parent_tip.trim())
            .is_err()
    );
    assert!(
        backend
            .load_file_diff(&repo, &snap.changes[0], DiffSide::Unstaged)
            .is_err()
    );
    assert!(backend.watch_repository(&repo, Arc::new(|_| {})).is_err());
    assert!(ops.review_discard(&repo, &snap.changes).is_err());
    assert!(
        ops.commit(
            &repo,
            snap.commit_review.expect("review"),
            &CommitMessage::new("no", ""),
            &OperationContext::detached()
        )
        .is_err()
    );
    assert!(matches!(
        ops.stage_paths(&repo, &paths, &OperationContext::detached()),
        Err(GitError::StaleContent { .. })
    ));
    assert!(matches!(
        ops.unstage_paths(&repo, &paths, &OperationContext::detached()),
        Err(GitError::StaleContent { .. })
    ));
    assert_eq!(
        fs::read(outer.join(".git/index")).expect("outer index"),
        outer_index
    );
    assert_eq!(s.git(&outer, &["rev-parse", "HEAD"]), parent_tip);
    assert_eq!(fs::read(outer.join("a")).expect("parent file"), b"main");
    fs::rename(s.path("saved-index"), nested.join(".git")).expect("restore checkout");
    assert_eq!(backend.load_snapshot(&repo).expect("retry").summary, repo);
}

#[test]
fn commit_requires_the_reviewed_tip_branch_and_index_even_on_unborn_head() -> Result<(), GitError> {
    let s = Sandbox::new();
    let ops = s.ops();
    let ctx = OperationContext::detached();
    let msg = CommitMessage::new("reviewed", "");
    for case in ["tip", "branch", "index", "unborn", "detached"] {
        let root = if case == "unborn" {
            s.git(s.root.path(), &["init", "-q", case]);
            s.path(case)
        } else {
            s.repo(case, &[("file", "base")])
        };
        write(&root, "file", "first");
        s.git(&root, &["add", "file"]);
        let old = snapshot(&root);
        match case {
            "tip" => {
                s.git(
                    &root,
                    &["commit", "-q", "--only", "--allow-empty", "-m", "external"],
                );
            }
            "branch" => {
                s.git(&root, &["switch", "-qc", "topic"]);
            }
            "detached" => {
                s.git(&root, &["switch", "-q", "--detach"]);
            }
            _ => {
                write(&root, "file", "other");
                s.git(&root, &["add", "file"]);
            }
        }
        let current = snapshot(&root);
        assert_eq!(old.changes, current.changes);
        let index = fs::read(root.join(".git/index")).expect("external index");
        assert!(
            matches!(
                ops.commit(&old.summary, old.commit_review.expect("review"), &msg, &ctx),
                Err(GitError::StaleContent { .. })
            ),
            "{case}"
        );
        assert_eq!(
            index,
            fs::read(root.join(".git/index")).expect("after refusal")
        );
        assert_eq!(snapshot(&root).commit_review, current.commit_review);
        ops.commit(
            &current.summary,
            current.commit_review.expect("fresh review"),
            &msg,
            &ctx,
        )?;
        assert_eq!(
            s.git(&root, &["log", "-1", "--format=%s"]).trim(),
            "reviewed"
        );
    }
    Ok(())
}

#[test]
fn linked_checkout_commit_updates_only_its_own_index_and_branch() -> Result<(), GitError> {
    let s = Sandbox::new();
    let root = s.repo("main", &[("file", "base")]);
    s.git(
        &root,
        &["worktree", "add", "-q", "-b", "topic", "../linked"],
    );
    let linked = s.path("linked");
    let ops = s.ops();
    let ctx = OperationContext::detached();
    write(&linked, "file", "linked");
    ops.stage_paths(&summary(&linked), &[PathBuf::from("file")], &ctx)?;
    let snap = snapshot(&linked);
    ops.commit(
        &snap.summary,
        snap.commit_review.expect("review"),
        &CommitMessage::new("linked", ""),
        &ctx,
    )?;
    assert_eq!(s.git(&root, &["show", "main:file"]), "base");
    assert_eq!(s.git(&root, &["show", "topic:file"]), "linked");
    assert!(snapshot(&root).is_clean());
    Ok(())
}

#[test]
fn fork_can_need_push_when_upstream_is_current_and_pull_wins_when_both_pending()
-> Result<(), GitError> {
    let s = Sandbox::new();
    let repo = s.repo("local", &[("file", "base")]);
    for name in ["upstream", "fork"] {
        s.git(s.root.path(), &["init", "--bare", "-q", name]);
        s.git(
            &repo,
            &["remote", "add", name, s.path(name).to_str().expect("path")],
        );
    }
    s.git(&repo, &["push", "-q", "fork", "main"]);
    s.git(&repo, &["commit", "-q", "--allow-empty", "-m", "second"]);
    s.git(&repo, &["push", "-qu", "upstream", "main:stable"]);
    s.git(&repo, &["config", "branch.main.pushRemote", "fork"]);
    let snap = snapshot(&repo);
    assert_eq!(snap.branch.upstream(), Some("upstream/stable"));
    assert_eq!(snap.branch.sync_label(), "Up to date");
    assert_eq!(snap.branch.sync_action().title(), "Push fork");
    assert_eq!(snap.branch.sync_action().description(), "1 commit ahead");
    s.git(&repo, &["commit", "-q", "--allow-empty", "-m", "third"]);
    s.git(&repo, &["push", "-q", "upstream", "main:stable"]);
    s.git(&repo, &["switch", "-qc", "previous", "HEAD~1"]);
    s.git(&repo, &["branch", "--set-upstream-to", "upstream/stable"]);
    s.git(&repo, &["config", "branch.previous.pushRemote", "fork"]);
    s.git(&repo, &["push", "-q", "fork", "HEAD~1:refs/heads/previous"]);
    let both = snapshot(&repo);
    assert_eq!(both.branch.sync_action().title(), "Pull upstream");
    assert_eq!(
        both.branch.push_target.as_ref().expect("fork").outgoing,
        Some(1)
    );
    s.ops().pull(&both.summary, &OperationContext::detached())?;
    assert_eq!(
        snapshot(&repo).branch.sync_action().description(),
        "2 commits ahead"
    );
    Ok(())
}

#[test]
fn hook_refusal_and_lost_id_after_success_have_distinct_commit_results() -> Result<(), GitError> {
    let s = Sandbox::new();
    let root = s.repo("hooks", &[("file", "base")]);
    let ops = s.ops();
    write(&root, "file", "staged");
    s.git(&root, &["add", "file"]);
    let snap = snapshot(&root);
    let review = snap.commit_review.expect("review");
    let commit = || {
        ops.commit(
            &snap.summary,
            review,
            &CommitMessage::new("only once", ""),
            &OperationContext::detached(),
        )
    };
    let hook = |name: &str, body: &str| {
        let path = root.join(".git/hooks").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write fixture hook");
        path
    };
    let refusal = hook("pre-commit", "exit 1");
    assert!(commit().is_err());
    assert_eq!(snapshot(&root).commit_review, Some(review));
    fs::remove_file(refusal).expect("remove temporary refusal");
    // Hide HEAD only after Git has updated the ref, so the separate ID lookup fails.
    hook("post-commit", "mv .git/HEAD .git/saved-head");
    let outcome = commit()?;
    fs::rename(root.join(".git/saved-head"), root.join(".git/HEAD")).expect("restore HEAD");
    assert_eq!(outcome.short_id, "");
    assert_eq!(s.git(&root, &["rev-list", "--count", "HEAD"]).trim(), "2");
    assert_eq!(
        s.git(&root, &["log", "-1", "--format=%s"]).trim(),
        "only once"
    );
    Ok(())
}

#[test]
fn unresolved_configured_upstream_does_not_offer_publication() {
    let s = Sandbox::new();
    let repo = s.repo("unmapped", &[("file", "base")]);
    s.git(&repo, &["config", "branch.main.remote", "absent"]);
    s.git(&repo, &["config", "branch.main.merge", "refs/heads/stable"]);
    let branch = snapshot(&repo).branch;
    assert_eq!(branch.tracking, gittsu_core::Tracking::Unknown);
    assert!(!matches!(
        branch.sync_action(),
        gittsu_core::SyncAction::PublishBranch
    ));
}

#[test]
fn resolves_only_the_selected_reviewed_merge_path() -> Result<(), GitError> {
    let sandbox = Sandbox::new();
    let dir = sandbox.repo(
        "merge",
        &[
            ("a file.txt", "base\n"),
            ("deleted", "base\n"),
            ("normal", "one\n"),
        ],
    );
    sandbox.git(&dir, &["switch", "-c", "incoming"]);
    write(&dir, "a file.txt", "incoming\n");
    write(&dir, "deleted", "incoming\n");
    sandbox.git(&dir, &["commit", "-am", "incoming"]);
    sandbox.git(&dir, &["switch", "main"]);
    write(&dir, "a file.txt", "ours\n");
    sandbox.git(&dir, &["rm", "deleted"]);
    sandbox.git(&dir, &["commit", "-am", "ours"]);
    let merge = Command::new("git")
        .current_dir(&dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &sandbox.config_file)
        .args(["merge", "incoming"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let snap = snapshot(&dir);
    let repo = &snap.summary;
    let review = snap.commit_review.unwrap();
    let ops = sandbox.ops();
    let ctx = OperationContext::detached();
    let path = Path::new("a file.txt");
    assert!(change(&snap, "a file.txt").unwrap().is_conflicted());
    assert!(change(&snap, "deleted").unwrap().is_conflicted());
    let before = sandbox.git(&dir, &["ls-files", "-u"]);
    assert!(ops.stage_paths(repo, &[path.into()], &ctx).is_err());
    assert!(ops.unstage_paths(repo, &[path.into()], &ctx).is_err());
    assert!(ops.resolve_conflict(repo, path, review, &ctx).is_err());
    fs::remove_file(dir.join("deleted")).unwrap();
    assert!(change(&snapshot(&dir), "deleted").unwrap().is_conflicted());
    assert!(
        ops.resolve_conflict(repo, Path::new("deleted"), review, &ctx)
            .is_err()
    );
    write(&dir, "a file.txt", "binary\0data");
    assert!(ops.resolve_conflict(repo, path, review, &ctx).is_err());
    write(&dir, "a file.txt", "resolved\n");
    write(&dir, "editor.exe", "invalid");
    assert!(matches!(
        ops.open_conflict(repo, path, review, &dir.join("editor.exe"), &ctx),
        Err(GitError::InvalidInput { .. })
    ));
    let cancelled = OperationContext::detached();
    cancelled.cancel.cancel();
    assert!(
        ops.resolve_conflict(repo, path, review, &cancelled)
            .is_err()
    );
    write(&dir, ".git/index.lock", "held");
    assert!(ops.resolve_conflict(repo, path, review, &ctx).is_err());
    assert_eq!(
        fs::read_to_string(dir.join(".git/index.lock")).unwrap(),
        "held"
    );
    fs::remove_file(dir.join(".git/index.lock")).unwrap();
    write(&dir, "normal", "two\n");
    sandbox.git(&dir, &["add", "normal"]);
    assert!(matches!(
        ops.resolve_conflict(repo, path, review, &ctx),
        Err(GitError::StaleContent { .. })
    ));
    assert_eq!(sandbox.git(&dir, &["ls-files", "-u"]), before);
    let fresh = snapshot(&dir).commit_review.unwrap();
    ops.resolve_conflict(repo, path, fresh, &ctx)?;
    assert_eq!(sandbox.git(&dir, &["show", ":a file.txt"]), "resolved\n");
    assert_eq!(sandbox.git(&dir, &["show", ":normal"]), "two\n");
    assert!(change(&snapshot(&dir), "deleted").unwrap().is_conflicted());
    assert!(
        !change(&snapshot(&dir), "a file.txt")
            .unwrap()
            .is_conflicted()
    );
    assert!(ops.resolve_conflict(repo, path, fresh, &ctx).is_err());
    sandbox.git(&dir, &["add", "-u"]);
    assert!(!snapshot(&dir).changes.iter().any(FileChange::is_conflicted));
    Ok(())
}

#[test]
fn branch_switch_preserves_partial_staging_and_rejects_stale_review() -> Result<(), GitError> {
    let s = Sandbox::new();
    let dir = s.repo("switch", &[("a.txt", "base\n")]);
    s.git(&dir, &["branch", "feature"]);
    let ops = s.ops();
    let repo = summary(&dir);
    let target = GixGitBackend::new()
        .load_branches(&repo)?
        .into_iter()
        .find(|b| b.name == "feature")
        .expect("target");
    let ctx = OperationContext::detached();
    write(&dir, "a.txt", "staged\n");
    s.git(&dir, &["add", "a.txt"]);
    let old = snapshot(&dir).commit_review.expect("review");
    write(&dir, "a.txt", "restaged\n");
    s.git(&dir, &["add", "a.txt"]);
    write(&dir, "a.txt", "unstaged\n");
    assert!(matches!(
        ops.switch_branch(&repo, &target, old, &ctx),
        Err(GitError::StaleContent { .. })
    ));
    assert_eq!(s.git(&dir, &["branch", "--show-current"]).trim(), "main");
    let fresh = snapshot(&dir).commit_review.expect("fresh");
    ops.switch_branch(&repo, &target, fresh, &ctx)?;
    assert_eq!(s.git(&dir, &["branch", "--show-current"]).trim(), "feature");
    assert_eq!(s.git(&dir, &["show", ":a.txt"]), "restaged\n");
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).expect("file"),
        "unstaged\n"
    );
    Ok(())
}
