//! Read-only Git backend contract for repository inspection, diffs, and commit history.

use std::path::Path;
use std::sync::Arc;

/// Current step of a read-only repository load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadPhase {
    /// Awaiting the worker or discovering a checkout.
    #[default]
    Opening,
    /// Subscribing to local filesystem notifications.
    Watching,
    /// Reading the staged entries.
    Index,
    /// Resolving HEAD and tracking information.
    Branch,
    /// Comparing the index and working copy.
    Status,
    /// Revalidating the reviewed index and branch.
    Verifying,
    /// Reading recent commits and references.
    History,
}

/// A coalesced invalidation hint stamped when the last event arrived, before debouncing.
#[derive(Debug, PartialEq, Eq)]
pub struct ChangeHint {
    /// Last event before debounce.
    pub at: std::time::Instant,
    /// Complete repository-relative worktree paths, or None for metadata and uncertain events.
    pub paths: Option<Vec<std::path::PathBuf>>,
}

impl From<std::time::Instant> for ChangeHint {
    fn from(at: std::time::Instant) -> Self {
        Self { at, paths: None }
    }
}

/// A nonblocking consumer of repository invalidations.
pub type ChangeSignal = Arc<dyn Fn(ChangeHint) + Send + Sync>;

/// Keep this subscription alive to receive notifications. Dropping it must be nonblocking.
pub type RepositoryWatch = Box<dyn Send>;

use crate::{
    BranchSummary, CommitDetail, DiffSide, FileChange, FileDiff, GitError, RemoteInfo,
    RepositorySnapshot, RepositorySummary,
};

/// Object-safe, thread-safe contract for read-only repository inspection.
///
/// Implementations must execute safely on background worker threads and must never
/// mutate the repository's working tree, staging index, references, or configuration.
pub trait GitBackend: Send + Sync {
    /// Subscribes to local changes before the initial snapshot on a worker thread.
    /// Return None for a backend without live data. Release the callback if monitoring stops.
    ///
    /// # Errors
    /// Returns an error if native monitoring cannot be established.
    fn watch_repository(
        &self,
        _summary: &RepositorySummary,
        _changed: ChangeSignal,
    ) -> Result<Option<RepositoryWatch>, GitError> {
        Ok(None)
    }

    /// Discovers and validates a Git repository containing `path`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::RepositoryNotFound`] when no repository exists at or above `path`,
    /// [`GitError::InvalidRepository`] when repository metadata is unreadable,
    /// [`GitError::UnsupportedRepository`] for unsupported repository layouts (such as bare repositories),
    /// or [`GitError::PermissionDenied`] on filesystem permission failures.
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError>;

    /// Loads a read-only point-in-time [`RepositorySnapshot`] for `summary`.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if the repository can no longer be opened or inspected.
    /// Implementations must never report a failed inspection as a clean repository.
    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError>;

    /// Report progress and optionally expose verified status while history loads.
    /// The early snapshot must share the final changes and carry loading history.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::load_snapshot`].
    fn load_snapshot_with_progress(
        &self,
        summary: &RepositorySummary,
        _report: &dyn Fn(LoadPhase, Option<&RepositorySnapshot>),
    ) -> Result<RepositorySnapshot, GitError> {
        self.load_snapshot(summary)
    }

    /// Computes a read-only [`FileDiff`] for one side of a single changed file in `summary`:
    /// [`DiffSide::Unstaged`] compares the index with the working tree (after Git's clean
    /// filters, so line-ending conversion is not shown as a change), and
    /// [`DiffSide::Staged`] compares `HEAD` with the index.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if the repository or referenced file/object cannot be read.
    fn load_file_diff(
        &self,
        summary: &RepositorySummary,
        change: &FileChange,
        side: DiffSide,
    ) -> Result<FileDiff, GitError>;

    /// Lists local branches and remote-tracking branches without a local counterpart.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if references cannot be read.
    fn load_branches(&self, summary: &RepositorySummary) -> Result<Vec<BranchSummary>, GitError>;

    /// Lists configured remotes with their fetch URLs. Reads configuration only and never
    /// contacts a remote. URLs can carry credentials, so callers must not log them.
    ///
    /// # Errors
    ///
    /// Returns a typed [`GitError`] if the repository configuration cannot be read.
    fn load_remotes(&self, _summary: &RepositorySummary) -> Result<Vec<RemoteInfo>, GitError> {
        Ok(Vec::new())
    }

    /// Loads changed file paths and unified diff hunks for a specific commit in `summary`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::ObjectNotFound`] if `commit_id` cannot be resolved, or another
    /// typed [`GitError`] on backend failure.
    fn load_commit_detail(
        &self,
        summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError>;
}
