//! Integration tests for [`GixGitBackend`] using isolated temporary Git repositories.
//!
//! Prerequisite: `git` CLI available on `PATH` for creating isolated test fixtures.
//! All tests isolate Git configuration (`GIT_CONFIG_NOSYSTEM=1` and a temporary empty
//! global config) so personal Git settings never influence test outcomes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use gittsu_core::{
    BranchState, CommitHistory, DiffLineKind, DiffSide, FileDiff, FileStatus, GitBackend, GitError,
    github_repo_for,
};
use gittsu_git::GixGitBackend;
use tempfile::TempDir;

fn protected_bytes(repo: &TempRepo) -> [Vec<u8>; 8] {
    [
        ".git/index",
        ".git/HEAD",
        ".git/refs/heads/main",
        ".git/config",
        "mixed.txt",
        "staged_new.txt",
        "tracked_mod.txt",
        "untracked.txt",
    ]
    .map(|path| fs::read(repo.path().join(path)).expect("read protected fixture bytes"))
}

struct TempRepo {
    dir: TempDir,
    empty_config: TempDir,
}

impl TempRepo {
    fn init() -> Self {
        let dir = TempDir::new().expect("create temp repo dir");
        let empty_config = TempDir::new().expect("create temp config dir");
        let config_file = empty_config.path().join("gitconfig");
        fs::write(&config_file, "").expect("write empty gitconfig");

        let repo = Self { dir, empty_config };
        repo.git(&["init", "-b", "main"]);
        repo
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, args: &[&str]) -> String {
        let config_file = self.empty_config.path().join("gitconfig");
        let output = Command::new("git")
            .current_dir(self.dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &config_file)
            .args([
                "-c",
                "user.name=gittsu Test",
                "-c",
                "user.email=test@gittsu.dev",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .expect("git executable must be available for integration test fixtures");

        assert!(
            output.status.success(),
            "git {:?} failed:\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write_file(&self, rel: &str, content: &str) {
        let full = self.dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(full, content).expect("write fixture file");
    }

    fn write_bytes(&self, rel: &str, content: &[u8]) {
        let full = self.dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(full, content).expect("write binary fixture file");
    }

    fn commit_all(&self, message: &str) {
        self.git(&["add", "."]);
        self.git(&["commit", "-m", message]);
    }
}

#[test]
fn discovers_repository_from_root_and_subdirectory() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("nested/dir/hello.txt", "hello\n");
    repo.commit_all("initial");

    let backend = GixGitBackend::new();
    let from_root = backend.discover_repository(repo.path())?;
    let from_sub = backend.discover_repository(&repo.path().join("nested").join("dir"))?;

    assert_eq!(from_root.path, from_sub.path);
    assert_eq!(from_root.id, from_sub.id);
    Ok(())
}

#[test]
fn lists_remote_fetch_urls_without_touching_configuration() -> Result<(), GitError> {
    let repo = TempRepo::init();
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    assert_eq!(backend.load_remotes(&summary)?, Vec::new());

    repo.git(&["remote", "add", "origin", "https://github.com/me/fork.git"]);
    repo.git(&[
        "remote",
        "add",
        "upstream",
        "git@github.com:org/project.git",
    ]);
    repo.git(&[
        "remote",
        "add",
        "mirror",
        "https://gitlab.com/org/project.git",
    ]);
    let config = fs::read(repo.path().join(".git/config")).expect("read config");

    let remotes = backend.load_remotes(&summary)?;
    let listed: Vec<(&str, &str)> = remotes
        .iter()
        .map(|remote| (remote.name.as_str(), remote.fetch_url.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("mirror", "https://gitlab.com/org/project.git"),
            ("origin", "https://github.com/me/fork.git"),
            ("upstream", "git@github.com:org/project.git"),
        ]
    );
    assert_eq!(
        github_repo_for(&remotes, Some("upstream")).map(|repo| repo.slug()),
        Some("org/project".to_owned())
    );
    assert_eq!(
        fs::read(repo.path().join(".git/config")).expect("reread config"),
        config
    );
    Ok(())
}

#[test]
fn rejects_non_repository_and_missing_paths() {
    let temp = TempDir::new().expect("temp dir");
    let backend = GixGitBackend::new();

    let not_repo = backend.discover_repository(temp.path());
    assert!(matches!(not_repo, Err(GitError::RepositoryNotFound { .. })));

    let missing = backend.discover_repository(&temp.path().join("does-not-exist"));
    assert!(matches!(missing, Err(GitError::RepositoryNotFound { .. })));
}

#[test]
fn inspects_clean_working_tree_and_real_commit_history() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("README.md", "# Test\n");
    repo.commit_all("initial commit\n\nDetailed body line.");
    repo.write_file("README.md", "# Test\nSecond line\n");
    repo.commit_all("second commit");

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;

    assert!(snapshot.is_clean());
    assert_eq!(snapshot.changed_file_count(), 0);
    assert!(matches!(
        snapshot.branch.state,
        BranchState::Named { ref name, .. } if name == "main"
    ));

    assert!(matches!(snapshot.history, CommitHistory::Available(_)));
    let commits = snapshot.history.commits();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].summary, "second commit");
    assert_eq!(commits[1].summary, "initial commit");
    assert_eq!(commits[1].body.as_deref(), Some("Detailed body line."));
    assert_eq!(commits[0].author_name, "gittsu Test");

    // On-demand commit detail diff
    let detail = backend.load_commit_detail(&summary, &commits[0].id)?;
    assert_eq!(detail.changed_files.as_ref(), &[Path::new("README.md")]);
    assert!(matches!(
        detail.diff,
        FileDiff::Unified {
            additions: 1,
            deletions: 0,
            ..
        }
    ));

    Ok(())
}

fn assert_unified_counts(diff: &FileDiff, expected_add: usize, expected_del: usize) {
    assert!(matches!(
        diff,
        FileDiff::Unified {
            additions,
            deletions,
            ..
        } if *additions == expected_add && *deletions == expected_del
    ));
}

#[test]
fn detects_untracked_modified_deleted_staged_mixed_and_computes_real_diffs() -> Result<(), GitError>
{
    let repo = TempRepo::init();
    repo.write_file("tracked_mod.txt", "line1\nline2\n");
    repo.write_file("tracked_del.txt", "to delete\n");
    repo.write_file("mixed.txt", "v1\n");
    repo.write_file("staged_mod.txt", "before\n");
    repo.commit_all("initial");

    repo.write_file("untracked.txt", "brand new\nline b\n");
    repo.write_file("tracked_mod.txt", "line1\nline2 updated\nline3\n");
    fs::remove_file(repo.path().join("tracked_del.txt")).expect("delete tracked file");
    repo.write_file("staged_new.txt", "staged content\n");
    repo.git(&["add", "staged_new.txt"]);
    repo.write_file("staged_mod.txt", "after\n");
    repo.git(&["add", "staged_mod.txt"]);
    repo.write_file("mixed.txt", "v2 staged\n");
    repo.git(&["add", "mixed.txt"]);
    repo.write_file("mixed.txt", "v3 unstaged\n");

    let before_porcelain = repo.git(&["status", "--porcelain=v2"]);
    let before_bytes = protected_bytes(&repo);
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;

    let find = |name: &str| {
        snapshot
            .changes
            .iter()
            .find(|c| c.path == Path::new(name))
            .expect("expected changed file entry")
    };

    let untracked = find("untracked.txt");
    assert_eq!(
        (untracked.staged, untracked.unstaged),
        (None, Some(FileStatus::Untracked))
    );
    assert_unified_counts(
        &backend.load_file_diff(&summary, untracked, untracked.default_diff_side())?,
        2,
        0,
    );

    let modified = find("tracked_mod.txt");
    assert_eq!(
        (modified.staged, modified.unstaged),
        (None, Some(FileStatus::Modified))
    );
    let mod_diff = backend.load_file_diff(&summary, modified, modified.default_diff_side())?;
    assert_unified_counts(&mod_diff, 2, 1);
    if let FileDiff::Unified { hunks, .. } = mod_diff {
        assert!(
            hunks[0]
                .lines
                .iter()
                .any(|l| l.kind == DiffLineKind::Added && l.content == "line2 updated")
        );
    }

    let deleted = find("tracked_del.txt");
    assert_eq!(
        (deleted.staged, deleted.unstaged),
        (None, Some(FileStatus::Deleted))
    );
    assert_unified_counts(
        &backend.load_file_diff(&summary, deleted, deleted.default_diff_side())?,
        0,
        1,
    );

    let staged_new = find("staged_new.txt");
    assert_eq!(
        (staged_new.staged, staged_new.unstaged),
        (Some(FileStatus::Added), None)
    );
    assert_unified_counts(
        &backend.load_file_diff(&summary, staged_new, staged_new.default_diff_side())?,
        1,
        0,
    );

    let staged_mod = find("staged_mod.txt");
    assert_eq!(
        (staged_mod.staged, staged_mod.unstaged),
        (Some(FileStatus::Modified), None)
    );
    assert_unified_counts(
        &backend.load_file_diff(&summary, staged_mod, staged_mod.default_diff_side())?,
        1,
        1,
    );

    let mixed = find("mixed.txt");
    assert_eq!(
        (mixed.staged, mixed.unstaged),
        (Some(FileStatus::Modified), Some(FileStatus::Modified))
    );
    assert!(mixed.is_partially_staged());
    assert_eq!(protected_bytes(&repo), before_bytes);
    let after_porcelain = repo.git(&["status", "--porcelain=v2"]);
    assert_eq!(before_porcelain, after_porcelain);
    Ok(())
}

#[test]
fn guards_binary_and_oversized_files_from_inline_diff() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("init.txt", "ok\n");
    repo.commit_all("initial");

    repo.write_bytes("asset.bin", &[0x89, 0x50, 0x4E, 0x47, 0x00, 0x0D, 0x0A]);
    repo.write_bytes("huge.txt", &vec![b'a'; 1_200_000]);

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;

    let binary = snapshot
        .changes
        .iter()
        .find(|c| c.path == Path::new("asset.bin"))
        .expect("binary entry");
    assert!(matches!(
        backend.load_file_diff(&summary, binary, binary.default_diff_side())?,
        FileDiff::Binary { .. }
    ));

    let huge = snapshot
        .changes
        .iter()
        .find(|c| c.path == Path::new("huge.txt"))
        .expect("oversized entry");
    assert!(matches!(
        backend.load_file_diff(&summary, huge, huge.default_diff_side())?,
        FileDiff::TooLarge { .. }
    ));
    Ok(())
}

#[test]
fn handles_unborn_branch_and_detached_head() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("first.txt", "hello\n");
    repo.git(&["add", "first.txt"]);

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let unborn_snapshot = backend.load_snapshot(&summary)?;

    assert!(unborn_snapshot.branch.is_unborn());
    assert!(matches!(
        unborn_snapshot.branch.state,
        BranchState::Unborn { ref name } if name == "main"
    ));
    assert_eq!(unborn_snapshot.history.commits(), []);
    assert!(
        unborn_snapshot
            .changes
            .iter()
            .any(|c| c.path == Path::new("first.txt") && c.staged == Some(FileStatus::Added))
    );

    // Commit and detach HEAD
    repo.commit_all("initial");
    let head_oid = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["checkout", "--detach", &head_oid]);

    let detached_snapshot = backend.load_snapshot(&summary)?;
    assert!(detached_snapshot.branch.is_detached());
    assert!(matches!(
        detached_snapshot.branch.state,
        BranchState::Detached { ref short_oid } if head_oid.starts_with(short_oid)
    ));
    Ok(())
}

#[test]
fn reports_upstream_tracking_branch_with_ahead_and_behind_counts() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("base.txt", "base\n");
    repo.commit_all("base");

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;

    // No remote configured: the branch must be offered for publishing.
    let local_only = backend.load_snapshot(&summary)?;
    assert!(matches!(
        local_only.branch.state,
        BranchState::Named { upstream: None, .. }
    ));

    // Configure an upstream without contacting any network remote.
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://example.invalid/gittsu.git",
    ]);
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);

    // Upstream configured but never fetched: report the name with zero counts.
    let never_fetched = backend.load_snapshot(&summary)?;
    assert!(matches!(
        never_fetched.branch.state,
        BranchState::Named { upstream: Some(ref up), ahead: 0, behind: 0, .. } if up == "origin/main"
    ));

    // Diverge: one remote-only commit and two local-only commits.
    repo.git(&["checkout", "-b", "remote-side"]);
    repo.write_file("remote.txt", "remote\n");
    repo.commit_all("remote only");
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    repo.git(&["checkout", "main"]);
    repo.write_file("local-a.txt", "a\n");
    repo.commit_all("local a");
    repo.write_file("local-b.txt", "b\n");
    repo.commit_all("local b");

    let status_before = repo.git(&["status", "--porcelain"]);
    let diverged = backend.load_snapshot(&summary)?;
    assert!(matches!(
        diverged.branch.state,
        BranchState::Named { upstream: Some(ref up), ahead: 2, behind: 1, .. } if up == "origin/main"
    ));
    assert_eq!(diverged.branch.sync_action().title(), "Pull origin");
    assert_eq!(repo.git(&["status", "--porcelain"]), status_before);
    Ok(())
}

#[test]
fn staged_and_unstaged_sides_of_a_partially_staged_file_diff_independently() -> Result<(), GitError>
{
    let repo = TempRepo::init();
    repo.write_file("mixed.txt", "v1\n");
    repo.commit_all("initial");
    repo.write_file("mixed.txt", "v2 staged\n");
    repo.git(&["add", "mixed.txt"]);
    repo.write_file("mixed.txt", "v3 unstaged\n");

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;
    let mixed = snapshot
        .changes
        .iter()
        .find(|c| c.path == Path::new("mixed.txt"))
        .expect("mixed entry");
    assert_eq!(mixed.default_diff_side(), DiffSide::Unstaged);
    let side_lines = |side: DiffSide| -> Result<Vec<(DiffLineKind, String)>, GitError> {
        let FileDiff::Unified { hunks, .. } = backend.load_file_diff(&summary, mixed, side)? else {
            return Ok(Vec::new());
        };
        Ok(hunks
            .iter()
            .flat_map(|hunk| hunk.lines.iter())
            .map(|line| (line.kind, line.content.clone()))
            .collect())
    };
    assert_eq!(
        side_lines(DiffSide::Staged)?,
        vec![
            (DiffLineKind::Removed, "v1".to_owned()),
            (DiffLineKind::Added, "v2 staged".to_owned()),
        ]
    );
    assert_eq!(
        side_lines(DiffSide::Unstaged)?,
        vec![
            (DiffLineKind::Removed, "v2 staged".to_owned()),
            (DiffLineKind::Added, "v3 unstaged".to_owned()),
        ]
    );

    Ok(())
}

#[test]
fn history_cache_tracks_head_and_unknown_tracking_is_explicit() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("a", "one\n");
    repo.commit_all("one");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let first = backend.load_snapshot(&summary)?;
    let second = backend.load_snapshot(&summary)?;
    assert!(std::ptr::eq(
        first.history.commits(),
        second.history.commits()
    ));
    repo.write_file("b", "two\n");
    repo.commit_all("two");
    repo.git(&["remote", "add", "origin", "../fixture.git"]);
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let latest = backend.load_snapshot(&summary)?;
    assert_eq!(latest.history.commits().len(), 2);
    assert_eq!(latest.branch.tracking, gittsu_core::Tracking::Unknown);
    assert!(matches!(
        latest.branch.sync_action(),
        gittsu_core::SyncAction::Fetch { .. }
    ));
    Ok(())
}

#[test]
fn aggregate_commit_limit_preserves_the_complete_path_list() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("000.txt", &"a\n".repeat(200_001));
    for n in 1..52 {
        repo.write_file(&format!("{n:03}.txt"), "b\n");
    }
    repo.commit_all("large");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;
    let detail = backend.load_commit_detail(&summary, &snapshot.history.commits()[0].id)?;
    assert_eq!(detail.changed_files.len(), 52);
    assert!(matches!(
        detail.file_preview(51),
        FileDiff::Unavailable { .. }
    ));
    assert!(
        matches!(detail.diff,FileDiff::Unified{ref hunks,..} if hunks.len()==2 && hunks[0].lines[0].content.contains("aggregate"))
    );
    Ok(())
}

#[test]
fn commit_history_populates_parents_refs_and_multi_lane_merge_graph() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("base.txt", "base\n");
    repo.commit_all("base");

    repo.git(&["checkout", "-b", "feature"]);
    repo.write_file("feat.txt", "feat\n");
    repo.commit_all("feature work");

    repo.git(&["checkout", "main"]);
    repo.write_file("main.txt", "main\n");
    repo.commit_all("main work");

    repo.git(&["merge", "--no-ff", "feature", "-m", "merge feature"]);
    repo.git(&["tag", "v1.0"]);
    repo.git(&["checkout", "-b", "unmerged", "HEAD~1"]);
    repo.write_file("other.txt", "other");
    repo.commit_all("unrelated work");
    repo.git(&["checkout", "main"]);

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;
    let commits = snapshot.history.commits();

    assert_eq!(commits.len(), 4);
    let merge_commit = commits
        .iter()
        .find(|commit| commit.summary == "merge feature")
        .expect("merge commit");
    // A ready merge side should be adjacent to the merge, before the mainline continues.
    assert_eq!(merge_commit.parents.len(), 2);
    assert_eq!(commits[1].id, merge_commit.parents[1]);
    assert!(merge_commit.is_merge());
    assert!(merge_commit.refs.iter().any(|r| r.name == "main"));
    assert!(merge_commit.refs.iter().any(|r| r.name == "v1.0"));

    let feature_commit = commits
        .iter()
        .find(|commit| commit.summary == "feature work")
        .expect("feature commit");
    assert!(feature_commit.refs.iter().any(|r| r.name == "feature"));

    let graph = gittsu_core::build_commit_graph(commits);
    assert_eq!(graph.len(), 4);
    assert!(graph.max_lanes() >= 2);
    assert!(graph.rows()[1..].iter().all(|row| row.has_incoming));
    assert_eq!(graph.rows()[3].lane, 0);
    Ok(())
}

#[test]
fn ancestor_tip_follows_descendants_and_ref_changes_invalidate_history() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("a", "base");
    repo.commit_all("base");
    repo.git(&["branch", "old"]);
    repo.write_file("a", "middle");
    repo.commit_all("middle");
    repo.write_file("a", "tip");
    repo.commit_all("tip");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let first = backend.load_snapshot(&summary)?;
    let commits = first.history.commits();
    assert_eq!(
        commits
            .iter()
            .map(|c| c.summary.as_str())
            .collect::<Vec<_>>(),
        ["tip", "middle", "base"]
    );
    repo.git(&["tag", "fresh", "HEAD~1"]);
    repo.git(&["branch", "same-tip", "HEAD~1"]);
    repo.git(&["tag", "-a", "annotated", "-m", "label", "HEAD~1"]);
    let next = backend.load_snapshot(&summary)?;
    for name in ["same-tip", "annotated"] {
        assert!(
            next.history.commits()[1]
                .refs
                .iter()
                .any(|label| label.name == name)
        );
    }
    assert!(
        next.history.commits()[1]
            .refs
            .iter()
            .any(|r| r.name == "fresh")
    );
    Ok(())
}

#[test]
fn packed_history_preserves_symbolic_names_and_rechecks_targets() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("a", "base");
    repo.commit_all("base");
    repo.git(&["tag", "-a", "release", "-m", "base"]);
    repo.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    repo.write_file("a", "tip");
    repo.commit_all("tip");
    repo.git(&["pack-refs", "--all"]);
    repo.git(&["tag", "-a", "nested", "-m", "nested", "release"]);
    repo.git(&[
        "symbolic-ref",
        "refs/heads/alias",
        "refs/remotes/origin/topic",
    ]);
    repo.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/topic",
    ]);

    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let first = backend.load_snapshot(&summary)?;
    assert!(matches!(first.history, CommitHistory::Available(_)));
    let base = &first.history.commits()[1];
    assert_eq!(base.refs.len(), 4);
    for name in ["release", "nested", "origin/topic", "alias"] {
        assert!(base.refs.iter().any(|label| label.name == name));
    }
    let warm = backend.load_snapshot(&summary)?;
    assert!(std::ptr::eq(
        first.history.commits(),
        warm.history.commits()
    ));

    repo.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    let moved = backend.load_snapshot(&summary)?;
    let commits = moved.history.commits();
    for name in ["origin/topic", "alias"] {
        assert!(commits[0].refs.iter().any(|label| label.name == name));
        assert!(!commits[1].refs.iter().any(|label| label.name == name));
    }
    repo.write_file(
        ".git/refs/remotes/origin/topic",
        "1111111111111111111111111111111111111111\n",
    );
    let broken = backend.load_snapshot(&summary)?;
    assert!(matches!(broken.history, CommitHistory::Partial { .. }));
    assert_eq!(broken.history.commits()[1].refs.len(), 2);
    repo.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    let restored = backend.load_snapshot(&summary)?;
    assert!(matches!(restored.history, CommitHistory::Available(_)));
    assert_eq!(restored.history.commits(), commits);
    Ok(())
}

#[test]
fn history_limit_is_visible_only_when_another_commit_exists() -> Result<(), GitError> {
    use std::io::Write;
    use std::process::Stdio;
    let repo = TempRepo::init();
    let mut import = Command::new("git")
        .current_dir(repo.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            repo.empty_config.path().join("gitconfig"),
        )
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .expect("start import");
    let mut input = import.stdin.take().expect("input");
    for i in 1..=200 {
        writeln!(
            input,
            "commit refs/heads/main\ncommitter Test <test@example.org> {i} +0000\ndata 1\nx\n"
        )
        .expect("commit");
    }
    drop(input);
    assert!(import.wait().expect("import").success());
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let exact = backend.load_snapshot(&summary)?;
    assert_eq!(exact.history.commits().len(), 200);
    assert!(matches!(exact.history, CommitHistory::Available(_)));
    repo.write_file("next", "next");
    repo.commit_all("next");
    // Stale local tips must not displace HEAD's ancestry in a capped walk.
    repo.git(&["branch", "old", "HEAD~200"]);
    repo.git(&["branch", "recent", "HEAD~2"]);
    let more = backend.load_snapshot(&summary)?;
    assert_eq!(more.history.commits().len(), 200);
    assert!(matches!(more.history, CommitHistory::Partial { .. }));
    let commits = more.history.commits();
    assert!(commits[2].refs.iter().any(|label| label.name == "recent"));
    for pair in commits.windows(2) {
        assert_eq!(pair[0].parents[0], pair[1].id);
    }
    let graph = gittsu_core::build_commit_graph(commits);
    assert_eq!(graph.max_lanes(), 1);
    assert!(graph.rows()[1..].iter().all(|row| row.has_incoming));
    Ok(())
}

#[test]
fn damaged_ref_is_reported_without_hiding_valid_history() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("a", "one");
    repo.commit_all("one");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let _ = backend.load_snapshot(&summary)?;
    repo.write_file(".git/refs/tags/broken", "invalid\n");
    let partial = backend.load_snapshot(&summary)?;
    assert_eq!(partial.history.commits().len(), 1);
    assert!(matches!(partial.history, CommitHistory::Partial { .. }));
    Ok(())
}

#[test]
fn live_watch_coalesces_saves_and_tracks_external_index_and_refs() -> Result<(), GitError> {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};
    let repo = TempRepo::init();
    repo.write_file("tracked", "initial\n");
    repo.write_file(".gitignore", "*.generated\n/target/\n/mixed/\n");
    repo.write_file("mixed/tracked", "tracked output\n");
    repo.git(&["add", "-f", "mixed/tracked"]);
    repo.commit_all("start");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let (send, rx) = mpsc::channel();
    let watch = backend
        .watch_repository(
            &summary,
            Arc::new(move |at| {
                let _ = send.send(at);
            }),
        )?
        .expect("native watch");
    let receive = || {
        rx.recv_timeout(Duration::from_secs(6))
            .expect("notification");
    };
    let quiet = || {
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(450)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
    };
    repo.write_file("build.generated", "ignored\n");
    for i in 0..320 {
        repo.write_file(&format!("target/cache/temp-{i}"), "ignored build\n");
    }
    backend.load_snapshot(&summary)?;
    quiet();
    let start = Instant::now();
    let mut last_write = start;
    for n in 0..50 {
        last_write = Instant::now();
        repo.write_file("tracked", &format!("edit {n}\n"));
    }
    // Slow disks can span several quiet windows or the 900 ms progress deadline.
    // Require one signal for a short burst and eventual coverage of the final save.
    let elapsed = start.elapsed();
    let mut signals = 1;
    while rx
        .recv_timeout(Duration::from_secs(6))
        .expect("save notification")
        .at
        < last_write
    {
        signals += 1;
    }
    assert!(signals <= 1 + elapsed.as_millis() / 150);
    println!(
        "50 saves in {elapsed:?}, {signals} signals by {:?}",
        start.elapsed()
    );
    assert!(backend.load_snapshot(&summary)?.changes[0].has_unstaged());
    quiet();
    repo.git(&["add", "tracked"]);
    receive();
    let staged = backend.load_snapshot(&summary)?;
    assert!(staged.changes[0].has_staged());
    assert!(!staged.changes[0].has_unstaged());
    repo.git(&["commit", "-m", "external"]);
    receive();
    assert_eq!(backend.load_snapshot(&summary)?.history.commits().len(), 2);
    repo.git(&["tag", "external-tag"]);
    receive();
    repo.write_file("new", "new");
    receive();
    fs::rename(repo.path().join("new"), repo.path().join("renamed")).expect("rename");
    receive();
    fs::remove_file(repo.path().join("renamed")).expect("delete");
    receive();
    for i in 0..300 {
        repo.write_file(&format!("target/cache/temp-{i}"), "another build\n");
    }
    repo.write_file("mixed/tracked", "changed tracked file\n");
    receive();
    assert!(
        backend
            .load_snapshot(&summary)?
            .changes
            .iter()
            .any(|change| change.path == Path::new("mixed/tracked") && change.has_unstaged())
    );
    drop(watch);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    Ok(())
}

#[test]
fn live_watch_observes_linked_worktree_index_and_common_refs() -> Result<(), GitError> {
    use std::sync::{Arc, mpsc};
    let repo = TempRepo::init();
    repo.write_file("tracked", "initial\n");
    repo.commit_all("start");
    let other = TempDir::new().expect("linked checkout");
    let linked = other.path().to_str().expect("fixture path");
    repo.git(&["worktree", "add", "-b", "topic", linked]);
    fs::write(other.path().join("tracked"), "edit\n").expect("worktree change");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(other.path())?;
    let (send, rx) = mpsc::channel();
    let _lease = backend
        .watch_repository(
            &summary,
            Arc::new(move |_| {
                let _ = send.send(());
            }),
        )?
        .expect("native watch");
    repo.git(&["-C", linked, "add", "tracked"]);
    rx.recv_timeout(std::time::Duration::from_secs(6))
        .expect("linked index");
    assert!(backend.load_snapshot(&summary)?.changes[0].has_staged());
    repo.git(&["tag", "shared-tag"]);
    rx.recv_timeout(std::time::Duration::from_secs(6))
        .expect("shared ref");
    Ok(())
}

#[test]
fn commit_previews_keep_duplicate_filenames_and_totals_separate() -> Result<(), GitError> {
    let repo = TempRepo::init();
    repo.write_file("a/file", "old\n");
    repo.commit_all("base");
    repo.write_file("a/file", "new\n");
    repo.write_file("b/file", "second\nline\n");
    repo.commit_all("two files");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let snapshot = backend.load_snapshot(&summary)?;
    let detail = backend.load_commit_detail(&summary, &snapshot.history.commits()[0].id)?;
    assert_eq!(
        detail.changed_files.as_ref(),
        &[Path::new("a/file"), Path::new("b/file")]
    );
    assert_eq!(
        detail.statuses.as_ref(),
        &[
            gittsu_core::FileStatus::Modified,
            gittsu_core::FileStatus::Added
        ]
    );
    assert_unified_counts(&detail.diff, 3, 1);
    assert_unified_counts(detail.file_preview(0), 1, 1);
    assert_unified_counts(detail.file_preview(1), 2, 0);
    Ok(())
}

#[test]
fn reports_snapshot_steps_without_changing_the_result() -> Result<(), GitError> {
    use gittsu_core::LoadPhase;
    let repo = TempRepo::init();
    repo.write_file("example.txt", "first");
    repo.commit_all("initial");
    let backend = GixGitBackend::new();
    let summary = backend.discover_repository(repo.path())?;
    let steps = std::cell::RefCell::new(Vec::new());
    let result = backend.load_snapshot_with_progress(&summary, &|step, preview| {
        steps.borrow_mut().push(step);
        if step == LoadPhase::History {
            let preview = preview.expect("verified status before history");
            assert!(matches!(preview.history, CommitHistory::Loading));
            assert!(preview.is_clean());
            assert!(preview.commit_review.is_some());
        }
    })?;
    assert_eq!(
        steps.into_inner(),
        [
            LoadPhase::Opening,
            LoadPhase::Index,
            LoadPhase::Branch,
            LoadPhase::Status,
            LoadPhase::Verifying,
            LoadPhase::History
        ]
    );
    assert_eq!(result, backend.load_snapshot(&summary)?);
    Ok(())
}
