//! System `git` CLI adapter implementing [`GitOperations`].
//!
//! Every repository mutation runs the user's installed Git so that hooks, credential
//! helpers (Git Credential Manager, SSH agents), `.gitattributes` filters, and Git's own
//! safety checks apply exactly as on the command line. Reads stay in-process with `gix`.
//!
//! Commands run without a console window (Windows), with terminal prompts disabled
//! (`GIT_TERMINAL_PROMPT=0`), with an English locale for stable error classification,
//! and with literal pathspecs. Paths are passed through stdin (`--pathspec-from-file`)
//! where Git supports it, so long selections never hit command-line length limits.

mod conflicts;
mod diagnostics;
mod runner;
pub use diagnostics::classify_failure;
use gittsu_core::{
    CommitMessage, CommitOutcome, DiffSide, FileChange, FileStatus, GitError, GitOperations,
    HunkSelection, OperationContext, RepositorySummary, validate_branch_name,
};
use gix::bstr::ByteSlice;
use runner::GitCommand;
pub use runner::parse_progress_line;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use crate::GixGitBackend;
use crate::diff::{SideContent, apply_hunk_to_index, load_side_content};
use crate::review::{discard_review, git_path, hunk_review, stale};

/// Oldest supported Git release (`major`, `minor`): `switch`/`restore` and
/// `--pathspec-from-file` for every command gittsu uses.
pub const MIN_GIT_VERSION: (u32, u32) = (2, 30);

/// Maximum stderr bytes retained for diagnostics (the tail is kept).
const MAX_DIAGNOSTIC_BYTES: usize = 64 * 1024;

/// Upper bound for paths passed as arguments in one invocation (`git clean`).
const MAX_ARGS_CHARS_PER_BATCH: usize = 8 * 1024;

/// A located, version-checked `git` executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitExecutable {
    program: PathBuf,
    version: String,
}

impl GitExecutable {
    /// Locates `git` on `PATH` and checks it is at least [`MIN_GIT_VERSION`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError::GitUnavailable`] when Git is missing, cannot run, or is too old.
    pub fn detect() -> Result<Self, GitError> {
        Self::at("git")
    }

    /// Uses the Git executable at `program` after checking its version.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::GitUnavailable`] when the program cannot run or is too old.
    pub fn at(program: impl Into<PathBuf>) -> Result<Self, GitError> {
        let program = program.into();
        let stdout = runner::version_output(&program)?;
        let Some((major, minor)) = parse_git_version(&stdout) else {
            return Err(GitError::GitUnavailable {
                detail: "Unrecognized Git version output".to_owned(),
            });
        };
        if (major, minor) < MIN_GIT_VERSION {
            return Err(GitError::GitUnavailable {
                detail: format!(
                    "{stdout} is too old; gittsu needs Git {}.{} or newer.",
                    MIN_GIT_VERSION.0, MIN_GIT_VERSION.1
                ),
            });
        }
        let version = stdout
            .strip_prefix("git version ")
            .unwrap_or(&stdout)
            .to_owned();
        Ok(Self { program, version })
    }

    /// Version string reported by Git (for example `2.49.0.windows.1`).
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }
}

/// Parses `git version 2.49.0.windows.1` into `(2, 49)`.
#[must_use]
pub fn parse_git_version(output: &str) -> Option<(u32, u32)> {
    let version = output.trim().strip_prefix("git version ")?;
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// [`GitOperations`] implemented with the system `git` executable.
#[derive(Clone)]
pub struct CliGitOperations {
    git: GitExecutable,
    environment: Vec<(OsString, OsString)>,
}

impl std::fmt::Debug for CliGitOperations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliGitOperations").finish_non_exhaustive()
    }
}

impl CliGitOperations {
    /// Creates the adapter around a detected Git executable.
    #[must_use]
    pub const fn new(git: GitExecutable) -> Self {
        Self {
            git,
            environment: Vec::new(),
        }
    }

    /// Detects Git on `PATH` and creates the adapter.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::GitUnavailable`] when Git is missing or too old.
    pub fn detect() -> Result<Self, GitError> {
        GitExecutable::detect().map(Self::new)
    }

    /// Adds environment variables to every Git invocation (used by tests to isolate
    /// configuration with `GIT_CONFIG_GLOBAL` / `GIT_CONFIG_NOSYSTEM`).
    #[must_use]
    pub fn with_environment<K, V>(mut self, vars: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<OsString>,
        V: Into<OsString>,
    {
        self.environment
            .extend(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
        self
    }

    /// The Git executable this adapter runs.
    #[must_use]
    pub const fn executable(&self) -> &GitExecutable {
        &self.git
    }

    fn command(&self, operation: &'static str, cwd: &Path) -> GitCommand<'_> {
        GitCommand {
            ops: self,
            operation,
            cwd: cwd.to_path_buf(),
            args: Vec::new(),
            stdin: None,
            expected_review: None,
        }
    }

    /// Resolves the remote a fetch talks to: the current branch's remote, else the
    /// repository default (`origin`, or the only remote).
    fn fetch_remote(repo: &gix::Repository, operation: &'static str) -> Result<String, GitError> {
        let branch = current_branch_name(repo)?;
        let configured = branch.as_deref().and_then(|name| {
            repo.branch_remote_name(name.as_bytes().as_bstr(), gix::remote::Direction::Fetch)
                .map(|remote| remote.as_bstr().to_string())
        });
        configured
            .or_else(|| {
                repo.remote_default_name(gix::remote::Direction::Fetch)
                    .map(|name| name.to_string())
            })
            .ok_or_else(|| no_remote(operation))
    }
}

fn no_remote(operation: &'static str) -> GitError {
    GitError::SyncRejected {
        reason: format!(
            "This repository has no remote to {operation}. Add one (for example `origin`) first."
        ),
        detail: String::new(),
    }
}

fn current_branch_name(repo: &gix::Repository) -> Result<Option<String>, GitError> {
    repo.head_name()
        .map(|name| name.map(|name| name.shorten().to_string()))
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to read repository HEAD reference.".to_owned(),
            detail: err.to_string(),
        })
}

fn reserve_index(index: &Path) -> Result<tempfile::TempPath, GitError> {
    let lock = tempfile::Builder::new()
        .prefix("index.lock")
        .rand_bytes(0)
        .tempfile_in(index.parent().ok_or_else(stale)?)
        .map_err(|_| GitError::CommandFailed {
            operation: "update index",
            message: "Cannot reserve the index. Wait for other Git operations to finish.".into(),
            detail: String::new(),
        })?
        .into_temp_path();
    std::fs::copy(index, &lock).map_err(|_| stale())?;
    Ok(lock)
}

impl GitOperations for CliGitOperations {
    fn open_conflict(
        &self,
        repo: &RepositorySummary,
        path: &Path,
        review: gittsu_core::CommitReview,
        editor: &Path,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        conflicts::open(repo, path, review, editor, ctx)
    }

    fn resolve_conflict(
        &self,
        repo: &RepositorySummary,
        path: &Path,
        review: gittsu_core::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        conflicts::resolve(self, repo, path, review, ctx)
    }

    fn stage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        conflicts::guard_paths(repo, paths)?;
        self.command("stage", &repo.path)
            .args([
                "add",
                "--all",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ])
            .stdin(pathspec_input(paths)?)
            .run(ctx)
            .map(drop)
    }

    fn unstage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        // `git reset <paths>` also works on an unborn branch (it unstages to an empty tree).
        conflicts::guard_paths(repo, paths)?;
        self.command("unstage", &repo.path)
            .args([
                "reset",
                "--quiet",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ])
            .stdin(pathspec_input(paths)?)
            .run(ctx)
            .map(drop)
    }

    fn apply_hunk(
        &self,
        repo: &RepositorySummary,
        hunk: &HunkSelection,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        let (gix_repo, workdir) = GixGitBackend::open_worktree_repo(&repo.path)?;
        // Reserve Git's real index.lock before re-reading. Git updates the private
        // copy via index.lock.lock, then one rename publishes the verified entry.
        let index = gix_repo.index_path();
        let lock = reserve_index(&index)?;
        let change = FileChange {
            path: hunk.path.clone(),
            previous_path: None,
            staged: (hunk.side == DiffSide::Staged).then_some(FileStatus::Modified),
            unstaged: (hunk.side == DiffSide::Unstaged).then_some(FileStatus::Modified),
            diff: gittsu_core::FileDiff::unified(Arc::from(Vec::new())),
        };
        let SideContent::Bytes { before, after } =
            load_side_content(&gix_repo, &workdir, &change, hunk.side)?
        else {
            return Err(GitError::InvalidInput {
                reason: "Hunks of files over 1 MiB cannot be staged individually.".to_owned(),
            });
        };
        let (review, mode) = hunk_review(&gix_repo, &hunk.path, hunk.side, &before, &after)?;
        if review != hunk.review {
            return Err(stale());
        }
        let new_index_content = apply_hunk_to_index(
            &before,
            &after,
            hunk.side,
            hunk.hunk_index,
            &hunk.expected_header,
        )?;
        drop(gix_repo);

        let output = self
            .command("stage hunk", &repo.path)
            .args(["hash-object", "-w", "--stdin", "--no-filters"])
            .stdin(new_index_content)
            .run(ctx)?;
        let object_id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if object_id.is_empty() || !object_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(GitError::CommandFailed {
                operation: "stage hunk",
                message: "Git did not return an object id for the staged content.".to_owned(),
                detail: object_id,
            });
        }
        let mut info = format!("{mode:o} {object_id}\t").into_bytes();
        info.extend_from_slice(&git_path(&hunk.path)?);
        info.push(0);
        let private = self
            .clone()
            .with_environment([("GIT_INDEX_FILE", runner::command_path(lock.to_path_buf())?)]);
        private
            .command("stage hunk", &repo.path)
            .args(["update-index", "-z", "--index-info"])
            .stdin(info)
            .run(ctx)?;
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        lock.persist(&index).map_err(|_| stale())
    }

    fn review_discard(
        &self,
        repo: &RepositorySummary,
        changes: &[FileChange],
    ) -> Result<[u8; 32], GitError> {
        let (git, root) = GixGitBackend::open_worktree_repo(&repo.path)?;
        if root != std::fs::canonicalize(&repo.path).map_err(|_| stale())? {
            return Err(stale());
        }
        discard_review(&git, &root, changes)
    }

    fn discard_changes(
        &self,
        repo: &RepositorySummary,
        changes: &[FileChange],
        review: [u8; 32],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        if self.review_discard(repo, changes)? != review {
            return Err(stale());
        }
        let mut tracked = Vec::new();
        let mut untracked = Vec::new();
        for change in changes {
            match change.unstaged {
                None => {}
                Some(FileStatus::Untracked) => untracked.push(change.path.clone()),
                // A working-tree rename is a deleted tracked file plus a new untracked one.
                Some(FileStatus::Renamed) => {
                    if let Some(previous) = &change.previous_path {
                        tracked.push(previous.clone());
                    }
                    untracked.push(change.path.clone());
                }
                Some(_) => tracked.push(change.path.clone()),
            }
        }

        if !tracked.is_empty() {
            self.command("discard", &repo.path)
                .args([
                    "restore",
                    "--worktree",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ])
                .stdin(pathspec_input(&tracked)?)
                .run(ctx)
                .map_err(|_| partial_discard())?;
        }
        // `git clean` has no --pathspec-from-file; batch arguments to stay under
        // command-line limits. Without -x, ignored files are never removed.
        for batch in path_batches(&untracked) {
            self.command("discard", &repo.path)
                .args(["clean", "--force", "--quiet", "--"])
                .args(batch)
                .run(ctx)
                .map_err(|_| partial_discard())?;
        }
        Ok(())
    }

    fn commit(
        &self,
        repo: &RepositorySummary,
        review: gittsu_core::CommitReview,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError> {
        let text = message.to_message_text()?;
        let mut commit = self.command("commit", &repo.path);
        commit.expected_review = Some(review);
        commit
            .args(["commit", "--quiet", "--cleanup=whitespace", "--file=-"])
            .stdin(text.into_bytes())
            .run(ctx)?;
        // A lookup failure cannot undo a successful commit. Never suggest repeating it.
        let short_id = self
            .command("commit", &repo.path)
            .args(["rev-parse", "--short", "HEAD"])
            .run(ctx)
            .ok()
            .map_or_default(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
        Ok(CommitOutcome { short_id })
    }

    fn create_branch(
        &self,
        repo: &RepositorySummary,
        name: &str,
        review: gittsu_core::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        validate_branch_name(name)?;
        let mut cmd = self.command("create branch", &repo.path);
        cmd.expected_review = Some(review);
        cmd.args(["switch", "--create", name]).run(ctx).map(drop)
    }

    fn switch_branch(
        &self,
        repo: &RepositorySummary,
        branch: &gittsu_core::BranchSummary,
        review: gittsu_core::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        let name = branch.switch_name();
        validate_branch_name(name)?;
        let mut cmd = self.command("switch branch", &repo.path);
        cmd.expected_review = Some(review);
        match branch.kind {
            gittsu_core::BranchKind::Local => cmd.args(["switch", "--no-guess", "--", name]),
            gittsu_core::BranchKind::Remote => {
                validate_branch_name(&branch.name)?;
                cmd.args([
                    "switch",
                    "--track",
                    "-c",
                    name,
                    "--",
                    &format!("refs/remotes/{}", branch.name),
                ])
            }
        }
        .run(ctx)
        .map(drop)
    }

    fn fetch(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError> {
        let remote = {
            let (gix_repo, _) = GixGitBackend::open_worktree_repo(&repo.path)?;
            Self::fetch_remote(&gix_repo, "fetch from")?
        };
        self.command("fetch", &repo.path)
            .args(["fetch", "--prune", "--progress", "--", &remote])
            .run(ctx)
            .map(drop)
    }

    fn pull(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError> {
        {
            let (gix_repo, _) = GixGitBackend::open_worktree_repo(&repo.path)?;
            if current_branch_name(&gix_repo)?.is_none() {
                return Err(detached_head("pull"));
            }
        }
        // Fast-forward only: a pull never creates merge commits or starts a rebase.
        self.command("pull", &repo.path)
            .args(["pull", "--ff-only", "--no-rebase", "--progress"])
            .run(ctx)
            .map(drop)
    }

    fn push(
        &self,
        repo: &RepositorySummary,
        expected: &gittsu_core::BranchInfo,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        let (git, _) = GixGitBackend::open_worktree_repo(&repo.path)?;
        let branch = crate::read_branch_info(&git)?;
        if branch != *expected {
            return Err(stale());
        }
        let local = branch.name().ok_or_else(|| detached_head("push"))?;
        let Some(target) = branch.push_target.as_ref() else {
            if git.remote_names().is_empty() {
                return Err(no_remote("push to"));
            }
            return Err(GitError::SyncRejected{reason:"Cannot verify a single push destination. Check the remote and push settings in Git.".into(),detail:String::new()});
        };
        validate_branch_name(local)?;
        validate_branch_name(&target.branch)?;
        let refspec = format!("refs/heads/{local}:refs/heads/{}", target.branch);
        let mut command =
            self.command("push", &repo.path)
                .args(["push", "--progress", "--no-follow-tags"]);
        if branch.upstream().is_none() {
            command = command.arg("--set-upstream");
        }
        command
            .args(["--", &target.remote, &refspec])
            .run(ctx)
            .map(drop)
    }

    fn clone_repository(
        &self,
        url: &str,
        destination: &Path,
        ctx: &OperationContext,
    ) -> Result<PathBuf, GitError> {
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        let url = url.trim();
        if url.is_empty() || url.starts_with('-') {
            return Err(GitError::InvalidInput {
                reason: "Enter the URL of the repository to clone.".to_owned(),
            });
        }
        let destination = std::path::absolute(destination).map_err(|_| stale())?;
        let existed = destination.try_exists().map_err(|_| stale())?;
        if existed
            && (destination.is_symlink()
                || !std::fs::read_dir(&destination)
                    .is_ok_and(|mut entries| entries.next().is_none()))
        {
            return Err(GitError::InvalidInput {
                reason: "Choose an empty local directory for this clone.".into(),
            });
        }
        let parent = destination.parent().ok_or_else(stale)?;
        std::fs::create_dir_all(parent).map_err(|_| GitError::InvalidInput {
            reason: "Cannot create the clone parent directory.".into(),
        })?;
        // Only this private sibling belongs to this operation. Never recursively
        // clean the requested path, even if it was empty at the first check.
        let staging = tempfile::Builder::new()
            .prefix(".gittsu-clone-")
            .tempdir_in(parent)
            .map_err(|_| GitError::InvalidInput {
                reason: "Cannot reserve a private clone directory.".into(),
            })?;
        let payload = staging.path().join("repository");
        self.command("clone", parent)
            .args(["clone", "--progress", "--", url])
            .arg(payload.as_os_str())
            .run(ctx)?;
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        publish_clone(&payload, &destination, existed)?;
        Ok(std::fs::canonicalize(&destination).unwrap_or(destination))
    }

    fn add_to_gitignore(
        &self,
        repo: &RepositorySummary,
        pattern: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        gittsu_core::validate_gitignore_pattern(pattern)?;
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        let gitignore = repo.path.join(".gitignore");
        let existing = match std::fs::read_to_string(&gitignore) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => {
                return Err(GitError::BackendFailure {
                    message: "Failed to read .gitignore.".to_owned(),
                    detail: err.to_string(),
                });
            }
        };
        let entry = pattern.trim();
        if existing.lines().any(|line| line.trim() == entry) {
            return Ok(());
        }
        let mut updated = existing;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(entry);
        updated.push('\n');
        std::fs::write(&gitignore, updated).map_err(|err| GitError::BackendFailure {
            message: "Failed to write .gitignore.".to_owned(),
            detail: err.to_string(),
        })
    }

    fn create_branch_at(
        &self,
        repo: &RepositorySummary,
        name: &str,
        start_point: &str,
        review: gittsu_core::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        validate_branch_name(name)?;
        gittsu_core::validate_commit_id(start_point)?;
        let mut cmd = self.command("create branch", &repo.path);
        cmd.expected_review = Some(review);
        cmd.args(["switch", "--create", name, start_point])
            .run(ctx)
            .map(drop)
    }

    fn amend_commit(
        &self,
        repo: &RepositorySummary,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError> {
        let text = message.to_message_text()?;
        self.command("amend commit", &repo.path)
            .args([
                "commit",
                "--amend",
                "--quiet",
                "--cleanup=whitespace",
                "--file=-",
            ])
            .stdin(text.into_bytes())
            .run(ctx)?;
        let short_id = self
            .command("amend commit", &repo.path)
            .args(["rev-parse", "--short", "HEAD"])
            .run(ctx)
            .ok()
            .map_or_default(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
        Ok(CommitOutcome { short_id })
    }

    fn revert_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        gittsu_core::validate_commit_id(commit_id)?;
        self.command("revert commit", &repo.path)
            .args(["revert", "--no-edit", commit_id])
            .run(ctx)
            .map(drop)
    }

    fn cherry_pick(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        gittsu_core::validate_commit_id(commit_id)?;
        self.command("cherry-pick", &repo.path)
            .args(["cherry-pick", commit_id])
            .run(ctx)
            .map(drop)
    }

    fn undo_last_commit(
        &self,
        repo: &RepositorySummary,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.command("undo commit", &repo.path)
            .args(["reset", "--soft", "HEAD~1"])
            .run(ctx)
            .map(drop)
    }

    fn create_tag(
        &self,
        repo: &RepositorySummary,
        name: &str,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        validate_branch_name(name)?;
        gittsu_core::validate_commit_id(commit_id)?;
        self.command("create tag", &repo.path)
            .args(["tag", "--", name, commit_id])
            .run(ctx)
            .map(drop)
    }

    fn checkout_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        gittsu_core::validate_commit_id(commit_id)?;
        self.command("checkout commit", &repo.path)
            .args(["switch", "--detach", commit_id])
            .run(ctx)
            .map(drop)
    }
}

fn detached_head(operation: &str) -> GitError {
    GitError::SyncRejected {
        reason: format!("HEAD is detached. Switch to a branch before you {operation}."),
        detail: String::new(),
    }
}

fn partial_discard() -> GitError {
    GitError::CommandFailed {
        operation: "discard",
        message: "Discard stopped. Some files may have changed. Review the refreshed list before retrying.".into(),
        detail: String::new(),
    }
}

fn publish_clone(payload: &Path, destination: &Path, existed: bool) -> Result<(), GitError> {
    if destination.try_exists().map_err(|_| stale())? != existed || destination.is_symlink() {
        return Err(stale());
    }
    // Windows rename requires an absent target. remove_dir fails atomically if any
    // file has arrived.
    if existed {
        std::fs::remove_dir(destination).map_err(|_| stale())?;
    }
    if std::fs::rename(payload, destination).is_err() {
        if existed {
            let _ = std::fs::create_dir(destination);
        }
        return Err(GitError::InvalidInput {
            reason: "Clone destination changed or is unavailable. Its contents were preserved."
                .into(),
        });
    }
    Ok(())
}

fn pathspec_input(paths: &[PathBuf]) -> Result<Vec<u8>, GitError> {
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(&git_path(path)?);
        input.push(0);
    }
    Ok(input)
}

fn path_batches(paths: &[PathBuf]) -> Vec<&[PathBuf]> {
    let mut batches = Vec::new();
    let mut start = 0;
    let mut chars = 0;
    for (index, path) in paths.iter().enumerate() {
        let len = path.as_os_str().len() + 3;
        if index > start && chars + len > MAX_ARGS_CHARS_PER_BATCH {
            batches.push(&paths[start..index]);
            start = index;
            chars = 0;
        }
        chars += len;
    }
    if start < paths.len() {
        batches.push(&paths[start..]);
    }
    batches
}

fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    /// `CREATE_NO_WINDOW`: GUI builds have no console, so Git must not open one.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gittsu_core::OperationProgress;

    #[test]
    fn clone_publication_refuses_late_files() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let destination = root.path().join("destination");
        let staged = root.path().join("staged");
        std::fs::create_dir(&destination)?;
        std::fs::create_dir(&staged)?;
        std::fs::write(destination.join("keep"), "kept")?;
        assert!(publish_clone(&staged, &destination, true).is_err());
        assert_eq!(std::fs::read(destination.join("keep"))?, b"kept");
        Ok(())
    }

    #[test]
    fn parses_git_version_strings() {
        assert_eq!(
            parse_git_version("git version 2.49.0.windows.1"),
            Some((2, 49))
        );
        assert_eq!(parse_git_version("git version 2.30.1"), Some((2, 30)));
        assert_eq!(
            parse_git_version("git version 2.39.3 (Apple Git-146)"),
            Some((2, 39))
        );
        assert_eq!(parse_git_version("not git"), None);
    }

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress_line("Receiving objects:  45% (450/1000), 1.20 MiB | 1.1 MiB/s"),
            Some(OperationProgress {
                phase: "Receiving objects".to_owned(),
                percent: Some(45),
            })
        );
        assert_eq!(
            parse_progress_line("remote: Counting objects: 100% (3/3), done."),
            Some(OperationProgress {
                phase: "Counting objects".to_owned(),
                percent: Some(100),
            })
        );
        assert_eq!(parse_progress_line("fatal: unable to access"), None);
        assert_eq!(parse_progress_line("To https://example.com/repo.git"), None);
    }

    #[test]
    fn classifies_common_failures() {
        assert!(matches!(
            classify_failure(
                "push",
                "fatal: unable to access 'https://x/': Could not resolve host: x"
            ),
            GitError::NetworkFailure { .. }
        ));
        assert!(matches!(
            classify_failure(
                "fetch",
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
            ),
            GitError::AuthenticationFailed { .. }
        ));
        assert!(matches!(
            classify_failure(
                "push",
                " ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs"
            ),
            GitError::SyncRejected { .. }
        ));
        assert!(matches!(
            classify_failure("pull", "fatal: Not possible to fast-forward, aborting."),
            GitError::SyncRejected { .. }
        ));
        assert!(matches!(
            classify_failure(
                "switch branch",
                "error: Your local changes to the following files would be overwritten by checkout:"
            ),
            GitError::LocalChangesConflict { .. }
        ));
        assert!(matches!(
            classify_failure("commit", "nothing to commit, working tree clean"),
            GitError::InvalidInput { .. }
        ));
        assert_eq!(
            classify_failure("commit", "hint: x\nerror: hook declined").user_message(),
            "Hook declined"
        );
    }

    #[test]
    fn path_batches_split_long_selections() {
        let paths: Vec<PathBuf> = (0..2000)
            .map(|i| PathBuf::from(format!("dir/file-{i}.txt")))
            .collect();
        let batches = path_batches(&paths);
        assert!(batches.len() > 1);
        assert_eq!(batches.iter().map(|b| b.len()).sum::<usize>(), paths.len());
        assert_eq!(path_batches(&[]).len(), 0);
    }
}
