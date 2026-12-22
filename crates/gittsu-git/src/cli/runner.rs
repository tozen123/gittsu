//! Pipe drainage, bounded diagnostics, progress and child process lifetime.
use super::{CliGitOperations, MAX_DIAGNOSTIC_BYTES, classify_failure, hide_console_window};
use gittsu_core::{CancellationToken, GitError, OperationContext, OperationProgress, ProgressSink};
use std::{
    collections::VecDeque,
    ffi::{OsStr, OsString},
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

const CANCEL_INTERVAL: Duration = Duration::from_millis(40);

// The runner takes any piped stdin before waiting. On Windows the process
// handle signals exit immediately, even during a long timeout.
#[cfg(windows)]
fn wait_for_exit(child: &mut Child, timeout: Duration) -> std::io::Result<Option<ExitStatus>> {
    wait_timeout::ChildExt::wait_timeout(child, timeout)
}

// Keep portable polling without installing a process-wide SIGCHLD handler.
#[cfg(not(windows))]
fn wait_for_exit(child: &mut Child, timeout: Duration) -> std::io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = child.try_wait()?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if status.is_some() || remaining.is_zero() {
            return Ok(status);
        }
        std::thread::sleep(remaining.min(CANCEL_INTERVAL));
    }
}

pub(super) fn version_output(program: &std::path::Path) -> Result<String, GitError> {
    let failed = || GitError::GitUnavailable {
        detail: "Git did not report a usable version within two seconds.".into(),
    };
    let mut command = Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console_window(&mut command);
    let mut child = command.spawn().map_err(|_| failed())?;
    let stdout = child.stdout.take().ok_or_else(failed)?;
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut version = String::new();
        let result = stdout
            .take(512)
            .read_to_string(&mut version)
            .map(|_| version);
        let _ = send.send(result);
    });
    let timeout = Duration::from_secs(2);
    let deadline = Instant::now() + timeout;
    match wait_for_exit(&mut child, timeout) {
        Ok(Some(status)) if status.success() => {}
        Ok(Some(_)) => return Err(failed()),
        Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed());
        }
    }
    let output = receive
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| failed())?
        .map_err(|_| failed())?;
    Ok(output.trim().to_owned())
}

/// Captured output of a successful command.
pub(super) struct CommandOutput {
    pub(super) stdout: Vec<u8>,
}

pub(super) struct GitCommand<'a> {
    pub(super) ops: &'a CliGitOperations,
    pub(super) operation: &'static str,
    pub(super) cwd: PathBuf,
    pub(super) args: Vec<OsString>,
    pub(super) stdin: Option<Vec<u8>>,
    pub(super) expected_review: Option<gittsu_core::CommitReview>,
}

// Git for Windows does not accept verbatim paths in its repository environment.
pub(super) fn command_path(path: PathBuf) -> Result<PathBuf, GitError> {
    {
        let native = path.to_str().ok_or_else(crate::review::stale)?;
        if let Some(unc) = native.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!(r"\\{unc}")));
        }
        if let Some(drive) = native.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(drive));
        }
    }
    Ok(path)
}

impl GitCommand<'_> {
    pub(super) fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_os_string());
        self
    }

    pub(super) fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_os_string()));
        self
    }

    pub(super) fn stdin(mut self, input: Vec<u8>) -> Self {
        self.stdin = Some(input);
        self
    }

    fn build(&self) -> Result<Command, GitError> {
        let mut command = Command::new(&self.ops.git.program);
        command
            .current_dir(&self.cwd)
            .args(["-c", "core.quotepath=false", "-c", "color.ui=never"])
            .args(&self.args)
            // A parent Git process must not redirect a write to its own worktree or index.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_PREFIX")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("GIT_PAGER", "cat")
            .env("LC_ALL", "C")
            .env("LANGUAGE", "C")
            .envs(self.ops.environment.iter().map(|(k, v)| (k, v)))
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console_window(&mut command);
        if self.operation != "clone" {
            let (repo, root) = crate::GixGitBackend::open_worktree_repo(&self.cwd)?;
            let git = std::fs::canonicalize(repo.git_dir()).map_err(|_| crate::review::stale())?;
            if let Some(review) = self.expected_review
                && crate::review::commit_review(&repo, &root)? != review
            {
                return Err(crate::review::stale());
            }
            command
                .env("GIT_DIR", command_path(git)?)
                .env("GIT_WORK_TREE", command_path(root)?);
        }
        Ok(command)
    }

    pub(super) fn run(self, ctx: &OperationContext) -> Result<CommandOutput, GitError> {
        if ctx.cancel.is_cancelled() {
            return Err(GitError::OperationCancelled);
        }
        // A removed nested checkout must never let Git walk upward to another worktree.
        if self.operation != "clone"
            && !self
                .cwd
                .join(".git")
                .try_exists()
                .map_err(|_| crate::review::stale())?
        {
            return Err(crate::review::stale());
        }
        tracing::debug!(operation = self.operation, "running git");
        let mut child = self
            .build()?
            .spawn()
            .map_err(|err| GitError::GitUnavailable {
                detail: format!("Could not start Git: {err}"),
            })?;

        // Each pipe holds one sender until it finishes. The last drop wakes the
        // waiter immediately, even when a worker unwinds.
        let (pipes, drained) = mpsc::channel::<()>();
        let stdin_writer = self.stdin.and_then(|input| {
            child.stdin.take().map(|mut pipe| {
                pipe_worker(&pipes, move || {
                    // A broken pipe means Git exited early; its exit status reports why.
                    let _ = pipe.write_all(&input);
                })
            })
        });
        let stdout_reader = child
            .stdout
            .take()
            .map(|mut pipe| pipe_worker(&pipes, move || read_bounded(&mut pipe)));
        let stderr_log = Arc::new(Mutex::new(StderrLog::default()));
        let stderr_reader = child.stderr.take().map(|pipe| {
            let log = Arc::clone(&stderr_log);
            let progress = Arc::clone(&ctx.progress);
            pipe_worker(&pipes, move || read_stderr(pipe, &log, &progress))
        });

        drop(pipes);
        let status = wait_or_cancel(&mut child, &ctx.cancel);
        if self.operation == "commit"
            && self.expected_review.is_some()
            && !matches!(&status, Ok(Some(exit)) if exit.code().is_some())
        {
            return Err(GitError::CommitUncertain);
        }
        let Some(status) = status? else {
            // Cancelled: helper processes may keep pipes open, so readers are not joined.
            return Err(GitError::OperationCancelled);
        };
        // A hook may retain inherited descriptors after the parent exits.
        let deadline = Instant::now() + Duration::from_secs(2);
        while drained.recv_timeout(
            deadline
                .saturating_duration_since(Instant::now())
                .min(CANCEL_INTERVAL),
        ) == Err(mpsc::RecvTimeoutError::Timeout)
        {
            if Instant::now() >= deadline || ctx.cancel.is_cancelled() {
                if status.success() {
                    return Ok(CommandOutput { stdout: Vec::new() });
                }
                return Err(GitError::CommandFailed {
                    operation: self.operation,
                    message: "Git stopped before diagnostics finished. Verify repository status."
                        .into(),
                    detail: String::new(),
                });
            }
        }
        join_quietly(stdin_writer);
        join_quietly(stderr_reader);
        let stdout = stdout_reader
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default();
        if status.success() {
            return Ok(CommandOutput { stdout });
        }
        let stderr = stderr_log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .text();

        let stdout_text = String::from_utf8_lossy(&stdout).into_owned();
        let mut detail = stderr.trim().to_owned();
        if !stdout_text.trim().is_empty() {
            if !detail.is_empty() {
                detail.push('\n');
            }
            detail.push_str(stdout_text.trim());
        }
        Err(classify_failure(self.operation, &detail))
    }
}

fn pipe_worker<T: Send + 'static>(
    pipes: &mpsc::Sender<()>,
    work: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    let guard = pipes.clone();
    std::thread::spawn(move || {
        let _guard = guard;
        work()
    })
}

fn read_bounded(mut pipe: impl Read) -> Vec<u8> {
    let mut tail = StderrLog::default();
    let mut buf = [0; 4096];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        tail.push(&buf[..n]);
    }
    tail.bytes.into()
}

fn join_quietly<T>(handle: Option<JoinHandle<T>>) {
    if let Some(handle) = handle {
        let _ = handle.join();
    }
}

/// Waits for `child`; returns `Ok(None)` after killing it on cancellation.
fn wait_or_cancel(
    child: &mut Child,
    cancel: &CancellationToken,
) -> Result<Option<ExitStatus>, GitError> {
    loop {
        let timeout = if cancel.is_cancelled() {
            Duration::ZERO
        } else {
            CANCEL_INTERVAL
        };
        match wait_for_exit(child, timeout) {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(err) => {
                return Err(GitError::CommandFailed {
                    operation: "git",
                    message: "Lost track of the running Git process.".to_owned(),
                    detail: err.to_string(),
                });
            }
        }
        if cancel.is_cancelled() {
            let killed = child.kill().is_ok();
            let status = child.wait().map_err(|_| GitError::CommandFailed {
                operation: "cancel",
                message: "Could not confirm Git stopped. Verify its status before retrying.".into(),
                detail: String::new(),
            })?;
            return Ok((!killed || status.success()).then_some(status));
        }
    }
}

#[derive(Default)]
struct StderrLog {
    bytes: VecDeque<u8>,
}

impl StderrLog {
    fn push(&mut self, chunk: &[u8]) {
        let tail = &chunk[chunk.len().saturating_sub(MAX_DIAGNOSTIC_BYTES)..];
        let excess = (self.bytes.len() + tail.len()).saturating_sub(MAX_DIAGNOSTIC_BYTES);
        self.bytes.drain(..excess);
        self.bytes.extend(tail);
    }

    /// Diagnostic text with progress redraws (`\r`) collapsed to their final state.
    fn text(&mut self) -> String {
        String::from_utf8_lossy(self.bytes.make_contiguous())
            .split('\n')
            .map(|line| {
                line.rsplit('\r')
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("")
            })
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn read_stderr(mut pipe: impl Read, log: &Mutex<StderrLog>, progress: &ProgressSink) {
    let mut buffer = [0_u8; 4096];
    let mut pending = Vec::new();
    let mut last: Option<OperationProgress> = None;
    loop {
        let read = match pipe.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let chunk = &buffer[..read];
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(chunk);
        for &byte in chunk {
            if byte == b'\r' || byte == b'\n' {
                if let Some(update) = parse_progress_line(&String::from_utf8_lossy(&pending))
                    && last.as_ref() != Some(&update)
                {
                    progress(update.clone());
                    last = Some(update);
                }
                pending.clear();
            } else if pending.len() < 4096 {
                pending.push(byte);
            }
        }
    }
}

/// Parses a Git progress line such as `Receiving objects:  45% (450/1000), 1.2 MiB`
/// or `remote: Counting objects: 10% (1/10)` into a phase and percentage.
#[must_use]
pub fn parse_progress_line(line: &str) -> Option<OperationProgress> {
    let line = line.trim();
    let line = line.strip_prefix("remote:").map_or(line, str::trim);
    if line.starts_with("Cloning into ") {
        return Some(OperationProgress {
            phase: "Cloning".to_owned(),
            percent: None,
        });
    }
    let (phase, rest) = line.split_once(':')?;
    let phase = phase.trim();
    if phase.is_empty()
        || phase.len() > 40
        || !phase.chars().all(|c| c.is_ascii_alphabetic() || c == ' ')
    {
        return None;
    }
    let percent_end = rest.find('%')?;
    let digits = rest[..percent_end].trim();
    let percent: u8 = digits.parse().ok().filter(|p| *p <= 100)?;
    Some(OperationProgress {
        phase: phase.to_owned(),
        percent: Some(percent),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn process_exit_wakes_a_bounded_wait() -> std::io::Result<()> {
        let mut command = Command::new("git");
        hide_console_window(&mut command);
        let mut child = command
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        // Hold Git at EOF until we have exercised a cancellation interval.
        let input = child.stdin.take();
        assert!(wait_for_exit(&mut child, CANCEL_INTERVAL)?.is_none());
        drop(input);

        // Exaggerate the interval so this detects sleeping for the entire
        // timeout without depending on sub-40 ms scheduling in CI.
        let start = Instant::now();
        let status = wait_for_exit(&mut child, Duration::from_secs(5))?;
        assert!(status.is_some_and(|exit| exit.success()));
        assert!(start.elapsed() < Duration::from_secs(3));
        Ok(())
    }

    #[test]
    fn completed_success_wins_over_late_cancellation() -> std::io::Result<()> {
        let mut command = Command::new("git");
        hide_console_window(&mut command);
        let mut child = command.arg("--version").stdout(Stdio::null()).spawn()?;
        assert!(child.wait()?.success());
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            matches!(wait_or_cancel(&mut child, &cancel), Ok(Some(status)) if status.success())
        );
        Ok(())
    }

    #[test]
    fn output_is_bounded_even_without_newlines() {
        let huge = vec![b'x'; MAX_DIAGNOSTIC_BYTES * 4];
        assert_eq!(read_bounded(huge.as_slice()).len(), MAX_DIAGNOSTIC_BYTES);
        let log = Mutex::new(StderrLog::default());
        let sink: ProgressSink = Arc::new(|_| {});
        read_stderr(huge.as_slice(), &log, &sink);
        assert_eq!(
            log.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .bytes
                .len(),
            MAX_DIAGNOSTIC_BYTES
        );
    }
    #[test]
    fn stderr_log_collapses_progress_redraws() {
        let mut log = StderrLog::default();
        log.push(b"Receiving objects:  10%\rReceiving objects: 100%, done.\nfatal: boom\n");
        assert_eq!(log.text(), "Receiving objects: 100%, done.\nfatal: boom");
    }

    #[test]
    fn diagnostic_tail_preserves_order_across_wraps() {
        let mut log = StderrLog::default();
        log.push(&vec![b'a'; MAX_DIAGNOSTIC_BYTES * 2]);
        for _ in 0..103 {
            log.push(b"xyz");
        }
        let expected = "a".repeat(MAX_DIAGNOSTIC_BYTES - 309) + &"xyz".repeat(103);
        assert_eq!(log.text(), expected);
    }
}
