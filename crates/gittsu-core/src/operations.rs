//! Repository-mutating Git operations: staging, committing, branches, and remote sync.
//!
//! Kept separate from the read-only [`crate::GitBackend`] contract (interface
//! segregation): inspection works without any write capability, and the composition
//! root injects a [`GitOperations`] implementation only when one is available (for
//! example when the system `git` executable was found).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{FileChange, GitError, RepositorySummary};

/// Which side of a file's changes a diff (or hunk action) refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DiffSide {
    /// Working tree compared with the staging index (what `git add` would stage).
    #[default]
    Unstaged,
    /// Staging index compared with `HEAD` (what the next commit will contain).
    Staged,
}

impl DiffSide {
    /// Short label for side toggles (`Unstaged` / `Staged`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unstaged => "Unstaged",
            Self::Staged => "Staged",
        }
    }
}

impl FileChange {
    /// Returns the side the diff viewer shows first: unstaged work when there is any,
    /// otherwise the staged changes.
    #[must_use]
    pub const fn default_diff_side(&self) -> DiffSide {
        if self.has_unstaged() {
            DiffSide::Unstaged
        } else {
            DiffSide::Staged
        }
    }

    /// Returns `true` when `side` has changes for this file.
    #[must_use]
    pub const fn has_side(&self, side: DiffSide) -> bool {
        match side {
            DiffSide::Unstaged => self.has_unstaged(),
            DiffSide::Staged => self.has_staged(),
        }
    }
}

/// Identifies one displayed hunk to stage (unstaged side) or unstage (staged side).
///
/// The position and header locate the group. The review digest binds its exact contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkSelection {
    /// Repository-relative path of the file.
    pub path: PathBuf,
    /// [`DiffSide::Unstaged`] stages the hunk; [`DiffSide::Staged`] unstages it.
    pub side: DiffSide,
    /// Zero-based index of the hunk within the file diff.
    pub hunk_index: usize,
    /// Exact hunk header (`@@ -a,b +c,d @@`) shown to the user.
    pub expected_header: String,
    /// Digest computed by the read backend for the displayed file and index entry.
    pub review: [u8; 32],
}

/// A commit message split into the summary line and an optional description body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitMessage {
    /// First line of the commit message.
    pub summary: String,
    /// Optional extended description (may span several lines).
    pub description: String,
}

impl CommitMessage {
    /// Creates a commit message from its summary and description.
    #[must_use]
    pub fn new(summary: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            description: description.into(),
        }
    }

    /// Returns `true` when the summary contains visible text.
    #[must_use]
    pub fn has_summary(&self) -> bool {
        !self.summary.trim().is_empty()
    }

    /// Renders the full message text: summary, a blank line, then the description.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] when the summary is empty or spans several lines.
    pub fn to_message_text(&self) -> Result<String, GitError> {
        let summary = self.summary.trim();
        if summary.is_empty() {
            return Err(GitError::InvalidInput {
                reason: "Enter a commit summary.".to_owned(),
            });
        }
        if summary.contains('\n') {
            return Err(GitError::InvalidInput {
                reason: "The commit summary must be a single line.".to_owned(),
            });
        }
        let description = self.description.trim_end();
        if description.trim().is_empty() {
            Ok(format!("{summary}\n"))
        } else {
            Ok(format!("{summary}\n\n{description}\n"))
        }
    }
}

/// Result of a successful commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitOutcome {
    /// Abbreviated identifier of the new commit.
    pub short_id: String,
}

/// Whether a branch lives locally or only as a remote-tracking ref.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BranchKind {
    /// `refs/heads/*`.
    Local,
    /// `refs/remotes/*` without a local branch of the same name.
    Remote,
}

/// A branch entry for the branch selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchSummary {
    /// Short name (`main`, or `origin/feature` for remote branches).
    pub name: String,
    /// Local or remote-tracking.
    pub kind: BranchKind,
    /// `true` for the checked-out branch.
    pub is_current: bool,
    /// Upstream tracking branch of a local branch, if configured.
    pub upstream: Option<String>,
}

impl BranchSummary {
    /// Local name for display and filtering. Switching requires the full branch and kind.
    #[must_use]
    pub fn switch_name(&self) -> &str {
        match self.kind {
            BranchKind::Local => &self.name,
            BranchKind::Remote => self
                .name
                .split_once('/')
                .map_or(self.name.as_str(), |(_, rest)| rest),
        }
    }
}

/// Validates a new branch name against Git's `check-ref-format --branch` rules.
///
/// # Errors
///
/// Returns [`GitError::InvalidInput`] describing the first rule the name breaks.
pub fn validate_branch_name(name: &str) -> Result<(), GitError> {
    let invalid = |reason: &str| {
        Err(GitError::InvalidInput {
            reason: reason.to_owned(),
        })
    };
    if name.trim().is_empty() {
        return invalid("Enter a branch name.");
    }
    if name == "@" || name == "HEAD" {
        return invalid("This name is reserved by Git.");
    }
    if name.starts_with('-') {
        return invalid("Branch names cannot start with '-'.");
    }
    if name.starts_with('/') || name.ends_with('/') || name.contains("//") {
        return invalid("Branch names cannot start or end with '/' or contain '//'.");
    }
    if name.ends_with('.') || name.contains("..") || name.to_ascii_lowercase().ends_with(".lock") {
        return invalid("Branch names cannot end with '.' or '.lock', or contain '..'.");
    }
    if name.contains("@{") {
        return invalid("Branch names cannot contain '@{'.");
    }
    if name.split('/').any(|part| part.starts_with('.')) {
        return invalid("No part of a branch name can start with '.'.");
    }
    if name
        .chars()
        .any(|c| c.is_control() || c == ' ' || "~^:?*[\\".contains(c))
    {
        return invalid("Branch names cannot contain spaces or any of ~ ^ : ? * [ \\.");
    }
    Ok(())
}

/// Validates a Git commit SHA (7..=64 hex characters).
///
/// # Errors
///
/// Returns [`GitError::InvalidInput`] when `id` is not a valid hexadecimal object ID.
pub fn validate_commit_id(id: &str) -> Result<(), GitError> {
    if !(7..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(GitError::InvalidInput {
            reason: "Invalid commit identifier.".to_owned(),
        });
    }
    Ok(())
}

/// Validates a single-line `.gitignore` pattern.
///
/// # Errors
///
/// Returns [`GitError::InvalidInput`] when `pattern` is empty or contains line breaks.
pub fn validate_gitignore_pattern(pattern: &str) -> Result<(), GitError> {
    if pattern.trim().is_empty() || pattern.contains(['\r', '\n', '\0']) {
        return Err(GitError::InvalidInput {
            reason: "Enter a single-line .gitignore pattern.".to_owned(),
        });
    }
    Ok(())
}

/// Derives the folder name `git clone` would create for `url`
/// (`https://host/owner/repo.git` → `repo`).
#[must_use]
pub fn clone_directory_name(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', '\\', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_owned())
}

/// Cooperative cancellation flag shared between the UI and a running operation.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    /// Creates a token that is not cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation. Running operations stop at their next check.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Returns `true` once [`Self::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A progress update from a long-running operation (fetch, pull, push, clone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationProgress {
    /// Current phase (for example `Receiving objects`).
    pub phase: String,
    /// Completion of the current phase, when Git reports one.
    pub percent: Option<u8>,
}

impl fmt::Display for OperationProgress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.percent {
            Some(percent) => write!(f, "{} {percent}%", self.phase),
            None => f.write_str(&self.phase),
        }
    }
}

/// Callback receiving progress updates on the worker thread.
pub type ProgressSink = Arc<dyn Fn(OperationProgress) + Send + Sync>;

/// Cancellation and progress plumbing passed to long-running operations.
#[derive(Clone)]
pub struct OperationContext {
    /// Cancellation flag checked while the operation runs.
    pub cancel: CancellationToken,
    /// Receives progress updates.
    pub progress: ProgressSink,
}

impl OperationContext {
    /// Creates a context with `cancel` and a progress callback.
    #[must_use]
    pub fn new(cancel: CancellationToken, progress: ProgressSink) -> Self {
        Self { cancel, progress }
    }

    /// Creates a context that ignores progress and is never cancelled.
    #[must_use]
    pub fn detached() -> Self {
        Self::new(CancellationToken::new(), Arc::new(|_| {}))
    }
}

impl fmt::Debug for OperationContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationContext")
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}

/// Object-safe, thread-safe contract for operations that change a repository.
///
/// Every method blocks and must run on a background thread. Implementations must
/// never report a failure as success, and must leave the repository untouched when
/// they return an error before starting the underlying Git command.
pub trait GitOperations: Send + Sync {
    /// Open one reviewed conflict in a user-selected IDE.
    ///
    /// # Errors
    /// Fails for stale conflicts, unsafe paths or launch errors.
    fn open_conflict(
        &self,
        repo: &RepositorySummary,
        path: &Path,
        review: crate::CommitReview,
        editor: &Path,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Stage one saved text resolution without modifying the working tree.
    ///
    /// # Errors
    /// Fails for stale, unsupported or unresolved content and index errors.
    fn resolve_conflict(
        &self,
        repo: &RepositorySummary,
        path: &Path,
        review: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Stages the working-tree state of `paths` (additions, edits, and deletions).
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] when Git rejects the request.
    fn stage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Removes `paths` from the staging index, keeping working-tree content.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] when Git rejects the request.
    fn unstage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Stages (unstaged side) or unstages (staged side) a single hunk.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::StaleContent`] when the file changed since the hunk was shown,
    /// or another typed [`GitError`] when the index cannot be updated.
    fn apply_hunk(
        &self,
        repo: &RepositorySummary,
        hunk: &HunkSelection,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Fingerprints the paths, raw worktree content and index before showing confirmation.
    ///
    /// # Errors
    /// Returns an error if the requested changes cannot be safely reviewed.
    fn review_discard(
        &self,
        repo: &RepositorySummary,
        changes: &[FileChange],
    ) -> Result<[u8; 32], GitError>;

    /// Discards working-tree changes of `changes`: tracked files are restored from the
    /// index (staged changes are kept), untracked files are deleted.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] when Git rejects the request.
    fn discard_changes(
        &self,
        repo: &RepositorySummary,
        changes: &[FileChange],
        review: [u8; 32],
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Commits with `message` only if HEAD and staged entries still match the snapshot review.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an empty summary, or a typed [`GitError`]
    /// when there is nothing to commit or a hook rejects the commit.
    fn commit(
        &self,
        repo: &RepositorySummary,
        review: crate::CommitReview,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError>;

    /// Creates branch `name` at `HEAD` and switches to it.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an invalid or existing name.
    fn create_branch(
        &self,
        repo: &RepositorySummary,
        name: &str,
        review: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Switches to `branch`, carrying uncommitted changes only when that is safe.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::LocalChangesConflict`] when uncommitted changes would be
    /// overwritten, or another typed [`GitError`].
    fn switch_branch(
        &self,
        repo: &RepositorySummary,
        branch: &BranchSummary,
        review: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Fetches from the current branch's remote (or `origin`) and prunes deleted branches.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::AuthenticationFailed`], [`GitError::NetworkFailure`],
    /// [`GitError::OperationCancelled`], or another typed [`GitError`].
    fn fetch(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError>;

    /// Fast-forwards the current branch to its upstream. Never creates merge commits.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::SyncRejected`] when the branch has diverged, plus the errors of
    /// [`Self::fetch`].
    fn pull(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError>;

    /// Pushes the current branch, setting its upstream on the first push (publish).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::SyncRejected`] when the remote has new commits or no remote is
    /// configured, plus the errors of [`Self::fetch`].
    fn push(
        &self,
        repo: &RepositorySummary,
        expected: &crate::BranchInfo,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Clones `url` into the new directory `destination`, returning the working-tree path.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] when `destination` already exists and is not
    /// empty, plus the errors of [`Self::fetch`]. Failure cleanup is confined to the
    /// private clone area. Independent destination files are preserved.
    fn clone_repository(
        &self,
        url: &str,
        destination: &Path,
        ctx: &OperationContext,
    ) -> Result<PathBuf, GitError>;

    /// Appends `pattern` to the repository's `.gitignore` file, creating it if needed.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an invalid pattern or [`GitError::BackendFailure`]
    /// if `.gitignore` cannot be updated.
    fn add_to_gitignore(
        &self,
        repo: &RepositorySummary,
        pattern: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Creates branch `name` pointing at commit `start_point` and switches to it.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an invalid branch name or commit ID.
    fn create_branch_at(
        &self,
        repo: &RepositorySummary,
        name: &str,
        start_point: &str,
        review: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Amends the current `HEAD` commit with `message` (and any currently staged changes).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an empty summary or a typed [`GitError`]
    /// when Git rejects the amend.
    fn amend_commit(
        &self,
        repo: &RepositorySummary,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError>;

    /// Creates a new commit that reverts the changes introduced by `commit_id`.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if the revert conflicts or fails.
    fn revert_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Applies the changes introduced by `commit_id` onto the current branch.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if the cherry-pick conflicts or fails.
    fn cherry_pick(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Soft-resets `HEAD` to `HEAD~1`, keeping the undone commit's changes staged.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if `HEAD` has no parent or reset fails.
    fn undo_last_commit(
        &self,
        repo: &RepositorySummary,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Creates a lightweight tag `name` at `commit_id`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidInput`] for an invalid tag name or commit ID.
    fn create_tag(
        &self,
        repo: &RepositorySummary,
        name: &str,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;

    /// Checks out `commit_id` in detached `HEAD` state.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::LocalChangesConflict`] or another typed [`GitError`].
    fn checkout_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_message_requires_single_line_summary_and_joins_description() {
        assert!(CommitMessage::new("  ", "body").to_message_text().is_err());
        assert!(CommitMessage::new("a\nb", "").to_message_text().is_err());
        assert_eq!(
            CommitMessage::new(" Fix bug ", "").to_message_text().ok(),
            Some("Fix bug\n".to_owned())
        );
        assert_eq!(
            CommitMessage::new("Fix bug", "Line one\nLine two\n\n")
                .to_message_text()
                .ok(),
            Some("Fix bug\n\nLine one\nLine two\n".to_owned())
        );
    }

    #[test]
    fn branch_names_follow_git_ref_rules() {
        for ok in ["main", "feat/login", "release-1.2", "user/x_y"] {
            assert!(validate_branch_name(ok).is_ok(), "{ok} should be valid");
        }
        for bad in [
            "",
            " ",
            "-x",
            "/a",
            "a/",
            "a//b",
            "a..b",
            "a.",
            "a.lock",
            "a b",
            "a~1",
            "a^",
            "a:b",
            "a?",
            "a*",
            "a[",
            "a\\b",
            "@",
            "HEAD",
            "a@{1}",
            "x/.hidden",
        ] {
            assert!(
                validate_branch_name(bad).is_err(),
                "{bad:?} should be invalid"
            );
        }
    }

    #[test]
    fn clone_directory_name_strips_git_suffix_and_handles_scp_urls() {
        assert_eq!(
            clone_directory_name("https://github.com/owner/repo.git").as_deref(),
            Some("repo")
        );
        assert_eq!(
            clone_directory_name("git@github.com:owner/tool").as_deref(),
            Some("tool")
        );
        assert_eq!(
            clone_directory_name("https://host/repo/").as_deref(),
            Some("repo")
        );
        assert_eq!(clone_directory_name("   "), None);
    }

    #[test]
    fn remote_branches_switch_by_short_name_and_tokens_cancel() {
        let remote = BranchSummary {
            name: "origin/feature/x".to_owned(),
            kind: BranchKind::Remote,
            is_current: false,
            upstream: None,
        };
        assert_eq!(remote.switch_name(), "feature/x");

        let token = CancellationToken::new();
        let clone = token.clone();
        assert!(!token.is_cancelled());
        clone.cancel();
        assert!(token.is_cancelled());

        let progress = OperationProgress {
            phase: "Receiving objects".to_owned(),
            percent: Some(42),
        };
        assert_eq!(progress.to_string(), "Receiving objects 42%");
    }
}
