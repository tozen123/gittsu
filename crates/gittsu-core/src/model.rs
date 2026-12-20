//! Pure domain models representing repositories, branches, file changes, commits, and diffs.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Stable identifier for a repository tracked by the application.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepositoryId(String);

impl RepositoryId {
    /// Creates a new repository identifier from a stable string key.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Keeps display spelling separate from native path identity.
    #[must_use]
    pub fn local(path: &Path) -> Self {
        match path.to_str() {
            Some(name) => Self(format!("local:{name}")),
            None => Self(format!("native:{:x?}", path.as_os_str().as_encoded_bytes())),
        }
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RepositoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lightweight repository metadata shown in the repository selector and toolbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySummary {
    /// Stable repository identifier.
    pub id: RepositoryId,
    /// Display name derived from the repository folder name.
    pub name: String,
    /// Canonical working-tree path on the local filesystem.
    pub path: PathBuf,
}

/// Current `HEAD` state of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchState {
    /// `HEAD` points to a checked-out local branch with commits.
    Named {
        /// Short branch name (for example `main` or `feat/unified-diff`).
        name: String,
        /// Optional upstream tracking branch name.
        upstream: Option<String>,
        /// Commits ahead of upstream when known.
        ahead: u32,
        /// Commits behind upstream when known.
        behind: u32,
    },
    /// `HEAD` points to a symbolic branch ref that has no commits yet.
    Unborn {
        /// Short name of the unborn branch (for example `main`).
        name: String,
    },
    /// `HEAD` is detached at a specific commit object ID.
    Detached {
        /// Abbreviated commit hash.
        short_oid: String,
    },
}

/// Single branch and configured remote the user can review before a push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    /// Remote name, never a URL.
    pub remote: String,
    /// Destination branch under refs/heads.
    pub branch: String,
    /// Local commits absent from the push destination when a push is offered and measured.
    pub outgoing: Option<u32>,
    /// Whether the push comparison is measured, unavailable or over the limit.
    pub tracking: Tracking,
    /// Opaque fingerprint of the effective push URL, local tip and push configuration.
    pub fingerprint: [u8; 32],
}

/// Accuracy of the locally known divergence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tracking {
    /// Counts are exact or there is no configured upstream.
    #[default]
    Known,
    /// The tracking ref is unavailable or traversal failed.
    Unknown,
    /// The walk reached its limit.
    Capped,
}

/// Branch and synchronization summary for the active repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    /// Structured `HEAD` state.
    pub state: BranchState,
    /// Resolved destination for an explicit single-branch push.
    pub push_target: Option<PushTarget>,
    /// Whether ahead/behind counts are usable.
    pub tracking: Tracking,
}

impl BranchInfo {
    /// Creates branch info for a named branch with commits.
    #[must_use]
    pub fn named(
        name: impl Into<String>,
        upstream: Option<String>,
        ahead: u32,
        behind: u32,
    ) -> Self {
        Self {
            tracking: Tracking::Known,
            push_target: None,
            state: BranchState::Named {
                name: name.into(),
                upstream,
                ahead,
                behind,
            },
        }
    }

    /// Creates branch info for an unborn branch (fresh repository with no commits).
    #[must_use]
    pub fn unborn(name: impl Into<String>) -> Self {
        Self {
            tracking: Tracking::Known,
            push_target: None,
            state: BranchState::Unborn { name: name.into() },
        }
    }

    /// Creates branch info for a detached `HEAD`.
    #[must_use]
    pub fn detached(short_oid: impl Into<String>) -> Self {
        Self {
            tracking: Tracking::Known,
            push_target: None,
            state: BranchState::Detached {
                short_oid: short_oid.into(),
            },
        }
    }

    /// Returns a concise display label for the toolbar and commit panel.
    #[must_use]
    pub fn display_name(&self) -> String {
        match &self.state {
            BranchState::Named { name, .. } => name.clone(),
            BranchState::Unborn { name } => format!("{name} (unborn)"),
            BranchState::Detached { short_oid } => format!("HEAD @ {short_oid}"),
        }
    }

    /// Returns a short remote synchronization status label.
    #[must_use]
    pub fn sync_label(&self) -> String {
        match self.tracking {
            Tracking::Unknown => return "Tracking status unknown".into(),
            Tracking::Capped => return "Divergence exceeds count limit".into(),
            Tracking::Known => {}
        }
        match &self.state {
            BranchState::Named {
                upstream: Some(_),
                ahead,
                behind,
                ..
            } => {
                if *ahead == 0 && *behind == 0 {
                    "Up to date".to_owned()
                } else {
                    format!("↑{ahead} ↓{behind}")
                }
            }
            BranchState::Named { upstream: None, .. } => "Local only".to_owned(),
            BranchState::Unborn { .. } => "No commits yet".to_owned(),
            BranchState::Detached { .. } => "Detached HEAD".to_owned(),
        }
    }

    /// Returns the checked-out branch name, or `None` for a detached `HEAD`.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match &self.state {
            BranchState::Named { name, .. } | BranchState::Unborn { name } => Some(name),
            BranchState::Detached { .. } => None,
        }
    }

    /// Returns the short upstream tracking name (`origin/main`), if one is configured.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        match &self.state {
            BranchState::Named {
                upstream: Some(upstream),
                ..
            } => Some(upstream),
            _ => None,
        }
    }

    /// Returns `true` when `HEAD` is detached.
    #[must_use]
    pub fn is_detached(&self) -> bool {
        matches!(self.state, BranchState::Detached { .. })
    }

    /// Returns `true` when `HEAD` points to an unborn branch.
    #[must_use]
    pub fn is_unborn(&self) -> bool {
        matches!(self.state, BranchState::Unborn { .. })
    }

    /// Returns the remote synchronization action the toolbar should offer for this branch.
    ///
    /// Mirrors the familiar desktop Git client flow: publish when nothing tracks the
    /// branch yet, pull when behind (pulling takes precedence when diverged), push when
    /// only ahead, and fetch otherwise.
    #[must_use]
    pub fn sync_action(&self) -> SyncAction {
        match &self.state {
            BranchState::Unborn { .. } => SyncAction::PublishRepository,
            BranchState::Detached { .. } => SyncAction::Unavailable,
            BranchState::Named { upstream: None, .. } if self.tracking == Tracking::Unknown => {
                SyncAction::Unavailable
            }
            BranchState::Named { upstream: None, .. } => SyncAction::PublishBranch,
            BranchState::Named {
                upstream: Some(upstream),
                ahead,
                behind,
                ..
            } => {
                let remote = upstream_remote_name(upstream);
                if self.tracking == Tracking::Unknown {
                    return SyncAction::Fetch { remote };
                }
                if *behind > 0 {
                    SyncAction::Pull {
                        remote,
                        behind: *behind,
                        ahead: *ahead,
                    }
                } else if let Some(target) = &self.push_target {
                    match (target.tracking, target.outgoing) {
                        (Tracking::Known, Some(0)) | (Tracking::Unknown, _) => {
                            SyncAction::Fetch { remote }
                        }
                        (Tracking::Known, None) => SyncAction::Unavailable,
                        _ => SyncAction::Push {
                            remote: target.remote.clone(),
                            ahead: target.outgoing,
                        },
                    }
                } else if *ahead > 0 {
                    SyncAction::Unavailable
                } else {
                    SyncAction::Fetch { remote }
                }
            }
        }
    }
}

/// Extracts the remote name from a short upstream tracking name such as `origin/main`.
///
/// Remote names containing `/` are ambiguous in short form; the first path segment is used.
fn upstream_remote_name(upstream: &str) -> String {
    upstream
        .split_once('/')
        .map_or(upstream, |(remote, _)| remote)
        .to_owned()
}

/// Remote synchronization action surfaced by the toolbar sync control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncAction {
    /// The repository has no commits yet, so there is nothing to publish or fetch.
    PublishRepository,
    /// The current branch has no upstream tracking branch.
    PublishBranch,
    /// The branch tracks `remote` and has no known local or remote-only commits.
    Fetch {
        /// Remote name (for example `origin`).
        remote: String,
    },
    /// The branch is behind its upstream (and possibly also ahead).
    Pull {
        /// Remote name (for example `origin`).
        remote: String,
        /// Commits on the upstream that are missing locally.
        behind: u32,
        /// Local commits missing on the upstream.
        ahead: u32,
    },
    /// The branch has local commits missing from the push destination.
    Push {
        /// Remote name (for example `origin`).
        remote: String,
        /// Exact count when within the traversal budget.
        ahead: Option<u32>,
    },
    /// Detached HEAD or unresolved remote configuration.
    Unavailable,
}

impl SyncAction {
    /// Returns the bold primary label (for example `Fetch origin`).
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::PublishRepository => "Publish repository".to_owned(),
            Self::PublishBranch => "Publish branch".to_owned(),
            Self::Fetch { remote } => format!("Fetch {remote}"),
            Self::Pull { remote, .. } => format!("Pull {remote}"),
            Self::Push { remote, .. } => format!("Push {remote}"),
            Self::Unavailable => "Sync unavailable".to_owned(),
        }
    }

    /// Returns the secondary caption explaining the action.
    #[must_use]
    pub fn description(&self) -> String {
        match self {
            Self::PublishRepository => "Commit first, then publish to a remote".to_owned(),
            Self::PublishBranch => "Publish this branch to a remote".to_owned(),
            Self::Fetch { .. } => "Check for remote changes".to_owned(),
            Self::Pull { behind, ahead, .. } => {
                if *ahead > 0 {
                    format!("{behind} behind · {ahead} ahead")
                } else {
                    format!("{} behind", count_label(*behind, "commit"))
                }
            }
            Self::Push {
                ahead: Some(ahead), ..
            } => format!("{} ahead", count_label(*ahead, "commit")),
            Self::Push { ahead: None, .. } => "Outgoing count exceeds limit".into(),
            Self::Unavailable => "Check branch and remote configuration".to_owned(),
        }
    }
}

fn count_label(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Individual Git status classification for a file in either the index or the working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileStatus {
    /// Newly added file.
    Added,
    /// Modified existing file.
    Modified,
    /// Removed file.
    Deleted,
    /// Renamed file.
    Renamed,
    /// Untracked working-tree file.
    Untracked,
    /// Unmerged / conflicted entry.
    Conflicted,
}

impl FileStatus {
    /// Returns a single-character accessible status badge code.
    #[must_use]
    pub const fn short_code(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }

    /// Returns a human-readable label for accessibility and tooltips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::Untracked => "Untracked",
            Self::Conflicted => "Conflicted",
        }
    }
}

/// Kind of line inside a unified diff hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffLineKind {
    /// Unchanged context line.
    Context,
    /// Newly added line (`+`).
    Added,
    /// Removed line (`-`).
    Removed,
}

/// Single rendered line inside a [`DiffHunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// Whether the line is context, added, or removed.
    pub kind: DiffLineKind,
    /// Line number in the old file version, if applicable.
    pub old_line: Option<u32>,
    /// Line number in the new file version, if applicable.
    pub new_line: Option<u32>,
    /// Line text without the leading `+` / `-` / ` ` diff sigil.
    pub content: String,
}

/// Unified diff hunk containing a header and immutable sequence of lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    /// Unified hunk header (for example `@@ -14,7 +14,11 @@ impl WorkspaceView`).
    pub header: String,
    /// Immutable lines within the hunk.
    pub lines: Arc<[DiffLine]>,
}

/// Diff representation attached to a changed file or commit preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDiff {
    /// Diff has not been computed yet and is loaded on demand when selected.
    Pending,
    /// Renderable unified text diff.
    Unified {
        /// Ordered diff hunks.
        hunks: Arc<[DiffHunk]>,
        /// Verification of bytes and index metadata for a mutable file diff.
        review: Option<[u8; 32]>,
        /// Total number of added lines across all hunks.
        additions: usize,
        /// Total number of removed lines across all hunks.
        deletions: usize,
    },
    /// Binary file that cannot be displayed as line-based text diff.
    Binary {
        /// Optional file size in bytes.
        size_bytes: Option<u64>,
    },
    /// File whose diff exceeds the display threshold.
    TooLarge {
        /// Observed size in bytes.
        size_bytes: u64,
        /// Configured display limit in bytes.
        limit_bytes: u64,
    },
    /// Honest unavailable state when diff computation cannot be performed.
    Unavailable {
        /// Clear explanation displayed to the user.
        reason: String,
    },
}

impl FileDiff {
    /// Builds a [`FileDiff::Unified`] value while deriving addition and deletion counts.
    #[must_use]
    pub fn unified(hunks: Arc<[DiffHunk]>) -> Self {
        let mut additions = 0usize;
        let mut deletions = 0usize;
        for hunk in hunks.iter() {
            for line in hunk.lines.iter() {
                match line.kind {
                    DiffLineKind::Added => additions += 1,
                    DiffLineKind::Removed => deletions += 1,
                    DiffLineKind::Context => {}
                }
            }
        }
        Self::Unified {
            review: None,
            hunks,
            additions,
            deletions,
        }
    }
}

/// Represents a changed path in a repository, preserving staged and unstaged status independently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Repository-relative path preserving original OS path identity.
    pub path: PathBuf,
    /// Previous repository-relative path when the entry represents a rename.
    pub previous_path: Option<PathBuf>,
    /// Status between `HEAD` and the staging index, if staged.
    pub staged: Option<FileStatus>,
    /// Status between the staging index and the working tree, if unstaged or untracked.
    pub unstaged: Option<FileStatus>,
    /// Diff payload or explicit placeholder state for this file.
    pub diff: FileDiff,
}

impl FileChange {
    /// Returns `true` when this file has staged changes in the index.
    #[must_use]
    pub const fn has_staged(&self) -> bool {
        self.staged.is_some()
    }

    /// Returns `true` when this file has unstaged or untracked changes in the working tree.
    #[must_use]
    pub const fn has_unstaged(&self) -> bool {
        self.unstaged.is_some()
    }

    /// Returns `true` when staged and unstaged modifications coexist on this file.
    #[must_use]
    pub const fn is_partially_staged(&self) -> bool {
        self.staged.is_some() && self.unstaged.is_some()
    }

    /// An unmerged index entry must be resolved explicitly.
    #[must_use]
    pub const fn is_conflicted(&self) -> bool {
        matches!(self.primary_status(), FileStatus::Conflicted)
    }

    /// Returns the most salient status for compact indicators (preferring conflicted, then unstaged, then staged).
    #[must_use]
    pub const fn primary_status(&self) -> FileStatus {
        if matches!(self.staged, Some(FileStatus::Conflicted))
            || matches!(self.unstaged, Some(FileStatus::Conflicted))
        {
            return FileStatus::Conflicted;
        }
        if let Some(status) = self.unstaged {
            return status;
        }
        if let Some(status) = self.staged {
            return status;
        }
        FileStatus::Modified
    }

    /// Returns the displayable basename of the file path.
    #[must_use]
    pub fn file_name_display(&self) -> String {
        self.path.file_name().map_or_else(
            || self.display_path(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Returns the displayable parent directory path using forward slashes, if any.
    #[must_use]
    pub fn parent_dir_display(&self) -> Option<String> {
        let parent = self.path.parent()?;
        if parent.as_os_str().is_empty() {
            return None;
        }
        Some(format_display_path(parent))
    }

    /// Returns the normalized display path (display only; never used as path identity).
    #[must_use]
    pub fn display_path(&self) -> String {
        format_display_path(&self.path)
    }

    /// Returns a human-readable summary of both staged and unstaged status.
    #[must_use]
    pub fn status_summary(&self) -> String {
        match (self.staged, self.unstaged) {
            (Some(s), Some(u)) => format!("Staged: {} · Unstaged: {}", s.label(), u.label()),
            (Some(s), None) => format!("Staged: {}", s.label()),
            (None, Some(u)) => format!("Unstaged: {}", u.label()),
            (None, None) => "Unchanged".to_owned(),
        }
    }
}

/// On-demand commit inspection payload containing touched paths and unified diff hunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetail {
    /// Full commit object identifier.
    pub commit_id: String,
    /// Paths touched by this commit relative to its first parent (or empty tree for root commits).
    pub changed_files: Arc<[PathBuf]>,
    /// Change kinds in the same order as the changed paths.
    pub statuses: Arc<[FileStatus]>,
    /// One diff per previewed path. The unpreviewed tail is omitted.
    pub previews: Arc<[FileDiff]>,
    /// Combined unified diff preview for the commit.
    pub diff: FileDiff,
}

impl CommitDetail {
    /// Select one file without accidentally displaying an adjacent file or the aggregate.
    #[must_use]
    pub fn file_preview(&self, index: usize) -> &FileDiff {
        static OMITTED: std::sync::LazyLock<FileDiff> = std::sync::LazyLock::new(|| {
            FileDiff::Unavailable {
            reason: "This file falls outside the commit preview limits (50 files, 8 MiB or 200,000 lines).".into(),
        }
        });
        if self.changed_files.len() <= 1 && self.previews.is_empty() {
            return &self.diff;
        }
        self.previews.get(index).unwrap_or(&OMITTED)
    }
}

/// Classification of a Git ref label attached to a commit in the History graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommitRefKind {
    /// Active `HEAD` branch (or detached `HEAD` marker).
    Head,
    /// Local branch under `refs/heads/*`.
    LocalBranch,
    /// Tag under `refs/tags/*`.
    Tag,
    /// Remote-tracking branch under `refs/remotes/*`.
    RemoteBranch,
}

/// Compact Git ref badge displayed on a commit row in the History graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitRef {
    /// Classification of the ref (used for badge styling and ordering).
    pub kind: CommitRefKind,
    /// Display name of the branch, tag, or `HEAD`.
    pub name: String,
}

/// Summary of a commit displayed in the History tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    /// Full commit object identifier.
    pub id: String,
    /// Abbreviated commit identifier (typically 7 characters).
    pub short_id: String,
    /// Ordered parent commit object identifiers (first-parent first, empty for root commits).
    pub parents: Arc<[String]>,
    /// Branch and tag refs pointing directly to this commit.
    pub refs: Arc<[CommitRef]>,
    /// First-line commit summary.
    pub summary: String,
    /// Optional extended commit description body.
    pub body: Option<String>,
    /// Author display name.
    pub author_name: String,
    /// Author email address.
    pub author_email: String,
    /// Formatted or relative timestamp string.
    pub timestamp_display: String,
    /// Paths touched by this commit.
    pub changed_files: Arc<[PathBuf]>,
    /// Diff preview associated with this commit.
    pub diff: FileDiff,
}

impl CommitSummary {
    /// Returns `true` when this commit has more than one parent.
    #[must_use]
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

/// Commit history state for a repository snapshot.
///
/// Separates available commit lists from honest unavailable states so mock history
/// is never mixed into real repository snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitHistory {
    /// Verified working-tree state is available while the first history read runs.
    Loading,
    /// Commit summaries are available to display.
    Available(Arc<[CommitSummary]>),
    /// Usable summaries with an explicit traversal or reference limitation.
    Partial {
        /// Summaries in child-before-parent order.
        commits: Arc<[CommitSummary]>,
        /// Explanation shown above the history viewport.
        reason: String,
    },
    /// Commit history is unavailable for this repository or backend.
    Unavailable {
        /// Explanation shown in the History tab.
        reason: String,
    },
}

impl CommitHistory {
    /// Returns the slice of commits when available, or an empty slice otherwise.
    #[must_use]
    pub fn commits(&self) -> &[CommitSummary] {
        match self {
            Self::Available(commits) | Self::Partial { commits, .. } => commits,
            Self::Loading | Self::Unavailable { .. } => &[],
        }
    }
}

/// Digest of the canonical worktree, HEAD identity and semantic index entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitReview(pub [u8; 32]);

/// Immutable point-in-time snapshot of a repository produced by a [`crate::GitBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySnapshot {
    /// Evidence captured alongside status. Missing evidence disables commit.
    pub commit_review: Option<CommitReview>,
    /// Identifying repository metadata.
    pub summary: RepositorySummary,
    /// Current branch / `HEAD` state.
    pub branch: BranchInfo,
    /// Changed files in the staging index and working tree.
    pub changes: Arc<[FileChange]>,
    /// Commit history or explicit unavailable notice.
    pub history: CommitHistory,
}

impl RepositorySnapshot {
    /// Returns `true` when there are no staged, unstaged, or untracked file changes.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.changes.is_empty()
    }

    /// Returns the total number of changed files.
    #[must_use]
    pub fn changed_file_count(&self) -> usize {
        self.changes.len()
    }
}

/// Formats a path with forward slashes for consistent UI presentation, stripping Windows
/// verbatim prefixes (`\\?\` and `\\?\UNC\`) that `std::fs::canonicalize` adds.
///
/// This function is strictly for display strings; path identity must always use [`Path`] / [`PathBuf`].
#[must_use]
pub fn format_display_path(path: &Path) -> String {
    let Some(text) = path.to_str() else {
        return path
            .as_os_str()
            .as_encoded_bytes()
            .escape_ascii()
            .to_string();
    };
    let normalized = text.replace('\\', "/");
    if let Some(unc) = normalized
        .strip_prefix("//?/UNC/")
        .or_else(|| normalized.strip_prefix("//?/unc/"))
    {
        format!("//{unc}")
    } else if let Some(stripped) = normalized.strip_prefix("//?/") {
        stripped.to_owned()
    } else {
        normalized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_action_follows_publish_fetch_pull_push_flow() {
        assert_eq!(
            BranchInfo::unborn("main").sync_action(),
            SyncAction::PublishRepository
        );
        assert_eq!(
            BranchInfo::detached("abc1234").sync_action(),
            SyncAction::Unavailable
        );
        assert_eq!(
            BranchInfo::named("main", None, 0, 0).sync_action(),
            SyncAction::PublishBranch
        );

        let fetch = BranchInfo::named("main", Some("origin/main".to_owned()), 0, 0).sync_action();
        assert_eq!(
            fetch,
            SyncAction::Fetch {
                remote: "origin".to_owned()
            }
        );
        assert_eq!(fetch.title(), "Fetch origin");

        let mut branch = BranchInfo::named("main", Some("upstream/main".to_owned()), 1, 0);
        assert_eq!(branch.sync_action(), SyncAction::Unavailable);
        branch.push_target = Some(PushTarget {
            remote: "upstream".to_owned(),
            branch: "main".to_owned(),
            outgoing: Some(1),
            tracking: Tracking::Known,
            fingerprint: [0; 32],
        });
        let push = branch.sync_action();
        assert_eq!(push.title(), "Push upstream");
        assert_eq!(push.description(), "1 commit ahead");

        // Pulling takes precedence when the branch has diverged.
        let pull = BranchInfo::named("main", Some("origin/main".to_owned()), 2, 3).sync_action();
        assert_eq!(
            pull,
            SyncAction::Pull {
                remote: "origin".to_owned(),
                behind: 3,
                ahead: 2,
            }
        );
        assert_eq!(pull.title(), "Pull origin");
        assert_eq!(pull.description(), "3 behind · 2 ahead");

        let behind_only =
            BranchInfo::named("main", Some("origin/main".to_owned()), 0, 4).sync_action();
        assert_eq!(behind_only.description(), "4 commits behind");
    }

    #[test]
    fn upstream_remote_name_uses_first_segment_or_whole_name() {
        assert_eq!(upstream_remote_name("origin/feat/x"), "origin");
        assert_eq!(upstream_remote_name("origin"), "origin");
    }

    #[test]
    fn format_display_path_strips_windows_verbatim_prefixes() {
        assert_eq!(
            format_display_path(Path::new(r"\\?\C:\Users\dev\gittsu")),
            "C:/Users/dev/gittsu"
        );
        assert_eq!(
            format_display_path(Path::new(r"\\?\UNC\server\share\repo")),
            "//server/share/repo"
        );
        assert_eq!(
            format_display_path(Path::new(r"src\workspace\toolbar.rs")),
            "src/workspace/toolbar.rs"
        );
    }
}
