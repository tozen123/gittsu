mod changes;
mod context_menu;
mod filters;
mod find;
mod github;
mod history;
mod live;
mod loading;
mod navigation;
mod operations;
mod syntax;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use gittsu_core::mock::{MockGitBackend, MockGitOperations, MockOperationCall};
use gittsu_core::{
    BranchInfo, BranchKind, BranchSummary, CommitHistory, CommitMessage, DiffHunk, DiffLine,
    DiffLineKind, LoadState,
};
use gpui::{Focusable, TestAppContext, VisualTestContext};

use super::*;
use crate::default_keybindings;

fn make_change(path: &str, diff: FileDiff) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        previous_path: None,
        staged: None,
        unstaged: Some(FileStatus::Modified),
        diff,
    }
}

fn make_snapshot(id: &str, name: &str, files: &[&str]) -> RepositorySnapshot {
    RepositorySnapshot {
        commit_review: Some(gittsu_core::CommitReview([0; 32])),
        summary: RepositorySummary {
            id: RepositoryId::new(id),
            name: name.to_owned(),
            path: PathBuf::from(format!("/virtual/{name}")),
        },
        branch: BranchInfo::named("main", None, 0, 0),
        changes: Arc::from(
            files
                .iter()
                .map(|path| {
                    make_change(
                        path,
                        FileDiff::Unavailable {
                            reason: "test".to_owned(),
                        },
                    )
                })
                .collect::<Vec<_>>(),
        ),
        history: CommitHistory::Available(Arc::from(Vec::new())),
    }
}

struct SequencedBackend {
    discovery: Option<RepositorySummary>,
    discoveries: AtomicUsize,
    roots: Mutex<Vec<RepositorySummary>>,
    diff_reads: AtomicUsize,
    signals: Mutex<Vec<gittsu_core::ChangeSignal>>,
    responses: Mutex<Vec<Result<RepositorySnapshot, GitError>>>,
}

impl SequencedBackend {
    fn new(responses: Vec<Result<RepositorySnapshot, GitError>>) -> Self {
        Self {
            discovery: None,
            discoveries: AtomicUsize::default(),
            roots: Mutex::default(),
            responses: Mutex::new(responses),
            signals: Mutex::default(),
            diff_reads: AtomicUsize::default(),
        }
    }
}

impl GitBackend for SequencedBackend {
    fn watch_repository(
        &self,
        _: &RepositorySummary,
        signal: gittsu_core::ChangeSignal,
    ) -> Result<Option<gittsu_core::RepositoryWatch>, GitError> {
        self.signals.lock().expect("lock").push(signal);
        Ok(Some(Box::new(())))
    }

    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        self.discoveries.fetch_add(1, Ordering::SeqCst);
        self.discovery
            .clone()
            .ok_or_else(|| GitError::RepositoryNotFound {
                path: path.to_path_buf(),
            })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        self.roots.lock().expect("roots").push(summary.clone());
        let mut guard = self.responses.lock().expect("lock poisoned");
        if guard.is_empty() {
            return Err(GitError::RepositoryNotFound {
                path: summary.path.clone(),
            });
        }
        guard.remove(0)
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        self.diff_reads.fetch_add(1, Ordering::SeqCst);
        Ok(FileDiff::Unavailable {
            reason: "test".to_owned(),
        })
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        Ok(CommitDetail {
            statuses: Arc::from([]),
            previews: Arc::from([]),
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Unavailable {
                reason: "test".to_owned(),
            },
        })
    }
}

struct CountingBackend {
    alpha: RepositorySnapshot,
    beta: RepositorySnapshot,
    alpha_calls: Arc<AtomicUsize>,
    beta_calls: Arc<AtomicUsize>,
}

impl GitBackend for CountingBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        Err(GitError::RepositoryNotFound {
            path: path.to_path_buf(),
        })
    }

    fn load_snapshot(&self, summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        if summary.id == self.alpha.summary.id {
            self.alpha_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.alpha.clone())
        } else {
            self.beta_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.beta.clone())
        }
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        Ok(FileDiff::Unavailable {
            reason: "test".to_owned(),
        })
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        Ok(CommitDetail {
            statuses: Arc::from([]),
            previews: Arc::from([]),
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Unavailable {
                reason: "test".to_owned(),
            },
        })
    }
}

struct LazyDiffBackend {
    snapshot: RepositorySnapshot,
    diff_calls: Arc<AtomicUsize>,
    commit_calls: Arc<AtomicUsize>,
}

impl GitBackend for LazyDiffBackend {
    fn discover_repository(&self, path: &Path) -> Result<RepositorySummary, GitError> {
        if path == self.snapshot.summary.path {
            Ok(self.snapshot.summary.clone())
        } else {
            Err(GitError::RepositoryNotFound {
                path: path.to_path_buf(),
            })
        }
    }

    fn load_snapshot(&self, _summary: &RepositorySummary) -> Result<RepositorySnapshot, GitError> {
        Ok(self.snapshot.clone())
    }

    fn load_file_diff(
        &self,
        _summary: &RepositorySummary,
        _change: &FileChange,
        _side: DiffSide,
    ) -> Result<FileDiff, GitError> {
        self.diff_calls.fetch_add(1, Ordering::SeqCst);
        Ok(FileDiff::unified(Arc::from(vec![DiffHunk {
            header: "@@ -1,1 +1,1 @@".to_owned(),
            lines: Arc::from(vec![DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                content: "loaded on demand".to_owned(),
            }]),
        }])))
    }

    fn load_branches(
        &self,
        _summary: &RepositorySummary,
    ) -> Result<Vec<gittsu_core::BranchSummary>, GitError> {
        Ok(Vec::new())
    }

    fn load_commit_detail(
        &self,
        _summary: &RepositorySummary,
        commit_id: &str,
    ) -> Result<CommitDetail, GitError> {
        self.commit_calls.fetch_add(1, Ordering::SeqCst);
        let hunk = |text: &str| DiffHunk {
            header: "@@ -0,0 +1 @@".into(),
            lines: Arc::from([DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                content: text.to_owned(),
            }]),
        };
        Ok(CommitDetail {
            statuses: Arc::from([FileStatus::Added, FileStatus::Modified]),
            previews: Arc::from([
                FileDiff::unified(Arc::from([hunk("first")])),
                FileDiff::unified(Arc::from([hunk("second")])),
            ]),
            commit_id: commit_id.to_owned(),
            changed_files: Arc::from([PathBuf::from("src/lib.rs"), PathBuf::from("tests/lib.rs")]),
            diff: FileDiff::unified(Arc::from([hunk("first"), hunk("second")])),
        })
    }
}

fn workspace_with_operations(
    cx: &mut TestAppContext,
    backend: MockGitBackend,
    services: WorkspaceServices,
) -> (
    gpui::Entity<WorkspaceView>,
    Arc<MockGitOperations>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.bind_keys(default_keybindings());
        cx.bind_keys(gittsu_ui::text_input::keybindings());
    });
    let ops = Arc::new(MockGitOperations::new());
    let services = WorkspaceServices {
        git_operations: Some(Arc::clone(&ops) as Arc<dyn GitOperations>),
        ..services
    };
    let repos = backend.repositories().to_vec();
    let backend = Arc::new(backend);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkspaceView::with_services(backend, repos, services, window, cx)
    });
    cx.run_until_parked();
    (view, ops, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("selector should render");
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

// Includes GPUI layout and test dispatcher work, excludes native GPU presentation.
fn profile_scroll(
    view: &gpui::Entity<WorkspaceView>,
    cx: &mut VisualTestContext,
    label: &str,
    rows: usize,
    handle: fn(&WorkspaceView) -> &UniformListScrollHandle,
) {
    let mut samples = Vec::with_capacity(60);
    for step in 1..=60 {
        let start = std::time::Instant::now();
        view.update(cx, |ws, cx| {
            handle(ws).scroll_to_item(rows * step / 60 - 1, gpui::ScrollStrategy::Bottom);
            cx.notify();
        });
        cx.run_until_parked();
        samples.push(start.elapsed().as_micros());
    }
    samples.sort_unstable();
    println!(
        "Headless {label}, {rows} rows, 60 updates, median {} us, p95 {} us",
        samples[30], samples[56]
    );
}
