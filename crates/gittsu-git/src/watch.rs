//! Native events are invalidation hints. Only a fresh Git read decides repository state.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use gittsu_core::{ChangeSignal, GitError, RepositoryWatch};
use gix::bstr::ByteSlice;
use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use crate::GixGitBackend;

const QUIET: Duration = Duration::from_millis(150);
const DEADLINE: Duration = Duration::from_millis(900);
const FILTER_CHUNK: usize = 256;
// Bounded slack while the worker checks a chunk against Git's ignore rules.
const MAX_PATHS: usize = FILTER_CHUNK * 16;

struct Roots {
    work: PathBuf,
    git: PathBuf,
    common: PathBuf,
}

impl Roots {
    fn record(&self, batch: &mut Batch, event: Event) -> bool {
        if event.need_rescan() || event.paths.is_empty() {
            batch.full = true;
            return true;
        }
        let mut dirty = false;
        for path in event.paths {
            if let Ok(rel) = path
                .strip_prefix(&self.git)
                .or_else(|_| path.strip_prefix(&self.common))
            {
                if rel.starts_with("objects")
                    || rel.starts_with("logs")
                    || rel.starts_with("worktrees")
                    || rel.extension().is_some_and(|s| s == "lock")
                    || rel == Path::new("COMMIT_EDITMSG")
                {
                    continue;
                }
                batch.full = true;
            } else if let Ok(rel) = path.strip_prefix(&self.work) {
                if rel.as_os_str().is_empty()
                    || rel == Path::new(".git")
                    || rel.file_name().is_some_and(|name| {
                        name.as_encoded_bytes()
                            .eq_ignore_ascii_case(b".gitattributes")
                            || name.as_encoded_bytes().eq_ignore_ascii_case(b".gitignore")
                    })
                    || batch.paths.len() >= MAX_PATHS
                {
                    batch.full = true;
                } else if !batch.full {
                    batch.paths.insert(rel.to_owned());
                }
            } else {
                batch.full = true;
            }
            dirty = true;
        }
        dirty
    }
}

#[derive(Default)]
struct Batch {
    paths: HashSet<PathBuf>,
    full: bool,
    failed: bool,
    last_event: Option<Instant>,
}

impl Batch {
    // Only suppress a burst when Git can prove every path is ignored AND untracked.
    fn relevant(&self, root: &Path) -> Option<bool> {
        if self.full || self.failed {
            return Some(true);
        }
        if self.paths.is_empty() {
            return Some(false);
        }
        let (repo, _) = GixGitBackend::open_worktree_repo(root).ok()?;
        let index = repo.index_or_empty().ok()?;
        let mut ignores = repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .ok()?;
        for path in &self.paths {
            let key = crate::review::git_path(path).ok()?;
            if index.entry_by_path(key.as_bstr()).is_some()
                || index.path_is_directory(key.as_bstr())
            {
                return Some(true);
            }
            let mode = root
                .join(path)
                .is_dir()
                .then_some(gix::index::entry::Mode::DIR);
            if !ignores.at_path(path, mode).ok()?.is_excluded() {
                return Some(true);
            }
        }
        Some(false)
    }
}

struct Subscription {
    stopped: Arc<AtomicBool>,
    wake: mpsc::SyncSender<()>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

fn unavailable(_: impl std::fmt::Display) -> GitError {
    GitError::BackendFailure {
        message: "Native file notifications unavailable. Retrying automatically.".into(),
        detail: String::new(),
    }
}

pub(super) fn subscribe(path: &Path, changed: ChangeSignal) -> Result<RepositoryWatch, GitError> {
    let (repo, work) = GixGitBackend::open_worktree_repo(path)?;
    let roots = Roots {
        git: std::fs::canonicalize(repo.git_dir()).map_err(unavailable)?,
        common: std::fs::canonicalize(repo.common_dir()).map_err(unavailable)?,
        work: work.clone(),
    };
    let mut dirs = vec![work.clone()];
    // A linked worktree's index and shared references can live outside its worktree.
    for dir in [&roots.common, &roots.git] {
        if !dirs.iter().any(|parent| dir.starts_with(parent)) {
            dirs.push(dir.clone());
        }
    }
    let (wake, rx) = mpsc::sync_channel(1);
    let batch = Arc::new(Mutex::new(Batch::default()));
    let stopped = Arc::new(AtomicBool::new(false));
    let subscription = Subscription {
        stopped: stopped.clone(),
        wake: wake.clone(),
    };
    let pending = batch.clone();
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<Event>| {
            let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
            let dirty = if let Ok(event) = result {
                roots.record(&mut state, event)
            } else {
                state.failed = true;
                true
            };
            if dirty {
                state.last_event = Some(Instant::now());
                let _ = wake.try_send(());
            }
        },
        Config::default()
            .with_follow_symlinks(false)
            .with_event_kinds(EventKindMask::CORE),
    )
    .map_err(unavailable)?;
    for dir in dirs {
        watcher
            .watch(&dir, RecursiveMode::Recursive)
            .map_err(unavailable)?;
    }
    // The worker sleeps between events and owns teardown, which can block on native APIs.
    std::thread::Builder::new()
        .name("gittsu-watch".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let start = Instant::now();
                let mut dirty_at = None;
                loop {
                    if stopped.load(Ordering::Acquire) {
                        return;
                    }
                    let wait = QUIET.min(DEADLINE.saturating_sub(start.elapsed()));
                    if wait.is_zero() || rx.recv_timeout(wait).is_err() {
                        break;
                    }
                    // Drain large build bursts before the bounded queue loses detail.
                    // Never hold the native callback lock while consulting the index.
                    let chunk = {
                        let mut state = batch.lock().unwrap_or_else(PoisonError::into_inner);
                        if !state.full && !state.failed && state.paths.len() >= FILTER_CHUNK {
                            Some(std::mem::take(&mut *state))
                        } else {
                            None
                        }
                    };
                    if let Some(chunk) = chunk
                        && chunk.relevant(&work).unwrap_or(true)
                    {
                        dirty_at = chunk.last_event;
                    }
                }
                let current = {
                    let mut state = batch.lock().unwrap_or_else(PoisonError::into_inner);
                    if stopped.load(Ordering::Acquire) {
                        return;
                    }
                    let _ = rx.try_recv();
                    std::mem::take(&mut *state)
                };
                let relevant = current.relevant(&work);
                if dirty_at.is_some() || relevant.unwrap_or(true) {
                    let at = current.last_event.or(dirty_at).unwrap_or_else(Instant::now);
                    let paths = (relevant.is_some()
                        && dirty_at.is_none()
                        && !current.full
                        && !current.failed
                        && !current.paths.is_empty())
                    .then(|| current.paths.into_iter().collect());
                    changed(gittsu_core::ChangeHint { at, paths });
                }
                if current.failed {
                    break;
                }
            }
            drop(watcher);
        })
        .map_err(unavailable)?;
    Ok(Box::new(subscription))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_lost_events_force_unscoped_refresh() {
        let roots = Roots {
            work: "root".into(),
            git: "root/.git".into(),
            common: "root/.git".into(),
        };
        for path in [
            ".git/index",
            "src/.gitattributes",
            ".gitignore",
            ".git/HEAD",
        ] {
            let mut batch = Batch::default();
            assert!(roots.record(&mut batch, Event::default().add_path(roots.work.join(path))));
            assert!(batch.full);
        }
        let mut batch = Batch::default();
        assert!(roots.record(&mut batch, Event::default()));
        assert!(batch.full);
        let mut batch = Batch::default();
        for i in 0..=MAX_PATHS {
            roots.record(
                &mut batch,
                Event::default().add_path(roots.work.join(i.to_string())),
            );
        }
        assert!(batch.full);
        assert_eq!(batch.paths.len(), MAX_PATHS);
    }
}
