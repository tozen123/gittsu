//! Read-only commit history traversal and on-demand commit diff inspection via `gix`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gittsu_core::{
    CommitDetail, CommitHistory, CommitRef, CommitRefKind, CommitSummary, DiffHunk, DiffLine,
    DiffLineKind, FileDiff, FileStatus, GitError,
};
use gix::bstr::BStr;
use gix::object::tree::diff::ChangeDetached;

use crate::diff::{compute_unified_hunks, is_binary_content, read_blob_capped};

/// Maximum number of commits loaded into the History list per snapshot.
const MAX_HISTORY_COMMITS: usize = 200;

/// Maximum number of files diffed inline for a single commit detail view.
const MAX_COMMIT_DIFF_FILES: usize = 50;

/// A single successful history keyed by worktree path, HEAD, and ref targets.
#[derive(Debug)]
pub(crate) struct CachedHistory {
    root: PathBuf,
    head_ref: Option<String>,
    head: gix::ObjectId,
    refs_fingerprint: Vec<(gix::ObjectId, String)>,
    history: CommitHistory,
}

struct RefSnapshot {
    incomplete: bool,
    head_ref: Option<String>,
    fingerprint: Vec<(gix::ObjectId, String)>,
}

fn collect_refs(repo: &gix::Repository) -> RefSnapshot {
    let name = repo.head_name();
    let mut incomplete = name.is_err();
    let head_ref = name.ok().flatten().map(|name| name.as_bstr().to_string());

    let mut fingerprint = Vec::new();
    // Share successful peels only within this scan. Symbolic refs still need
    // resolution and failures must continue to mark the result incomplete.
    let mut peeled_ids = HashMap::new();

    if let Ok(platform) = repo.references()
        && let Ok(iter) = platform.all()
        && let Ok(packed) = repo.refs.cached_packed_buffer()
    {
        // Avoid checking packed-refs on disk for every peel. Capture the name
        // before peeling, since following a symbolic ref changes its name.
        let packed = packed.as_ref().map(|buffer| &***buffer);
        for item in iter {
            let Ok(mut reference) = item else {
                incomplete = true;
                continue;
            };
            let full_name = reference.name().as_bstr().to_string();
            if full_name.starts_with("refs/remotes/") && full_name.ends_with("/HEAD") {
                continue;
            }
            if !["refs/heads/", "refs/tags/", "refs/remotes/"]
                .iter()
                .any(|prefix| full_name.starts_with(prefix))
            {
                continue;
            }
            let direct = reference.try_id().map(gix::Id::detach);
            let cached = direct.and_then(|id| peeled_ids.get(&id).copied());
            let peeled = if let Some(id) = cached {
                id
            } else if let Ok(id) = reference.peel_to_id_packed(packed) {
                let id = id.detach();
                if let Some(key) = direct {
                    peeled_ids.insert(key, id);
                }
                id
            } else {
                incomplete = true;
                continue;
            };
            fingerprint.push((peeled, full_name));
        }
    } else {
        incomplete = true;
    }

    // Group by object ID so only sampled commits need display labels.
    fingerprint.sort_unstable();
    RefSnapshot {
        incomplete,
        head_ref,
        fingerprint,
    }
}

fn history_labels(
    snapshot: &RefSnapshot,
    commit: gix::ObjectId,
    head_id: gix::ObjectId,
) -> Vec<CommitRef> {
    let mut labels = Vec::new();
    if snapshot.head_ref.is_none() && commit == head_id {
        labels.push(CommitRef {
            kind: CommitRefKind::Head,
            name: "HEAD".to_owned(),
        });
    }
    let start = snapshot.fingerprint.partition_point(|(id, _)| *id < commit);
    for (oid, full_name) in &snapshot.fingerprint[start..] {
        if *oid != commit {
            break;
        }
        let commit_ref = if let Some(branch) = full_name.strip_prefix("refs/heads/") {
            let kind = if snapshot.head_ref.as_deref() == Some(full_name.as_str()) {
                CommitRefKind::Head
            } else {
                CommitRefKind::LocalBranch
            };
            Some(CommitRef {
                kind,
                name: branch.to_owned(),
            })
        } else if let Some(tag) = full_name.strip_prefix("refs/tags/") {
            Some(CommitRef {
                kind: CommitRefKind::Tag,
                name: tag.to_owned(),
            })
        } else {
            full_name
                .strip_prefix("refs/remotes/")
                .map(|remote| CommitRef {
                    kind: CommitRefKind::RemoteBranch,
                    name: remote.to_owned(),
                })
        };

        if let Some(label) = commit_ref {
            labels.push(label);
        }
    }

    labels.sort_unstable();
    labels.dedup();
    labels
}

pub(crate) fn cached_history(
    repo: &gix::Repository,
    root: &std::path::Path,
    cache: &std::sync::Mutex<Option<CachedHistory>>,
) -> CommitHistory {
    let head = repo.head().ok().and_then(|h| h.id().map(gix::Id::detach));
    let snapshot = head.map(|_| collect_refs(repo));

    if let (Some(id), Some(ref_snap)) = (head, snapshot.as_ref())
        && !ref_snap.incomplete
        && let Ok(guard) = cache.lock()
        && let Some(entry) = guard.as_ref()
        && entry.root == root
        && entry.head == id
        && entry.head_ref == ref_snap.head_ref
        && entry.refs_fingerprint == ref_snap.fingerprint
    {
        return entry.history.clone();
    }

    match load_commit_history_with_refs(repo, snapshot) {
        Ok((value, used_refs)) => {
            if let (Some(head), Some(ref_snap)) = (head, used_refs)
                && !ref_snap.incomplete
                && let Ok(mut guard) = cache.lock()
            {
                *guard = Some(CachedHistory {
                    root: root.to_owned(),
                    head_ref: ref_snap.head_ref,
                    head,
                    refs_fingerprint: ref_snap.fingerprint,
                    history: value.clone(),
                });
            }
            value
        }
        Err(error) => CommitHistory::Unavailable {
            reason: error.user_message(),
        },
    }
}

/// Loads recent commit summaries reachable from `HEAD` through all parents in strictly read-only mode.
///
/// Unborn branches return an empty [`CommitHistory::Available`] list cleanly.
///
/// # Errors
///
/// Returns [`GitError::BackendFailure`] if traversing commits fails.
pub fn load_commit_history(repo: &gix::Repository) -> Result<CommitHistory, GitError> {
    load_commit_history_with_refs(repo, None).map(|(history, _)| history)
}

fn load_commit_history_with_refs(
    repo: &gix::Repository,
    precomputed: Option<RefSnapshot>,
) -> Result<(CommitHistory, Option<RefSnapshot>), GitError> {
    let head = repo.head().map_err(|err| GitError::BackendFailure {
        message: "Failed to read repository HEAD reference.".to_owned(),
        detail: err.to_string(),
    })?;

    if head.is_unborn() {
        return Ok((CommitHistory::Available(Arc::from(Vec::new())), None));
    }

    let Some(head_id) = head.id() else {
        return Ok((CommitHistory::Available(Arc::from(Vec::new())), None));
    };

    let ref_snap = precomputed.unwrap_or_else(|| collect_refs(repo));

    // Other local tips are labels. Seeding them here can exhaust the bounded
    // sample before even the first few parents of HEAD have been visited.
    let walk = repo
        .rev_walk([head_id.detach()])
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
        ))
        .all()
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to initialize commit history traversal.".to_owned(),
            detail: err.to_string(),
        })?;

    let mut commits = Vec::new();
    let mut walk = walk;
    for info_result in walk.by_ref().take(MAX_HISTORY_COMMITS) {
        let info = info_result.map_err(|err| GitError::BackendFailure {
            message: "Failed while traversing commit history.".to_owned(),
            detail: err.to_string(),
        })?;

        let commit = repo
            .find_commit(info.id)
            .map_err(|err| GitError::BackendFailure {
                message: "Failed to load commit object.".to_owned(),
                detail: err.to_string(),
            })?;

        let full_id = info.id.to_string();
        let short_id = info.id.to_hex_with_len(7).to_string();
        let parents: Vec<String> = commit.parent_ids().map(|id| id.to_string()).collect();
        let refs = history_labels(&ref_snap, info.id, head_id.detach());

        let message_raw = String::from_utf8_lossy(commit.message_raw_sloppy()).into_owned();
        let (summary, body) = split_commit_message(&message_raw);

        let author = commit.author().map_err(|err| GitError::BackendFailure {
            message: "Failed to parse commit author metadata.".to_owned(),
            detail: err.to_string(),
        })?;
        let author_name = String::from_utf8_lossy(author.name).into_owned();
        let author_email = String::from_utf8_lossy(author.email).into_owned();
        let timestamp_display = author.time().map_or_else(
            |_| "unknown date".to_owned(),
            |t| format_utc_timestamp(t.seconds),
        );

        commits.push(CommitSummary {
            id: full_id,
            short_id,
            parents: Arc::from(parents),
            refs: Arc::from(refs),
            summary,
            body,
            author_name,
            author_email,
            timestamp_display,
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Pending,
        });
    }

    let capped = walk.next().is_some();
    let commits = order_history(commits)?;
    let history = if capped || ref_snap.incomplete {
        let reason = match (capped, ref_snap.incomplete) {
            (true, true) => "First 200 commits. Some refs unavailable.",
            (true, false) => "Showing 200 commits. More history available.",
            _ => "Some branches or tags could not be read.",
        };
        CommitHistory::Partial {
            commits,
            reason: reason.into(),
        }
    } else {
        CommitHistory::Available(commits)
    };
    Ok((history, Some(ref_snap)))
}

// Commit timestamps alone cannot guarantee child-before-parent order.
// Sort the bounded visible subgraph without traversing the entire repository.
fn order_history(commits: Vec<CommitSummary>) -> Result<Arc<[CommitSummary]>, GitError> {
    let indices: HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i))
        .collect();
    let mut children = vec![0usize; commits.len()];
    let parents: Vec<Vec<usize>> = commits
        .iter()
        .map(|commit| {
            commit
                .parents
                .iter()
                .filter_map(|id| indices.get(id.as_str()).copied())
                .inspect(|&i| children[i] += 1)
                .collect()
        })
        .collect();
    // Visit ready merge sides before resuming the first-parent line.
    let mut ready: Vec<_> = children
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, &n)| (n == 0).then_some(i))
        .collect();
    let mut slots: Vec<_> = commits.into_iter().map(Some).collect();
    let mut ordered = Vec::with_capacity(slots.len());
    while let Some(i) = ready.pop() {
        if let Some(commit) = slots[i].take() {
            ordered.push(commit);
        }
        for &p in &parents[i] {
            children[p] -= 1;
            if children[p] == 0 {
                ready.push(p);
            }
        }
    }
    if ordered.len() != slots.len() {
        return Err(GitError::BackendFailure {
            message: "Cannot order commit history.".into(),
            detail: "Cyclic parent relationship".into(),
        });
    }
    Ok(ordered.into())
}

/// Loads changed file paths and combined unified diff hunks for `commit_id`.
///
/// # Errors
///
/// Returns [`GitError::ObjectNotFound`] when `commit_id` is invalid or missing,
/// or [`GitError::BackendFailure`] if tree diffing fails.
pub fn load_commit_detail(
    repo: &gix::Repository,
    commit_id: &str,
) -> Result<CommitDetail, GitError> {
    let oid =
        gix::ObjectId::from_hex(commit_id.as_bytes()).map_err(|_| GitError::ObjectNotFound {
            reference: commit_id.to_owned(),
        })?;

    let commit = repo
        .find_commit(oid)
        .map_err(|_| GitError::ObjectNotFound {
            reference: commit_id.to_owned(),
        })?;

    let commit_tree = commit.tree().map_err(|err| GitError::BackendFailure {
        message: "Failed to read commit tree.".to_owned(),
        detail: err.to_string(),
    })?;

    let parent_tree = if let Some(parent_id) = commit.parent_ids().next() {
        let parent_commit =
            repo.find_commit(parent_id.detach())
                .map_err(|err| GitError::BackendFailure {
                    message: "Failed to read parent commit.".to_owned(),
                    detail: err.to_string(),
                })?;
        Some(
            parent_commit
                .tree()
                .map_err(|err| GitError::BackendFailure {
                    message: "Failed to read parent commit tree.".to_owned(),
                    detail: err.to_string(),
                })?,
        )
    } else {
        None
    };

    let changes = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), None)
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to diff commit against its parent tree.".to_owned(),
            detail: err.to_string(),
        })?;

    let mut changed_files = Vec::with_capacity(changes.len());
    let mut hunks = Vec::new();
    let mut budget = PreviewBudget {
        lines: 200_000,
        bytes: 8 * 1024 * 1024,
    };
    let mut statuses = Vec::with_capacity(changes.len());
    let mut previews = Vec::new();
    for change in &changes {
        // Tree traversal reports changed directories as well as their leaf entries.
        if change.entry_mode().is_tree() {
            continue;
        }
        let (path_bstr, old_id, new_id) = extract_change_blobs(change);
        let path = crate::bstr_to_pathbuf(path_bstr)?;
        statuses.push(match change {
            ChangeDetached::Addition { .. } | ChangeDetached::Rewrite { copy: true, .. } => {
                FileStatus::Added
            }
            ChangeDetached::Deletion { .. } => FileStatus::Deleted,
            ChangeDetached::Modification { .. } => FileStatus::Modified,
            ChangeDetached::Rewrite { .. } => FileStatus::Renamed,
        });
        if previews.len() < MAX_COMMIT_DIFF_FILES && budget.lines > 0 {
            let display = gittsu_core::model::format_display_path(&path);
            let preview = if change.entry_mode().is_commit() {
                FileDiff::Unavailable {
                    reason: "Submodule pointer changed.".into(),
                }
            } else {
                budget.preview(repo, old_id, new_id, &display)?
            };
            match &preview {
                FileDiff::Unified { hunks: file, .. } => hunks.extend(file.iter().cloned()),
                FileDiff::Unavailable { reason } => hunks.push(placeholder_hunk(&display, reason)),
                _ => {}
            }
            previews.push(preview);
        }
        changed_files.push(path);
    }

    if changed_files.len() > MAX_COMMIT_DIFF_FILES {
        let omitted = changed_files.len() - MAX_COMMIT_DIFF_FILES;
        hunks.push(placeholder_hunk(
            "commit-summary",
            &format!("{omitted} additional changed file(s) omitted from inline preview."),
        ));
    }

    Ok(CommitDetail {
        commit_id: commit_id.to_owned(),
        changed_files: Arc::from(changed_files),
        statuses: statuses.into(),
        previews: previews.into(),
        diff: FileDiff::unified(Arc::from(hunks)),
    })
}

struct PreviewBudget {
    lines: usize,
    bytes: usize,
}

impl PreviewBudget {
    fn preview(
        &mut self,
        repo: &gix::Repository,
        old: Option<gix::ObjectId>,
        new: Option<gix::ObjectId>,
        path: &str,
    ) -> Result<FileDiff, GitError> {
        let read = |id| match id {
            Some(id) => read_blob_capped(repo, id),
            None => Ok(Some(Vec::new())),
        };
        let omitted = |reason: &str| {
            Ok(FileDiff::Unavailable {
                reason: reason.to_owned(),
            })
        };
        let (Some(before), Some(after)) = (read(old)?, read(new)?) else {
            return omitted("File omitted: exceeds 1 MiB inline diff limit.");
        };
        if is_binary_content(&before) || is_binary_content(&after) {
            return omitted("Binary file changed (inline text diff unavailable).");
        }
        let size = before.len() + after.len();
        let lines = before.iter().chain(&after).filter(|&&b| b == b'\n').count() + 2;
        if size > self.bytes || lines > self.lines {
            self.lines = 0;
            return omitted("Remaining previews omitted at the aggregate size or line limit.");
        }
        self.lines -= lines;
        self.bytes -= size;
        Ok(FileDiff::unified(
            compute_unified_hunks(&before, &after, 3, Some(path)).into(),
        ))
    }
}

fn extract_change_blobs(
    change: &ChangeDetached,
) -> (&BStr, Option<gix::ObjectId>, Option<gix::ObjectId>) {
    match change {
        ChangeDetached::Addition { location, id, .. } => (location.as_ref(), None, Some(*id)),
        ChangeDetached::Deletion { location, id, .. } => (location.as_ref(), Some(*id), None),
        ChangeDetached::Modification {
            location,
            previous_id,
            id,
            ..
        } => (location.as_ref(), Some(*previous_id), Some(*id)),
        ChangeDetached::Rewrite {
            location,
            source_id,
            id,
            ..
        } => (location.as_ref(), Some(*source_id), Some(*id)),
    }
}

fn placeholder_hunk(path: &str, note: &str) -> DiffHunk {
    DiffHunk {
        header: format!("@@ {path} @@"),
        lines: Arc::from(vec![DiffLine {
            kind: DiffLineKind::Context,
            old_line: None,
            new_line: None,
            content: note.to_owned(),
        }]),
    }
}

fn split_commit_message(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    match trimmed.split_once('\n') {
        Some((first, rest)) => {
            let body = rest.trim();
            let body_opt = if body.is_empty() {
                None
            } else {
                Some(body.to_owned())
            };
            (first.trim().to_owned(), body_opt)
        }
        None => (trimmed.to_owned(), None),
    }
}

/// Formats a Unix timestamp in seconds as `YYYY-MM-DD HH:MM UTC` without external date crates.
fn format_utc_timestamp(unix_seconds: i64) -> String {
    let days = unix_seconds.div_euclid(86_400);
    let secs_of_day = unix_seconds.rem_euclid(86_400);
    let hours = secs_of_day / 3_600;
    let minutes = (secs_of_day % 3_600) / 60;

    // Howard Hinnant's civil-from-days algorithm (Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02} UTC")
}
