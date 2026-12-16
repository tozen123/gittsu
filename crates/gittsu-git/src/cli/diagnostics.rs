//! Classify failures before displaying privacy-filtered detail.
use gittsu_core::GitError;

/// Authentication and connectivity failures.
fn classify_remote_failure(detail: &str) -> Option<GitError> {
    let lower = detail.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    let detail_owned = detail.to_owned();

    if has(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "invalid username or password",
        "returned error: 403",
        "returned error: 401",
        "host key verification failed",
    ]) {
        return Some(GitError::AuthenticationFailed {
            detail: detail_owned,
        });
    }
    if has(&[
        "could not resolve host",
        "failed to connect",
        "connection timed out",
        "connection refused",
        "network is unreachable",
        "operation timed out",
        "could not resolve proxy",
        "connection was reset",
        "unable to access",
    ]) {
        return Some(GitError::NetworkFailure {
            detail: detail_owned,
        });
    }
    None
}

/// Conflicts with local changes and refused fetch/pull/push updates.
fn classify_sync_failure(operation: &'static str, detail: &str) -> Option<GitError> {
    let lower = detail.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    let detail_owned = detail.to_owned();
    if has(&[
        "would be overwritten by",
        "please commit your changes or stash them",
    ]) {
        return Some(GitError::LocalChangesConflict {
            detail: detail_owned,
        });
    }
    if has(&[
        "[rejected]",
        "non-fast-forward",
        "(fetch first)",
        "failed to push some refs",
    ]) {
        return Some(GitError::SyncRejected {
            reason: "The remote has commits you don't have. Pull first, then push again."
                .to_owned(),
            detail: detail_owned,
        });
    }
    if has(&[
        "not possible to fast-forward",
        "diverging branches",
        "have diverged",
    ]) {
        return Some(GitError::SyncRejected {
            reason: "Your branch and its upstream have diverged. gittsu only fast-forwards; \
                     merge or rebase in a terminal, then refresh."
                .to_owned(),
            detail: detail_owned,
        });
    }
    if has(&["there is no tracking information", "has no upstream branch"]) {
        return Some(GitError::SyncRejected {
            reason: "This branch has no upstream branch. Publish it first.".to_owned(),
            detail: detail_owned,
        });
    }
    if has(&[
        "repository not found",
        "does not appear to be a git repository",
        "could not read from remote repository",
    ]) {
        return Some(GitError::CommandFailed {
            operation,
            message: "The remote repository was not found, or you do not have access to it."
                .to_owned(),
            detail: detail_owned,
        });
    }
    None
}

/// Commit, branch, and repository-lock failures.
fn classify_local_failure(operation: &'static str, detail: &str) -> Option<GitError> {
    let lower = detail.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    let detail_owned = detail.to_owned();
    if has(&["nothing to commit", "no changes added to commit"]) {
        return Some(GitError::InvalidInput {
            reason: "There are no staged changes to commit.".to_owned(),
        });
    }
    if has(&["author identity unknown", "please tell me who you are"]) {
        return Some(GitError::CommandFailed {
            operation,
            message: "Set your name and email first: git config --global user.name \"Your Name\" \
                      and git config --global user.email you@example.com."
                .to_owned(),
            detail: detail_owned,
        });
    }
    if lower.contains("already exists") && operation == "create branch" {
        return Some(GitError::InvalidInput {
            reason: "A branch with this name already exists.".to_owned(),
        });
    }
    if has(&["index.lock", ".lock': file exists"]) {
        return Some(GitError::CommandFailed {
            operation,
            message: "Another Git process is using this repository. Wait for it to finish, \
                      then try again."
                .to_owned(),
            detail: detail_owned,
        });
    }
    None
}

/// Omit entire lines containing URLs or authentication fields, including surrounding context.
fn redact(detail: &str) -> String {
    detail
        .lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            if [
                "//",
                "authorization",
                "password",
                "token",
                "bearer ",
                "credential",
                "private key",
                "secret=",
            ]
            .iter()
            .any(|s| lower.contains(s))
            {
                if lower.contains("authentication failed")
                    || lower.contains("could not read username")
                    || lower.contains("could not read password")
                {
                    "Authentication failed (details hidden)"
                } else if lower.contains("unable to access")
                    || lower.contains("could not resolve host")
                {
                    "Unable to access remote (details hidden)"
                } else {
                    "[private diagnostic hidden]"
                }
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Maps Git's diagnostic output to a typed [`GitError`].
#[must_use]
pub fn classify_failure(operation: &'static str, detail: &str) -> GitError {
    let safe = redact(detail);
    let detail = &safe;
    if let Some(error) = classify_remote_failure(detail)
        .or_else(|| classify_sync_failure(operation, detail))
        .or_else(|| classify_local_failure(operation, detail))
    {
        return error;
    }

    let message = detail
        .lines()
        .rev()
        .find_map(|line| {
            let line = line.trim();
            ["fatal:", "error:"]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
                .map(|rest| capitalize(rest.trim()))
        })
        .or_else(|| {
            detail
                .lines()
                .find(|line| !line.trim().is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| format!("Git could not {operation}."));
    GitError::CommandFailed {
        operation,
        message,
        detail: detail.to_owned(),
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn private_markers_never_reach_user_diagnostics() {
        let error = super::classify_failure(
            "clone",
            "fatal: Authentication failed for https://user:synthetic-marker@example.invalid\nAuthorization: Bearer synthetic-marker",
        );
        assert!(!format!("{error:?}").contains("synthetic-marker"));
        assert!(matches!(
            error,
            gittsu_core::GitError::AuthenticationFailed { .. }
        ));
    }
}
