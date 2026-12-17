//! Typed error definitions for Git repository operations.

use std::path::PathBuf;

use thiserror::Error;

/// Semantic errors produced by [`crate::GitBackend`] and [`crate::GitOperations`] implementations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GitError {
    /// No Git repository was found at or above the supplied path.
    #[error("no Git repository found at `{path}`")]
    RepositoryNotFound {
        /// Filesystem path that was inspected.
        path: PathBuf,
    },
    /// A repository directory exists but could not be opened as a valid Git repository.
    #[error("invalid Git repository at `{path}`: {detail}")]
    InvalidRepository {
        /// Repository path that failed validation.
        path: PathBuf,
        /// Technical detail from the underlying backend.
        detail: String,
    },
    /// Access to the repository or a path inside it was denied by the operating system.
    #[error("permission denied while accessing `{path}`: {detail}")]
    PermissionDenied {
        /// Path that could not be accessed.
        path: PathBuf,
        /// Underlying OS permission detail.
        detail: String,
    },
    /// The repository uses a layout or feature not supported by the current backend.
    #[error("unsupported repository at `{path}`: {reason}")]
    UnsupportedRepository {
        /// Path to the unsupported repository.
        path: PathBuf,
        /// Explanation of why the repository is not supported.
        reason: String,
    },
    /// The requested Git operation is not supported in the current milestone or backend.
    #[error("operation `{operation}` is not supported: {reason}")]
    UnsupportedOperation {
        /// Name of the requested operation.
        operation: &'static str,
        /// Reason the operation is unavailable.
        reason: String,
    },
    /// A required external Git tool is unavailable on the host system.
    #[error("Git runtime unavailable: {detail}")]
    GitUnavailable {
        /// Diagnostic description.
        detail: String,
    },
    /// A referenced Git object, commit, or ref could not be located.
    #[error("Git object or reference not found: {reference}")]
    ObjectNotFound {
        /// Missing object identifier or ref name.
        reference: String,
    },
    /// An unexpected backend error occurred while inspecting the repository.
    #[error("Git backend error: {message}")]
    BackendFailure {
        /// Concise user-understandable summary.
        message: String,
        /// Underlying technical detail for optional inspection.
        detail: String,
    },
    /// A running commit was interrupted before its result could be confirmed.
    #[error("Commit outcome unknown. Check History before retrying.")]
    CommitUncertain,
    /// The operation was cancelled before completion.
    #[error("Git operation was cancelled")]
    OperationCancelled,
    /// User input (commit message, branch name, URL, destination) was rejected before
    /// running Git.
    #[error("invalid input: {reason}")]
    InvalidInput {
        /// Plain-language explanation of what to fix.
        reason: String,
    },
    /// The file changed after its diff was shown, so the requested hunk no longer matches.
    #[error("content changed since it was displayed: {reason}")]
    StaleContent {
        /// What no longer matches.
        reason: String,
    },
    /// The remote rejected the credentials, or none were available.
    #[error("authentication failed: {detail}")]
    AuthenticationFailed {
        /// Git's diagnostic output.
        detail: String,
    },
    /// The remote could not be reached.
    #[error("network failure: {detail}")]
    NetworkFailure {
        /// Git's diagnostic output.
        detail: String,
    },
    /// A fetch, pull, or push was refused (diverged branch, rejected push, missing remote).
    #[error("sync rejected: {reason}")]
    SyncRejected {
        /// Plain-language explanation and next step.
        reason: String,
        /// Git's diagnostic output.
        detail: String,
    },
    /// Uncommitted changes would be overwritten (for example by a branch switch).
    #[error("local changes would be overwritten: {detail}")]
    LocalChangesConflict {
        /// Git's diagnostic output, including the affected files.
        detail: String,
    },
    /// A Git command failed for a reason without a more specific variant.
    #[error("{operation} failed: {message}")]
    CommandFailed {
        /// Operation that failed (for example `commit`).
        operation: &'static str,
        /// Concise user-understandable summary (usually Git's last error line).
        message: String,
        /// Full diagnostic output.
        detail: String,
    },
}

impl GitError {
    /// Returns a concise, user-facing title for error presentation in the UI.
    #[must_use]
    pub fn user_title(&self) -> &'static str {
        match self {
            Self::RepositoryNotFound { .. } => "Repository not found",
            Self::InvalidRepository { .. } => "Invalid Git repository",
            Self::PermissionDenied { .. } => "Permission denied",
            Self::UnsupportedRepository { .. } => "Unsupported repository",
            Self::UnsupportedOperation { .. } => "Operation unavailable",
            Self::GitUnavailable { .. } => "Git unavailable",
            Self::ObjectNotFound { .. } => "Git object not found",
            Self::BackendFailure { .. } => "Unable to inspect repository",
            Self::CommitUncertain => "Commit outcome unknown",
            Self::OperationCancelled => "Operation cancelled",
            Self::InvalidInput { .. } => "Check your input",
            Self::StaleContent { .. } => "File changed",
            Self::AuthenticationFailed { .. } => "Authentication failed",
            Self::NetworkFailure { .. } => "Remote unreachable",
            Self::SyncRejected { .. } => "Sync rejected",
            Self::LocalChangesConflict { .. } => "Uncommitted changes in the way",
            Self::CommandFailed { .. } => "Git command failed",
        }
    }

    /// Returns a plain-language explanation suitable as the primary UI error message
    /// without exposing raw internal diagnostics.
    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Self::RepositoryNotFound { .. } => {
                "The selected directory does not contain a Git repository. Choose another folder to open."
                    .to_owned()
            }
            Self::InvalidRepository { .. } => {
                "The repository metadata appears damaged or incomplete and could not be opened safely.".to_owned()
            }
            Self::PermissionDenied { .. } => {
                "gittsu does not have permission to read files in this repository directory.".to_owned()
            }
            Self::UnsupportedRepository { reason, .. }
            | Self::UnsupportedOperation { reason, .. }
            | Self::InvalidInput { reason }
            | Self::SyncRejected { reason, .. } => reason.clone(),
            Self::GitUnavailable { .. } => {
                "Staging, committing, and syncing need Git 2.30 or newer. Install Git from git-scm.com and restart gittsu; browsing repositories keeps working.".to_owned()
            }
            Self::ObjectNotFound { reference } => {
                format!("The Git reference or object `{reference}` could not be found.")
            }
            Self::BackendFailure { message, .. } | Self::CommandFailed { message, .. } => {
                message.clone()
            }
            Self::CommitUncertain => "Check History before retrying. Git may already have created the commit.".into(),
            Self::OperationCancelled => "Git was interrupted. Verify the repository and remote before retrying.".to_owned(),
            Self::StaleContent { reason } => {
                format!("{reason} Refresh and review the diff, then try again.")
            }
            Self::AuthenticationFailed { .. } => {
                "The remote rejected your credentials. Sign in with your Git credential manager or check your SSH key, then try again.".to_owned()
            }
            Self::NetworkFailure { .. } => {
                "The remote could not be reached. Check your network connection and the remote URL.".to_owned()
            }
            Self::LocalChangesConflict { .. } => {
                "Your uncommitted changes would be overwritten. Commit or discard them first.".to_owned()
            }
        }
    }

    /// Returns optional technical diagnostics for an expandable "View Details" view.
    #[must_use]
    pub fn technical_detail(&self) -> Option<String> {
        match self {
            Self::RepositoryNotFound { path } => Some(format!("Path: {}", path.display())),
            Self::InvalidRepository { path, detail } | Self::PermissionDenied { path, detail } => {
                Some(format!("Path: {}\nDetail: {detail}", path.display()))
            }
            Self::UnsupportedRepository { path, reason } => {
                Some(format!("Path: {}\nReason: {reason}", path.display()))
            }
            Self::UnsupportedOperation { operation, reason } => {
                Some(format!("Operation: {operation}\nReason: {reason}"))
            }
            Self::GitUnavailable { detail } | Self::BackendFailure { detail, .. } => {
                Some(detail.clone())
            }
            Self::ObjectNotFound { reference } => Some(format!("Reference: {reference}")),
            Self::AuthenticationFailed { detail }
            | Self::NetworkFailure { detail }
            | Self::SyncRejected { detail, .. }
            | Self::LocalChangesConflict { detail }
            | Self::CommandFailed { detail, .. } => Some(detail.clone()),
            Self::CommitUncertain
            | Self::OperationCancelled
            | Self::InvalidInput { .. }
            | Self::StaleContent { .. } => None,
        }
    }
}
