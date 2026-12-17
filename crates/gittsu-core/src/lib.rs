//! Pure domain models, state transitions, and Git backend contracts for gittsu.
//!
//! This crate has zero dependencies on GPUI, `gix`, filesystem I/O, or subprocesses.
//! Read access is described by [`GitBackend`]; repository mutations by [`GitOperations`].

pub mod backend;
pub mod error;
pub mod graph;
pub mod model;
pub mod operations;
pub mod state;

#[cfg(any(feature = "test-support", test))]
pub mod mock;

pub use backend::{ChangeHint, ChangeSignal, GitBackend, RepositoryWatch};
pub use error::GitError;
pub use graph::{CommitGraph, GraphEdge, GraphLane, GraphRow, build_commit_graph};
pub use model::{
    BranchInfo, BranchState, CommitDetail, CommitHistory, CommitRef, CommitRefKind, CommitReview,
    CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileChange, FileDiff, FileStatus, PushTarget,
    RepositoryId, RepositorySnapshot, RepositorySummary, SyncAction, Tracking,
};
pub use operations::{
    BranchKind, BranchSummary, CancellationToken, CommitMessage, CommitOutcome, DiffSide,
    GitOperations, HunkSelection, OperationContext, OperationProgress, ProgressSink,
    clone_directory_name, validate_branch_name,
};
pub use state::{LoadState, RepositoryState, SidebarTab};
