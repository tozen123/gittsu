//! Hybrid Git backend for gittsu.
//!
//! - [`GixGitBackend`] implements the read-only [`GitBackend`] contract in-process with
//!   `gix` (gitoxide): status, diffs, history, branches. It never writes.
//! - [`CliGitOperations`] implements [`gittsu_core::GitOperations`] by running the
//!   system `git` executable, so every mutation (index, commits, branches, fetch, pull,
//!   push, clone) goes through Git's own safety checks, hooks, and credential helpers.

pub mod cli;
pub mod diff;
pub mod history;
mod review;
mod watch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use cli::{CliGitOperations, GitExecutable, MIN_GIT_VERSION};
use gittsu_core::{
    BranchInfo, BranchKind, BranchSummary, CommitDetail, DiffSide, FileChange, FileDiff,
    FileStatus, GitBackend, GitError, RepositoryId, RepositorySnapshot, RepositorySummary,
};
use gittsu_core::{PushTarget, RemoteInfo, Tracking};
use gix::bstr::{BStr, ByteSlice};
use gix::diff::index::Change as TreeIndexChange;
use gix::status::index_worktree::Item as IndexWorktreeItem;
use gix::status::plumbing::index_as_worktree_with_renames::Summary as WorktreeSummary;

/// Thread-safe read-only [`GitBackend`] backed by `gix`.
///
/// Opens a fresh `gix::Repository` per operation so non-`Sync` repository handles
/// never cross thread boundaries.
#[derive(Debug, Default, Clone)]
pub struct GixGitBackend {
    history: Arc<std::sync::Mutex<Option<history::CachedHistory>>>,
}

impl GixGitBackend {
    /// Creates a new read-only `gix` Git backend.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn open_worktree_repo(path: &Path) -> Result<(gix::Repository, PathBuf), GitError> {
        // Known roots must not even open an enclosing repository's configuration.
        let repo = gix::open(path).map_err(|err| classify_discover_error(path, &err))?;
        let root = Self::worktree_root(&repo, path)?;
        if root != path {
            return Err(review::stale());
        }
        Ok((repo, root))
    }

    fn discover_worktree(path: &Path) -> Result<PathBuf, GitError> {
        if !path.exists() {
            return Err(GitError::RepositoryNotFound {
                path: path.to_path_buf(),
            });
        }

        let repo = gix::discover(path).map_err(|err| classify_discover_error(path, &err))?;
        Self::worktree_root(&repo, path)
    }

    fn worktree_root(repo: &gix::Repository, path: &Path) -> Result<PathBuf, GitError> {
        let Some(workdir) = repo.workdir() else {
            return Err(GitError::UnsupportedRepository {
                path: path.to_path_buf(),
                reason: "Bare repositories without a working tree are not supported.".to_owned(),
            });
        };

        std::fs::canonicalize(workdir).map_err(|_| review::stale())
    }
}

impl GitBackend for GixGitBackend {
    fn watch_repository(
        &self,
        summary: &RepositorySummary,
        changed: gittsu_core::ChangeSignal,
    ) -> Result<Option<gittsu_core::RepositoryWatch>, GitError> {
        watch::subscribe(&summary.path, changed).map(Some)
    }

    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        let workdir = Self::discover_worktree(path)?;
        let name = workdir.file_name().map_or_else(
            || "repository".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        let id = RepositoryId::local(&workdir);

        tracing::debug!("discovered local Git repository");

        Ok(RepositorySummary {
            id,
            name,
            path: workdir,
        })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        self.load_snapshot_with_progress(summary, &|_, _| {})
    }

    fn load_snapshot_with_progress(
        &self,
        summary: &RepositorySummary,
        report: &dyn Fn(gittsu_core::LoadPhase, Option<&RepositorySnapshot>),
    ) -> Result<RepositorySnapshot, GitError> {
        use gittsu_core::LoadPhase;
        let started = std::time::Instant::now();
        report(LoadPhase::Opening, None);
        let (repo, workdir) = Self::open_worktree_repo(&summary.path)?;
        let opened = started.elapsed();
        report(LoadPhase::Index, None);
        let review = review::commit_review(&repo, &workdir)?;
        let reviewed = started.elapsed();
        report(LoadPhase::Branch, None);
        let branch = read_branch_info(&repo)?;
        let branched = started.elapsed();
        report(LoadPhase::Status, None);
        let changes = read_status_changes(&repo)?;
        let statused = started.elapsed();
        report(LoadPhase::Verifying, None);
        let (current, root) = Self::open_worktree_repo(&workdir)?;
        if review::commit_review(&current, &root)? != review {
            return Err(review::stale());
        }
        let rechecked = started.elapsed();
        let name = workdir.file_name().map_or_else(
            || summary.name.clone(),
            |s| s.to_string_lossy().into_owned(),
        );

        let updated_summary = RepositorySummary {
            id: summary.id.clone(),
            name,
            path: workdir,
        };

        let mut snapshot = RepositorySnapshot {
            commit_review: Some(review),
            summary: updated_summary,
            branch,
            changes: Arc::from(changes),
            history: gittsu_core::CommitHistory::Loading,
        };
        report(LoadPhase::History, Some(&snapshot));
        snapshot.history = history::cached_history(&repo, &snapshot.summary.path, &self.history);
        let finished = started.elapsed();
        // Phase durations only: no paths, names or counts that identify the repository.
        tracing::debug!(
            open_us = opened.as_micros(),
            review_us = reviewed.saturating_sub(opened).as_micros(),
            branch_us = branched.saturating_sub(reviewed).as_micros(),
            status_us = statused.saturating_sub(branched).as_micros(),
            recheck_us = rechecked.saturating_sub(statused).as_micros(),
            history_us = finished.saturating_sub(rechecked).as_micros(),
            "snapshot phases"
        );

        tracing::debug!(
            changed_files = snapshot.changes.len(),
            commits = snapshot.history.commits().len(),
            "loaded read-only repository snapshot"
        );

        Ok(snapshot)
    }

    fn load_file_diff(
        &self,
        summary: &RepositorySummary,
        change: &FileChange,
        side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        let (repo, workdir) = Self::open_worktree_repo(&summary.path)?;
        diff::load_file_diff(&repo, &workdir, change, side)
    }

    fn load_branches(&self, summary: &RepositorySummary) -> Result<Vec<BranchSummary>, GitError> {
        let (repo, _workdir) = Self::open_worktree_repo(&summary.path)?;
        read_branches(&repo)
    }

    fn load_remotes(&self, summary: &RepositorySummary) -> Result<Vec<RemoteInfo>, GitError> {
        let (repo, _workdir) = Self::open_worktree_repo(&summary.path)?;
        Ok(read_remotes(&repo))
    }

    fn load_commit_detail(
        &self,
        summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        let (repo, _workdir) = Self::open_worktree_repo(&summary.path)?;
        history::load_commit_detail(&repo, commit_id)
    }
}

/// Remote names with their effective fetch URLs, in name order. A remote whose
/// configuration cannot be resolved is left out: it cannot map to a forge either.
fn read_remotes(repo: &gix::Repository) -> Vec<RemoteInfo> {
    repo.remote_names()
        .into_iter()
        .filter_map(|name| {
            let name: &BStr = name.as_ref();
            let remote = repo.find_remote(name).ok()?;
            let url = remote.url(gix::remote::Direction::Fetch)?;
            Some(RemoteInfo {
                name: name.to_string(),
                fetch_url: url.to_bstring().to_string(),
            })
        })
        .collect()
}

fn classify_discover_error(path: &Path, err: &gix::Error) -> GitError {
    let detail = err.to_string();
    let lower = detail.to_ascii_lowercase();
    if lower.contains("permission denied") || lower.contains("access is denied") {
        return GitError::PermissionDenied {
            path: path.to_path_buf(),
            detail,
        };
    }

    if lower.contains("could not find a git repository")
        || lower.contains("not a git repository")
        || lower.contains("no git repository")
    {
        return GitError::RepositoryNotFound {
            path: path.to_path_buf(),
        };
    }

    GitError::InvalidRepository {
        path: path.to_path_buf(),
        detail,
    }
}

fn read_branch_info(repo: &gix::Repository) -> Result<BranchInfo, GitError> {
    let head = repo.head().map_err(|err| GitError::BackendFailure {
        message: "Failed to read repository HEAD reference.".to_owned(),
        detail: err.to_string(),
    })?;

    if head.is_unborn() {
        let name = head
            .referent_name()
            .map_or_else(|| "HEAD".to_owned(), |r| r.shorten().to_string());
        return Ok(BranchInfo::unborn(name));
    }

    if head.is_detached() {
        let short_oid = head.id().map_or_else(
            || "unknown".to_owned(),
            |id| {
                let hex = id.to_hex_with_len(7);
                hex.to_string()
            },
        );
        return Ok(BranchInfo::detached(short_oid));
    }

    let Some(referent) = head.referent_name() else {
        return Ok(BranchInfo::named("HEAD", None, 0, 0));
    };
    let name = referent.shorten().to_string();
    let head_id = head.id().map(gix::Id::detach);
    let (upstream, ahead, behind, tracking) = read_upstream(repo, referent, head_id);
    let target = push_target(repo, &name, upstream.as_deref(), head_id, ahead, tracking);
    let mut info = BranchInfo::named(name, upstream, ahead, behind);
    info.tracking = tracking;
    info.push_target = target;
    Ok(info)
}

fn push_target(
    repo: &gix::Repository,
    branch: &str,
    upstream: Option<&str>,
    head: Option<gix::ObjectId>,
    ahead: u32,
    upstream_tracking: Tracking,
) -> Option<PushTarget> {
    use gix::remote::Direction::Push;
    use sha2::{Digest, Sha256};
    let remote = repo
        .branch_remote_name(branch.as_bytes().as_bstr(), Push)
        .map(|r| r.as_bstr().to_owned())
        .or_else(|| repo.remote_default_name(Push))?;
    let name = remote.to_str().ok()?;
    let resolved = repo.try_find_remote(remote.as_bstr())?.ok()?;
    let mut urls = resolved.urls(Push);
    let url = urls.next()?;
    let config = repo.config_snapshot();
    if urls.next().is_some()
        || !resolved.refspecs(Push).is_empty()
        || config.boolean(format!("remote.{name}.mirror").as_str()) == Some(true)
    {
        return None;
    }
    let policy = config.string("push.default").map_or_else(
        || "simple".to_owned(),
        |value| value.to_string().to_ascii_lowercase(),
    );
    let dest = upstream.and_then(|s| s.strip_prefix(name)?.strip_prefix('/'));
    let target = match policy.as_str() {
        "simple" if dest.is_none_or(|tracking| tracking == branch) => branch,
        "current" => branch,
        "upstream" | "tracking" => dest?,
        _ => return None,
    };
    let mut hash = Sha256::new();
    hash.update(head?.as_slice());
    hash.update(url.to_bstring().as_slice());
    hash.update(policy.as_bytes());
    // A fork can already contain HEAD while the pull upstream is still behind.
    // Reuse the upstream walk in the common single-remote case.
    let outgoing = if dest == Some(target) {
        (upstream_tracking != Tracking::Unknown).then_some(ahead)
    } else {
        let tracking = format!("refs/remotes/{name}/{target}");
        repo.try_find_reference(tracking.as_str())
            .ok()
            .flatten()
            .and_then(|mut reference| reference.peel_to_id().ok().map(gix::Id::detach))
            .and_then(|tip| count_exclusive_commits(repo, head?, tip))
    };
    let tracking = match outgoing {
        None => Tracking::Unknown,
        Some(n) if usize::try_from(n).is_ok_and(|n| n > MAX_SYNC_COUNT) => Tracking::Capped,
        Some(_) => Tracking::Known,
    };
    Some(PushTarget {
        tracking,
        outgoing: outgoing.filter(|_| tracking == Tracking::Known),
        remote: name.to_owned(),
        branch: target.to_owned(),
        fingerprint: hash.finalize().into(),
    })
}

/// Lists local branches (current first, then by name) followed by remote-tracking
/// branches that have no local branch of the same short name.
fn read_branches(repo: &gix::Repository) -> Result<Vec<BranchSummary>, GitError> {
    let failure = |err: &dyn std::fmt::Display| GitError::BackendFailure {
        message: "Failed to list repository branches.".to_owned(),
        detail: err.to_string(),
    };
    let current = repo
        .head_name()
        .map_err(|err| failure(&err))?
        .map(|name| name.shorten().to_string());
    let references = repo.references().map_err(|err| failure(&err))?;

    let mut locals = Vec::new();
    for reference in references.local_branches().map_err(|err| failure(&err))? {
        let reference = reference.map_err(|err| failure(&err))?;
        let name = reference.name().shorten().to_string();
        let upstream = match repo
            .branch_remote_tracking_ref_name(reference.name(), gix::remote::Direction::Fetch)
        {
            Some(Ok(tracking)) => Some(tracking.as_ref().shorten().to_string()),
            _ => None,
        };
        locals.push(BranchSummary {
            is_current: current.as_deref() == Some(name.as_str()),
            name,
            kind: BranchKind::Local,
            upstream,
        });
    }
    // An unborn current branch has no ref yet but is still the branch commits go to.
    if let Some(current) = &current
        && !locals.iter().any(|branch| &branch.name == current)
    {
        locals.push(BranchSummary {
            name: current.clone(),
            kind: BranchKind::Local,
            is_current: true,
            upstream: None,
        });
    }
    locals.sort_by(|a, b| b.is_current.cmp(&a.is_current).then(a.name.cmp(&b.name)));

    let local_names: std::collections::HashSet<_> =
        locals.iter().map(|b| b.name.as_str()).collect();
    let mut remotes = Vec::new();
    for reference in references.remote_branches().map_err(|err| failure(&err))? {
        let reference = reference.map_err(|err| failure(&err))?;
        let name = reference.name().shorten().to_string();
        if name.ends_with("/HEAD") {
            continue;
        }
        let remote = BranchSummary {
            name,
            kind: BranchKind::Remote,
            is_current: false,
            upstream: None,
        };
        let short = remote.switch_name();
        if !local_names.contains(short) {
            remotes.push(remote);
        }
    }
    remotes.sort_by(|a, b| a.name.cmp(&b.name));

    locals.extend(remotes);
    Ok(locals)
}

/// Upper bound on commits counted per ahead/behind direction, keeping refreshes bounded
/// when a branch has diverged massively from its upstream.
const MAX_SYNC_COUNT: usize = 10_000;

/// Resolves the configured upstream tracking branch (for example `origin/main`) and the
/// ahead/behind commit counts against its locally known tip.
///
/// Reads only configuration and the object database; never contacts the remote. When the
/// tracking ref was never fetched, the upstream name is still reported with zero counts so
/// the UI offers a fetch instead of a publish.
fn read_upstream(
    repo: &gix::Repository,
    branch: &gix::refs::FullNameRef,
    head_id: Option<gix::ObjectId>,
) -> (Option<String>, u32, u32, Tracking) {
    let tracking = match repo.branch_remote_tracking_ref_name(branch, gix::remote::Direction::Fetch)
    {
        None => {
            // A configured merge ref without a usable remote/fetch mapping cannot
            // establish whether publishing is appropriate.
            let merge = format!("branch.{}.merge", branch.shorten());
            let accuracy = if repo.config_snapshot().string(merge.as_str()).is_some() {
                Tracking::Unknown
            } else {
                Tracking::Known
            };
            return (None, 0, 0, accuracy);
        }
        Some(Err(_)) => {
            tracing::warn!("failed to resolve upstream tracking branch");
            return (None, 0, 0, Tracking::Unknown);
        }
        Some(Ok(tracking)) => tracking,
    };
    let short_name = tracking.as_ref().shorten().to_string();

    let upstream_id = match repo.try_find_reference(tracking.as_ref()) {
        Ok(Some(mut reference)) => {
            if let Ok(id) = reference.peel_to_id() {
                Some(id.detach())
            } else {
                tracing::warn!("failed to peel upstream ref");
                None
            }
        }
        Ok(None) => None,
        Err(_) => {
            tracing::warn!("failed to read upstream ref");
            None
        }
    };

    let (Some(local), Some(remote)) = (head_id, upstream_id) else {
        return (Some(short_name), 0, 0, Tracking::Unknown);
    };
    let ahead = count_exclusive_commits(repo, local, remote);
    let behind = count_exclusive_commits(repo, remote, local);
    let tracking = match (ahead, behind) {
        (Some(a), Some(b)) if usize::try_from(a.max(b)).unwrap_or(usize::MAX) > MAX_SYNC_COUNT => {
            Tracking::Capped
        }
        (Some(_), Some(_)) => Tracking::Known,
        _ => Tracking::Unknown,
    };
    (
        Some(short_name),
        ahead.unwrap_or_default(),
        behind.unwrap_or_default(),
        tracking,
    )
}

/// Counts commits reachable from `tip` but not from `hidden`, capped at [`MAX_SYNC_COUNT`].
fn count_exclusive_commits(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    hidden: gix::ObjectId,
) -> Option<u32> {
    if tip == hidden {
        return Some(0);
    }
    let walk = repo.rev_walk([tip]).with_hidden([hidden]).all().ok()?;
    let mut count = 0;
    for info in walk.take(MAX_SYNC_COUNT + 1) {
        info.ok()?;
        count += 1;
    }
    Some(count)
}

fn read_status_changes(repo: &gix::Repository) -> Result<Vec<FileChange>, GitError> {
    let platform = repo
        .status(gix::progress::Discard)
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to initialize repository status inspection.".to_owned(),
            detail: err.to_string(),
        })?
        .untracked_files(gix::status::UntrackedFiles::Files);

    let iter = platform
        .into_iter(Vec::<gix::bstr::BString>::new())
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to inspect working tree and index status.".to_owned(),
            detail: err.to_string(),
        })?;

    let mut entries: BTreeMap<PathBuf, FileChange> = BTreeMap::new();

    for item_result in iter {
        let item = item_result.map_err(|err| GitError::BackendFailure {
            message: "Failed while reading a repository status entry.".to_owned(),
            detail: err.to_string(),
        })?;

        match item {
            gix::status::Item::TreeIndex(change) => record_staged_change(&mut entries, &change)?,
            gix::status::Item::IndexWorktree(worktree_item) => {
                record_worktree_change(&mut entries, &worktree_item)?;
            }
        }
    }

    // Worktree status can omit a missing path or report a deletion after a
    // conflict. Nonzero index stages are authoritative for every conflict kind.
    let index = repo.index_or_empty().map_err(|_| review::stale())?;
    for item in index.entries().iter().filter(|item| item.stage_raw() != 0) {
        let path = bstr_to_pathbuf(item.path(&index))?;
        let change = entry_or_insert(&mut entries, path);
        change.previous_path = None;
        change.staged = Some(FileStatus::Conflicted);
        change.unstaged = Some(FileStatus::Conflicted);
    }
    Ok(entries.into_values().collect())
}

fn record_staged_change(
    entries: &mut BTreeMap<PathBuf, FileChange>,
    change: &TreeIndexChange,
) -> Result<(), GitError> {
    match change {
        TreeIndexChange::Addition { location, .. } => {
            let path = bstr_to_pathbuf(location.as_ref())?;
            let entry = entry_or_insert(entries, path);
            entry.staged = Some(FileStatus::Added);
        }
        TreeIndexChange::Deletion { location, .. } => {
            let path = bstr_to_pathbuf(location.as_ref())?;
            let entry = entry_or_insert(entries, path);
            entry.staged = Some(FileStatus::Deleted);
        }
        TreeIndexChange::Modification { location, .. } => {
            let path = bstr_to_pathbuf(location.as_ref())?;
            let entry = entry_or_insert(entries, path);
            entry.staged = Some(FileStatus::Modified);
        }
        TreeIndexChange::Rewrite {
            source_location,
            location,
            ..
        } => {
            let path = bstr_to_pathbuf(location.as_ref())?;
            let source = bstr_to_pathbuf(source_location.as_ref())?;
            let entry = entry_or_insert(entries, path);
            entry.staged = Some(FileStatus::Renamed);
            entry.previous_path = Some(source);
        }
    }
    Ok(())
}

fn record_worktree_change(
    entries: &mut BTreeMap<PathBuf, FileChange>,
    item: &IndexWorktreeItem,
) -> Result<(), GitError> {
    let Some(summary) = item.summary() else {
        return Ok(());
    };

    let path = bstr_to_pathbuf(item.rela_path())?;
    let entry = entry_or_insert(entries, path);

    match summary {
        WorktreeSummary::Added | WorktreeSummary::IntentToAdd => {
            entry.unstaged = Some(FileStatus::Untracked);
        }
        WorktreeSummary::Modified | WorktreeSummary::TypeChange => {
            entry.unstaged = Some(FileStatus::Modified);
        }
        WorktreeSummary::Removed => {
            entry.unstaged = Some(FileStatus::Deleted);
        }
        WorktreeSummary::Renamed | WorktreeSummary::Copied => {
            entry.unstaged = Some(FileStatus::Renamed);
            if let IndexWorktreeItem::Rewrite { source, .. } = item {
                entry.previous_path = Some(bstr_to_pathbuf(source.rela_path())?);
            }
        }
        WorktreeSummary::Conflict => {
            entry.staged = Some(FileStatus::Conflicted);
            entry.unstaged = Some(FileStatus::Conflicted);
        }
    }
    Ok(())
}

fn entry_or_insert(entries: &mut BTreeMap<PathBuf, FileChange>, path: PathBuf) -> &mut FileChange {
    entries.entry(path.clone()).or_insert_with(|| FileChange {
        path,
        previous_path: None,
        staged: None,
        unstaged: None,
        diff: FileDiff::Pending,
    })
}

fn bstr_to_pathbuf(rela_path: &BStr) -> Result<PathBuf, GitError> {
    gix::path::from_bstr(rela_path)
        .map(std::borrow::Cow::into_owned)
        .map_err(|err| GitError::BackendFailure {
            message: "Encountered a repository path that cannot be represented on this OS."
                .to_owned(),
            detail: err.to_string(),
        })
}
