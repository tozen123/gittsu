//! Deterministic in-memory [`GitBackend`] and [`GitOperations`] strictly for unit and
//! headless UI tests.
//!
//! Compiled only when `cfg(test)` or the `test-support` feature is enabled.

mod forge;

pub use forge::{ForgeCall, MemoryCredentialStore, MockForgeClient};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::{
    BranchInfo, BranchKind, BranchSummary, CommitDetail, CommitHistory, CommitMessage,
    CommitOutcome, CommitRef, CommitRefKind, CommitSummary, DiffHunk, DiffLine, DiffLineKind,
    DiffSide, FileChange, FileDiff, FileStatus, GitBackend, GitError, GitOperations, HunkSelection,
    OperationContext, OperationProgress, RemoteInfo, RepositoryId, RepositorySnapshot,
    RepositorySummary,
};

/// Deterministic in-memory implementation of [`GitBackend`] for automated tests.
#[derive(Debug, Clone)]
pub struct MockGitBackend {
    repositories: Vec<RepositorySummary>,
    snapshots: HashMap<RepositoryId, Result<RepositorySnapshot, GitError>>,
    branches: HashMap<RepositoryId, Vec<BranchSummary>>,
    remotes: HashMap<RepositoryId, Vec<RemoteInfo>>,
}

impl MockGitBackend {
    /// Creates a deterministic test fixture set containing an active repo, a clean repo,
    /// and a failing repo.
    #[must_use]
    pub fn standard() -> Self {
        let mut backend = Self {
            repositories: Vec::new(),
            snapshots: HashMap::new(),
            branches: HashMap::new(),
            remotes: HashMap::new(),
        };

        backend.insert_snapshot(build_active_fixture());
        backend.insert_snapshot(build_clean_fixture());

        let broken_summary = RepositorySummary {
            id: RepositoryId::new("test:broken"),
            name: "broken-repo".to_owned(),
            path: PathBuf::from("/test/broken-repo"),
        };
        backend.repositories.push(broken_summary.clone());
        backend.snapshots.insert(
            broken_summary.id,
            Err(GitError::InvalidRepository {
                path: broken_summary.path,
                detail: "simulated corrupt HEAD reference".to_owned(),
            }),
        );

        backend
    }

    /// Inserts or replaces a repository snapshot in this mock backend.
    pub fn insert_snapshot(&mut self, snapshot: RepositorySnapshot) {
        let summary = snapshot.summary.clone();
        if !self.repositories.iter().any(|repo| repo.id == summary.id) {
            self.repositories.push(summary.clone());
        }
        self.snapshots.insert(summary.id, Ok(snapshot));
    }

    /// Sets the branch list returned for `repo` by [`GitBackend::load_branches`].
    pub fn set_branches(&mut self, repo: &RepositoryId, branches: Vec<BranchSummary>) {
        self.branches.insert(repo.clone(), branches);
    }

    /// Sets the remotes returned for `repo` by [`GitBackend::load_remotes`].
    pub fn set_remotes(&mut self, repo: &RepositoryId, remotes: Vec<RemoteInfo>) {
        self.remotes.insert(repo.clone(), remotes);
    }

    /// Returns the ordered list of available test repositories.
    #[must_use]
    pub fn repositories(&self) -> &[RepositorySummary] {
        &self.repositories
    }
}

impl GitBackend for MockGitBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        self.repositories
            .iter()
            .find(|repo| repo.path.as_path() == path)
            .cloned()
            .ok_or_else(|| GitError::RepositoryNotFound {
                path: path.to_path_buf(),
            })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        self.snapshots.get(&summary.id).cloned().unwrap_or_else(|| {
            Err(GitError::RepositoryNotFound {
                path: summary.path.clone(),
            })
        })
    }

    fn load_file_diff(
        &self,
        summary: &RepositorySummary,
        change: &FileChange,
        side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        let snapshot = self.load_snapshot(summary)?;
        let entry = snapshot
            .changes
            .iter()
            .find(|entry| entry.path == change.path)
            .ok_or_else(|| GitError::ObjectNotFound {
                reference: change.display_path(),
            })?;
        if entry.has_side(side) {
            Ok(entry.diff.clone())
        } else {
            Ok(FileDiff::unified(Arc::from(Vec::new())))
        }
    }

    fn load_remotes(&self, summary: &RepositorySummary) -> Result<Vec<RemoteInfo>, GitError> {
        self.load_snapshot(summary)?;
        Ok(self.remotes.get(&summary.id).cloned().unwrap_or_default())
    }

    fn load_branches(&self, summary: &RepositorySummary) -> Result<Vec<BranchSummary>, GitError> {
        let snapshot = self.load_snapshot(summary)?;
        if let Some(branches) = self.branches.get(&summary.id) {
            return Ok(branches.clone());
        }
        let current = snapshot.branch.name().map(str::to_owned);
        Ok(current
            .into_iter()
            .map(|name| BranchSummary {
                name,
                kind: BranchKind::Local,
                is_current: true,
                upstream: snapshot.branch.upstream().map(str::to_owned),
            })
            .collect())
    }

    fn load_commit_detail(
        &self,
        summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        let snapshot = self.load_snapshot(summary)?;
        snapshot
            .history
            .commits()
            .iter()
            .find(|commit| commit.id == commit_id)
            .map(|commit| CommitDetail {
                statuses: Arc::from([]),
                previews: Arc::from([]),
                commit_id: commit.id.clone(),
                changed_files: Arc::clone(&commit.changed_files),
                diff: commit.diff.clone(),
            })
            .ok_or_else(|| GitError::ObjectNotFound {
                reference: commit_id.to_owned(),
            })
    }
}

fn line(
    kind: DiffLineKind,
    old_line: Option<u32>,
    new_line: Option<u32>,
    content: &str,
) -> DiffLine {
    DiffLine {
        kind,
        old_line,
        new_line,
        content: content.to_owned(),
    }
}

fn build_active_fixture() -> RepositorySnapshot {
    let summary = RepositorySummary {
        id: RepositoryId::new("test:active"),
        name: "active-repo".to_owned(),
        path: PathBuf::from("/test/active-repo"),
    };

    let mut sample_diff = FileDiff::unified(Arc::from(vec![DiffHunk {
        header: "@@ -1,3 +1,4 @@".to_owned(),
        lines: Arc::from(vec![
            line(DiffLineKind::Context, Some(1), Some(1), "fn main() {"),
            line(DiffLineKind::Removed, Some(2), None, "    let x = 1;"),
            line(DiffLineKind::Added, None, Some(2), "    let x = 2;"),
            line(DiffLineKind::Context, Some(3), Some(3), "}"),
        ]),
    }]));

    if let FileDiff::Unified { review, .. } = &mut sample_diff {
        *review = Some([0; 32]);
    }
    let changes = vec![
        FileChange {
            path: PathBuf::from("src/lib.rs"),
            previous_path: None,
            staged: Some(FileStatus::Modified),
            unstaged: Some(FileStatus::Modified),
            diff: sample_diff.clone(),
        },
        FileChange {
            path: PathBuf::from("src/main.rs"),
            previous_path: None,
            staged: None,
            unstaged: Some(FileStatus::Modified),
            diff: sample_diff.clone(),
        },
    ];

    let commits = vec![
        CommitSummary {
            id: "a4f92c1e8b304d1f2a6c9e0b1d7f5a2c3e8b9d01".to_owned(),
            short_id: "a4f92c1".to_owned(),
            parents: Arc::from(vec!["7c31b04d9e2f8a1c6b4d2e9f0a3c5b7d8e1f2a3b".to_owned()]),
            refs: Arc::from(vec![CommitRef {
                kind: CommitRefKind::Head,
                name: "main".to_owned(),
            }]),
            summary: "feat: initial workspace commit".to_owned(),
            body: Some("Extended commit description.".to_owned()),
            author_name: "Test Author".to_owned(),
            author_email: "author@example.com".to_owned(),
            timestamp_display: "2026-12-16 12:00 UTC".to_owned(),
            changed_files: Arc::from(vec![PathBuf::from("src/lib.rs")]),
            diff: sample_diff.clone(),
        },
        CommitSummary {
            id: "7c31b04d9e2f8a1c6b4d2e9f0a3c5b7d8e1f2a3b".to_owned(),
            short_id: "7c31b04".to_owned(),
            parents: Arc::from(Vec::new()),
            refs: Arc::from(Vec::new()),
            summary: "chore: bootstrap repository".to_owned(),
            body: None,
            author_name: "Test Author".to_owned(),
            author_email: "author@example.com".to_owned(),
            timestamp_display: "2026-12-15 10:00 UTC".to_owned(),
            changed_files: Arc::from(vec![PathBuf::from("src/main.rs")]),
            diff: sample_diff,
        },
    ];

    RepositorySnapshot {
        commit_review: Some(crate::CommitReview([0; 32])),
        summary,
        branch: BranchInfo {
            push_target: Some(crate::PushTarget {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                outgoing: Some(1),
                tracking: crate::Tracking::Known,
                fingerprint: [0; 32],
            }),
            ..BranchInfo::named("main", Some("origin/main".to_owned()), 1, 0)
        },
        changes: Arc::from(changes),
        history: CommitHistory::Available(Arc::from(commits)),
    }
}

fn build_clean_fixture() -> RepositorySnapshot {
    RepositorySnapshot {
        commit_review: Some(crate::CommitReview([0; 32])),
        summary: RepositorySummary {
            id: RepositoryId::new("test:clean"),
            name: "clean-repo".to_owned(),
            path: PathBuf::from("/test/clean-repo"),
        },
        branch: BranchInfo::named("main", Some("origin/main".to_owned()), 0, 0),
        changes: Arc::from(Vec::new()),
        history: CommitHistory::Available(Arc::from(Vec::new())),
    }
}

/// One call recorded by [`MockGitOperations`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockOperationCall {
    /// [`GitOperations::stage_paths`].
    Stage(Vec<PathBuf>),
    /// User-selected editor and conflicted file.
    OpenConflict(PathBuf, PathBuf),
    /// Explicitly stage a conflict resolution.
    ResolveConflict(PathBuf),
    /// [`GitOperations::unstage_paths`].
    Unstage(Vec<PathBuf>),
    /// [`GitOperations::apply_hunk`].
    ApplyHunk(HunkSelection),
    /// [`GitOperations::discard_changes`] with the discarded paths.
    Discard(Vec<PathBuf>),
    /// [`GitOperations::commit`].
    Commit(CommitMessage),
    /// [`GitOperations::create_branch`].
    CreateBranch(String),
    /// [`GitOperations::switch_branch`].
    SwitchBranch(String),
    /// [`GitOperations::fetch`].
    Fetch,
    /// [`GitOperations::pull`].
    Pull,
    /// [`GitOperations::push`].
    Push,
    /// [`GitOperations::clone_repository`] with URL and destination.
    Clone(String, PathBuf),
    /// [`GitOperations::add_to_gitignore`] with pattern.
    AddToGitignore(String),
    /// [`GitOperations::create_branch_at`] with branch name and commit ID.
    CreateBranchAt(String, String),
    /// [`GitOperations::amend_commit`].
    AmendCommit(CommitMessage),
    /// [`GitOperations::revert_commit`] with commit ID.
    RevertCommit(String),
    /// [`GitOperations::cherry_pick`] with commit ID.
    CherryPick(String),
    /// [`GitOperations::undo_last_commit`].
    UndoLastCommit,
    /// [`GitOperations::create_tag`] with tag name and commit ID.
    CreateTag(String, String),
    /// [`GitOperations::checkout_commit`] with commit ID.
    CheckoutCommit(String),
}

impl MockOperationCall {
    /// Stable operation key used by [`MockGitOperations::fail_next`].
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::OpenConflict(..) => "open conflict",
            Self::ResolveConflict(_) => "resolve conflict",
            Self::Stage(_) => "stage",
            Self::Unstage(_) => "unstage",
            Self::ApplyHunk(_) => "apply_hunk",
            Self::Discard(_) => "discard",
            Self::Commit(_) => "commit",
            Self::CreateBranch(_) => "create_branch",
            Self::SwitchBranch(_) => "switch_branch",
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
            Self::Clone(..) => "clone",
            Self::AddToGitignore(_) => "add_to_gitignore",
            Self::CreateBranchAt(..) => "create_branch_at",
            Self::AmendCommit(_) => "amend_commit",
            Self::RevertCommit(_) => "revert_commit",
            Self::CherryPick(_) => "cherry_pick",
            Self::UndoLastCommit => "undo_last_commit",
            Self::CreateTag(..) => "create_tag",
            Self::CheckoutCommit(_) => "checkout_commit",
        }
    }
}

/// Recording [`GitOperations`] double: it performs no Git work, records every call, and
/// returns success unless a failure was queued with [`Self::fail_next`]. Network
/// operations emit one progress update and honour cancellation.
#[derive(Debug, Default)]
pub struct MockGitOperations {
    calls: Mutex<Vec<(Option<RepositoryId>, MockOperationCall)>>,
    failures: Mutex<HashMap<&'static str, GitError>>,
}

impl MockGitOperations {
    /// Creates an operations double with no recorded calls.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the next call whose [`MockOperationCall::key`] equals `key` fail with `error`.
    pub fn fail_next(&self, key: &'static str, error: GitError) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, error);
    }

    /// Repository of each mutation in dispatch order. Clone has no source repository.
    #[must_use]
    pub fn repositories(&self) -> Vec<Option<RepositoryId>> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Returns all calls recorded so far, oldest first.
    #[must_use]
    pub fn calls(&self) -> Vec<MockOperationCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(_, call)| call.clone())
            .collect()
    }

    fn record(
        &self,
        ctx: &OperationContext,
        repo: Option<&RepositorySummary>,
        call: MockOperationCall,
    ) -> Result<(), GitError> {
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        let key = call.key();
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((repo.map(|r| r.id.clone()), call));
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key)
            .map_or(Ok(()), Err)
    }

    fn record_remote(
        &self,
        repo: Option<&RepositorySummary>,
        call: MockOperationCall,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        (ctx.progress)(OperationProgress {
            phase: "Receiving objects".to_owned(),
            percent: Some(50),
        });
        self.record(ctx, repo, call)
    }
}

impl GitOperations for MockGitOperations {
    fn open_conflict(
        &self,
        repo: &RepositorySummary,
        path: &std::path::Path,
        _: crate::CommitReview,
        editor: &std::path::Path,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::OpenConflict(path.into(), editor.into()),
        )
    }

    fn resolve_conflict(
        &self,
        repo: &RepositorySummary,
        path: &std::path::Path,
        _: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::ResolveConflict(path.into()),
        )
    }

    fn stage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(ctx, Some(repo), MockOperationCall::Stage(paths.to_vec()))
    }

    fn unstage_paths(
        &self,
        repo: &RepositorySummary,
        paths: &[PathBuf],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(ctx, Some(repo), MockOperationCall::Unstage(paths.to_vec()))
    }

    fn apply_hunk(
        &self,
        repo: &RepositorySummary,
        hunk: &HunkSelection,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(ctx, Some(repo), MockOperationCall::ApplyHunk(hunk.clone()))
    }

    fn review_discard(
        &self,
        _repo: &RepositorySummary,
        _changes: &[FileChange],
    ) -> Result<[u8; 32], GitError> {
        Ok([0; 32])
    }

    fn discard_changes(
        &self,
        repo: &RepositorySummary,
        changes: &[FileChange],
        _review: [u8; 32],
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::Discard(changes.iter().map(|change| change.path.clone()).collect()),
        )
    }

    fn commit(
        &self,
        repo: &RepositorySummary,
        _review: crate::CommitReview,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError> {
        message.to_message_text()?;
        self.record(ctx, Some(repo), MockOperationCall::Commit(message.clone()))?;
        Ok(CommitOutcome {
            short_id: "c0ffee1".to_owned(),
        })
    }

    fn create_branch(
        &self,
        repo: &RepositorySummary,
        name: &str,
        _: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::validate_branch_name(name)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::CreateBranch(name.to_owned()),
        )
    }

    fn switch_branch(
        &self,
        repo: &RepositorySummary,
        branch: &BranchSummary,
        _: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::SwitchBranch(branch.name.clone()),
        )
    }

    fn fetch(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError> {
        self.record_remote(Some(repo), MockOperationCall::Fetch, ctx)
    }

    fn pull(&self, repo: &RepositorySummary, ctx: &OperationContext) -> Result<(), GitError> {
        self.record_remote(Some(repo), MockOperationCall::Pull, ctx)
    }

    fn push(
        &self,
        repo: &RepositorySummary,
        _expected: &BranchInfo,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record_remote(Some(repo), MockOperationCall::Push, ctx)
    }

    fn clone_repository(
        &self,
        url: &str,
        destination: &Path,
        ctx: &OperationContext,
    ) -> Result<PathBuf, GitError> {
        self.record_remote(
            None,
            MockOperationCall::Clone(url.to_owned(), destination.to_path_buf()),
            ctx,
        )?;
        Ok(destination.to_path_buf())
    }

    fn add_to_gitignore(
        &self,
        repo: &RepositorySummary,
        pattern: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::operations::validate_gitignore_pattern(pattern)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::AddToGitignore(pattern.to_owned()),
        )
    }

    fn create_branch_at(
        &self,
        repo: &RepositorySummary,
        name: &str,
        start_point: &str,
        _: crate::CommitReview,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::validate_branch_name(name)?;
        crate::operations::validate_commit_id(start_point)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::CreateBranchAt(name.to_owned(), start_point.to_owned()),
        )
    }

    fn amend_commit(
        &self,
        repo: &RepositorySummary,
        message: &CommitMessage,
        ctx: &OperationContext,
    ) -> Result<CommitOutcome, GitError> {
        message.to_message_text()?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::AmendCommit(message.clone()),
        )?;
        Ok(CommitOutcome {
            short_id: "a3e9d01".to_owned(),
        })
    }

    fn revert_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::operations::validate_commit_id(commit_id)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::RevertCommit(commit_id.to_owned()),
        )
    }

    fn cherry_pick(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::operations::validate_commit_id(commit_id)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::CherryPick(commit_id.to_owned()),
        )
    }

    fn undo_last_commit(
        &self,
        repo: &RepositorySummary,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        self.record(ctx, Some(repo), MockOperationCall::UndoLastCommit)
    }

    fn create_tag(
        &self,
        repo: &RepositorySummary,
        name: &str,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::validate_branch_name(name)?;
        crate::operations::validate_commit_id(commit_id)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::CreateTag(name.to_owned(), commit_id.to_owned()),
        )
    }

    fn checkout_commit(
        &self,
        repo: &RepositorySummary,
        commit_id: &str,
        ctx: &OperationContext,
    ) -> Result<(), GitError> {
        crate::operations::validate_commit_id(commit_id)?;
        self.record(
            ctx,
            Some(repo),
            MockOperationCall::CheckoutCommit(commit_id.to_owned()),
        )
    }
}
