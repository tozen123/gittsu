//! Own one event stream per active repository. Coalesce changes while Git is busy.
use super::{
    Context, DialogState, GitBackend, OpenMenu, RepositoryId, RepositorySummary, Task, Window,
    WorkspaceView,
};
use gittsu_core::{ChangeHint, RepositoryWatch};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(super) struct LiveRefresh {
    generation: u64,
    listener: Option<Task<()>>,
    pending: bool,
    pending_paths: Option<Vec<PathBuf>>,
    reading_paths: Option<Vec<PathBuf>>,
    last_read: Option<Instant>,
}

pub(super) struct Stream {
    subscription: Option<RepositoryWatch>,
    events: async_channel::Receiver<ChangeHint>,
}

impl Stream {
    // Register before reading status, so changes during the initial read remain queued.
    pub(super) fn open(backend: &dyn GitBackend, summary: &RepositorySummary) -> Option<Self> {
        let (send, events) = async_channel::bounded(1);
        let signal = Arc::new(move |hint: ChangeHint| {
            if let Err(async_channel::TrySendError::Full(hint)) = send.try_send(hint) {
                // An overwritten event could have touched any input.
                let _ = send.force_send(hint.at.into());
            }
        });
        let subscription = match backend.watch_repository(summary, signal) {
            Ok(None) => return None,
            Ok(Some(guard)) => Some(guard),
            Err(_) => None,
        };
        Some(Self {
            subscription,
            events,
        })
    }
}

impl LiveRefresh {
    fn queue(&mut self, paths: Option<Vec<PathBuf>>) {
        self.pending_paths = if self.pending { None } else { paths };
        self.pending = true;
    }

    pub(super) fn excludes(&self, selected: &Path) -> bool {
        self.reading_paths.as_ref().is_some_and(|paths| {
            !paths.is_empty()
                && paths.iter().all(|path| {
                    // Windows can report alternate case for the same path.
                    // Treat non-ASCII aliases conservatively.
                    selected.components().zip(path.components()).any(|(a, b)| {
                        let a = a.as_os_str().as_encoded_bytes();
                        let b = b.as_os_str().as_encoded_bytes();
                        a.is_ascii() && b.is_ascii() && !a.eq_ignore_ascii_case(b)
                    })
                })
        })
    }

    pub(super) fn begin_read(&mut self, same_repository: bool) -> bool {
        if !same_repository {
            self.generation = self.generation.wrapping_add(1);
            self.listener = None;
        }
        self.pending = false;
        self.pending_paths = None;
        self.reading_paths = None;
        self.last_read = Some(Instant::now());
        self.listener.is_none()
    }
}

impl WorkspaceView {
    pub(super) fn attach_stream(
        &mut self,
        repo: RepositoryId,
        stream: Stream,
        cx: &mut Context<Self>,
    ) {
        let generation = self.live.generation;
        self.live.listener = Some(cx.spawn(async move |this, cx| {
            let Stream {
                subscription,
                events,
            } = stream;
            while let Ok(ChangeHint { at, paths }) = events.recv().await {
                let active = this.update(cx, |view, cx| {
                    if view.live.generation != generation
                        || view.active_repo_id.as_ref() != Some(&repo)
                    {
                        return false;
                    }
                    // A later manual or post-write read already includes this entire burst.
                    if view.live.last_read.is_some_and(|start| at < start) {
                        return true;
                    }
                    view.live.queue(paths);
                    view.drain_changes(cx);
                    true
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
            }
            drop(subscription);
            tracing::warn!("Live notifications stopped. Retrying on a delayed refresh");
            cx.background_executor().timer(RETRY).await;
            let _ = this.update(cx, |view, cx| {
                if view.live.generation == generation && view.active_repo_id.as_ref() == Some(&repo)
                {
                    view.live.listener = None;
                    view.live.queue(None);
                    view.drain_changes(cx);
                }
            });
        }));
    }

    pub(super) fn on_live_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Reconcile missed events (for example network mounts) after returning to the app.
        if window.is_window_active()
            && self.live.listener.is_some()
            && self.dialog.is_none()
            && self
                .live
                .last_read
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.live.queue(None);
            self.drain_changes(cx);
        }
    }

    pub(super) fn drain_changes(&mut self, cx: &mut Context<Self>) {
        // Windows can reactivate the window before the editor picker returns.
        if !self.live.pending
            || self.conflict_editor.choosing
            || self.operation.is_some()
            || self.state.load_state().is_loading()
            // Dialogs that hold user input or a sign-in wait; a reload would close them.
            || matches!(
                self.dialog,
                Some(
                    DialogState::Clone { .. }
                        | DialogState::NewBranch { .. }
                        | DialogState::ConfirmIgnore { .. }
                        | DialogState::AmendCommit { .. }
                        | DialogState::CreateTag { .. }
                        | DialogState::ConfirmCommitAction { .. }
                        | DialogState::GitHubSignIn
                        | DialogState::ConfirmGitHubSignOut
                        | DialogState::Settings { .. }
                )
            )
        {
            return;
        }
        // A discard review must be invalidated, never replayed against the new state.
        if self.is_menu_open(OpenMenu::Branch) {
            self.open_menu = None;
            self.toggle_branch_menu(cx);
        }
        let paths = self.live.pending_paths.take();
        self.load_active_repository(true, cx);
        self.live.reading_paths = paths;
    }
}
