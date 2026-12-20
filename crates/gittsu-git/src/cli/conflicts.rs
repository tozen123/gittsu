//! Explicit, single-file conflict handling. Never write the working copy.
use super::{
    CliGitOperations, GixGitBackend, git_path, pathspec_input, reserve_index, runner, stale,
};
use crate::{diff::MAX_DIFF_FILE_BYTES, review::commit_review};
use gittsu_core::{CommitReview, GitError, OperationContext, RepositorySummary};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

fn invalid(reason: &str) -> GitError {
    GitError::InvalidInput {
        reason: reason.into(),
    }
}

pub(super) fn guard_paths(repo: &RepositorySummary, paths: &[PathBuf]) -> Result<(), GitError> {
    // Preserve the command runner's stale-checkout contract before inspecting paths.
    let (git, _) = GixGitBackend::open_worktree_repo(&repo.path).map_err(|_| stale())?;
    let index = git.index_or_empty().map_err(|_| stale())?;
    for entry in index.entries().iter().filter(|e| e.stage_raw() != 0) {
        let conflict = crate::bstr_to_pathbuf(entry.path(&index))?;
        if paths.iter().any(|path| conflict.starts_with(path)) {
            return Err(invalid("Select the conflicted file and use Mark resolved."));
        }
    }
    Ok(())
}

fn checked_file(
    repo: &RepositorySummary,
    path: &Path,
    review: CommitReview,
) -> Result<PathBuf, GitError> {
    let (git, root) = GixGitBackend::open_worktree_repo(&repo.path)?;
    if commit_review(&git, &root)? != review {
        return Err(stale());
    }
    let key = git_path(path)?;
    let index = git.index().map_err(|_| stale())?;
    let mut found = false;
    for entry in index.entries().iter().filter(|e| e.path(&index) == key) {
        if entry.stage_raw() == 0 {
            return Err(stale());
        }
        if !matches!(entry.mode.bits(), 0o100_644 | 0o100_755) {
            return Err(unsupported());
        }
        found = true;
    }
    if !found {
        return Err(stale());
    }
    let file = root.join(path);
    if !file.is_file() || fs::canonicalize(&file).map_err(|_| unsupported())? != file {
        return Err(unsupported());
    }
    Ok(file)
}

fn unsupported() -> GitError {
    invalid(
        "Only regular text files up to 1 MiB are supported. Resolve other conflicts with Git and refresh.",
    )
}

pub(super) fn open(
    repo: &RepositorySummary,
    path: &Path,
    review: CommitReview,
    editor: &Path,
    ctx: &OperationContext,
) -> Result<(), GitError> {
    let file = checked_file(repo, path, review)?;
    let unavailable =
        || invalid("Choose a trusted installed IDE executable outside this checkout.");
    let editor = fs::canonicalize(editor).map_err(|_| unavailable())?;
    if !editor.is_file()
        || editor.starts_with(&repo.path)
        || !editor
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err(unavailable());
    }
    if ctx.cancel.is_cancelled() {
        return Err(GitError::OperationCancelled);
    }
    Command::new(&editor)
        .current_dir(editor.parent().ok_or_else(unavailable)?)
        .arg(runner::command_path(file)?)
        .spawn()
        .map_err(|_| unavailable())?;
    Ok(())
}

fn saved_text(file: &Path, width: usize) -> Result<Vec<u8>, GitError> {
    let mut bytes = Vec::new();
    fs::File::open(file)
        .map_err(|_| unsupported())?
        .take(MAX_DIFF_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unsupported())?;
    check_text(&bytes, width)?;
    Ok(bytes)
}

fn check_text(bytes: &[u8], width: usize) -> Result<(), GitError> {
    if bytes.len() as u64 > MAX_DIFF_FILE_BYTES || bytes.contains(&0) {
        return Err(unsupported());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| unsupported())?;
    if text.trim_start_matches('\u{feff}').lines().any(|line| {
        let line = line.trim();
        let Some(&marker) = line.as_bytes().first() else {
            return false;
        };
        if !matches!(marker, b'<' | b'>' | b'=' | b'|') {
            return false;
        }
        let rest = line.trim_start_matches(char::from(marker));
        line.len() - rest.len() >= width
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    }) {
        return Err(invalid(
            "Conflict markers remain. Remove them in your IDE and save before marking resolved.",
        ));
    }
    Ok(())
}

pub(super) fn resolve(
    ops: &CliGitOperations,
    repo: &RepositorySummary,
    path: &Path,
    review: CommitReview,
    ctx: &OperationContext,
) -> Result<(), GitError> {
    let (git, _) = GixGitBackend::open_worktree_repo(&repo.path)?;
    let index = git.index_path();
    let lock = reserve_index(&index)?;
    let file = checked_file(repo, path, review)?;
    // Git allows a per-path marker width, including widths shorter than seven.
    let attr = ops
        .command("check conflict markers", &repo.path)
        .args(["check-attr", "-z", "conflict-marker-size", "--"])
        .arg(path)
        .run(ctx)?;
    let value = attr.stdout.split(|b| *b == 0).nth(2).ok_or_else(stale)?;
    let width = std::str::from_utf8(value)
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(7)
        .min(7);
    let saved = saved_text(&file, width)?;
    let private = ops
        .clone()
        .with_environment([("GIT_INDEX_FILE", runner::command_path(lock.to_path_buf())?)]);
    private
        .command("resolve conflict", &repo.path)
        .args(["add", "--pathspec-from-file=-", "--pathspec-file-nul"])
        .stdin(pathspec_input(&[path.to_path_buf()])?)
        .run(ctx)?;
    // Inspect the actual filtered stage-zero blob before publishing the private index.
    let out = private
        .command("check resolution", &repo.path)
        .args(["ls-files", "--stage", "-z", "--"])
        .arg(path)
        .run(ctx)?;
    let record = out.stdout.strip_suffix(&[0]).ok_or_else(stale)?;
    let mut record = record.splitn(2, |b| *b == b'\t');
    let fields = record.next().ok_or_else(stale)?;
    let name = record.next().ok_or_else(stale)?;
    if name != git_path(path)?.as_slice() {
        return Err(stale());
    }
    let fields = std::str::from_utf8(fields).map_err(|_| stale())?;
    let mut parts = fields.split(' ');
    if !matches!(parts.next(), Some("100644" | "100755")) {
        return Err(unsupported());
    }
    let id =
        gix::ObjectId::from_hex(parts.next().ok_or_else(stale)?.as_bytes()).map_err(|_| stale())?;
    if parts.next() != Some("0") {
        return Err(stale());
    }
    let header = git.find_header(id).map_err(|_| stale())?;
    if header.size() > MAX_DIFF_FILE_BYTES {
        return Err(unsupported());
    }
    check_text(&git.find_blob(id).map_err(|_| stale())?.data, width)?;
    if saved_text(&checked_file(repo, path, review)?, width)? != saved {
        return Err(stale());
    }
    if ctx.cancel.is_cancelled() {
        return Err(GitError::OperationCancelled);
    }
    lock.persist(&index).map_err(|_| stale())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_partial_diff3_markers_and_unsupported_text() {
        for text in [
            "\u{feff}<<<<<<< HEAD\r\n",
            "||||||| base",
            "=======\r\n",
            "  >>>>>>>> other",
        ] {
            assert!(check_text(text.as_bytes(), 7).is_err());
        }
        assert!(check_text(b"<<< ours", 3).is_err());
        assert!(check_text(b"code << 1\nkeep ======= in text", 7).is_ok());
        assert!(check_text(&[0xff], 7).is_err());
        assert!(check_text(&vec![b'x'; 1_048_577], 7).is_err());
    }
}
