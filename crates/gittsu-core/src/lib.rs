//! Pure domain models, state transitions, and Git backend contracts for gittsu.
//!
//! This crate has zero dependencies on GPUI, `gix`, filesystem I/O, or subprocesses.
//! Read access is described by [`GitBackend`]; repository mutations by [`GitOperations`];
//! GitHub access by [`ForgeClient`] and [`CredentialStore`].

pub mod backend;
pub mod error;
pub mod filter;
pub mod forge;
pub mod graph;
pub mod model;
pub mod operations;
pub mod search;
pub mod state;
pub mod syntax;

#[cfg(any(feature = "test-support", test))]
pub mod mock;

pub use backend::{ChangeHint, ChangeSignal, GitBackend, LoadPhase, RepositoryWatch};
pub use error::GitError;
pub use filter::TextQuery;
pub use forge::{
    AccessToken, CheckState, CredentialStore, DeviceAuthorization, DeviceCode, DevicePoll,
    ForgeAccount, ForgeClient, ForgeError, ForgeRepository, GitHubRepo, PullRequest, RemoteInfo,
    github_repo_for, is_default_branch, parse_github_remote, pull_request_targets,
};
pub use graph::{CommitGraph, GraphEdge, GraphLane, GraphRow, build_commit_graph};
pub use model::{
    BranchInfo, BranchState, CommitDetail, CommitHistory, CommitRef, CommitRefKind, CommitReview,
    CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileChange, FileDiff, FileStatus, PushTarget,
    RepositoryId, RepositorySnapshot, RepositorySummary, SyncAction, Tracking,
};
pub use operations::{
    BranchKind, BranchSummary, CancellationToken, CommitMessage, CommitOutcome, DiffSide,
    GitOperations, HunkSelection, OperationContext, OperationProgress, ProgressSink,
    clone_directory_name, validate_branch_name, validate_commit_id, validate_gitignore_pattern,
};
pub use search::{DiffMatch, DiffMatches, find_in_hunks};
pub use state::{LoadState, RepositoryState, SidebarTab};
pub use syntax::{Language, LexState, SyntaxIndex, Token, TokenKind, highlight_line};
