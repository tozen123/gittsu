//! Exact identities shared between read and mutation paths.
use std::fs;
use std::path::{Component, Path};

use gittsu_core::{DiffSide, FileChange, FileStatus, GitError};
use gix::bstr::{BString, ByteSlice};
use sha2::{Digest, Sha256};

pub(crate) fn stale() -> GitError {
    GitError::StaleContent {
        reason: "The repository or files changed. Refresh and review the changes again.".into(),
    }
}

pub(crate) fn git_path(path: &Path) -> Result<BString, GitError> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(stale());
    }
    let raw = gix::path::into_bstr(path).map_err(|_| stale())?;
    if raw.contains(&0) {
        return Err(stale());
    }
    Ok(gix::path::to_unix_separators_on_windows(raw).into_owned())
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

/// Hash entries instead of index stat data, which Git can refresh without restaging.
pub(crate) fn commit_review(
    repo: &gix::Repository,
    root: &Path,
) -> Result<gittsu_core::CommitReview, GitError> {
    let head = repo.head().map_err(|_| stale())?;
    let mut hash = Sha256::new();
    field(&mut hash, root.as_os_str().as_encoded_bytes());
    field(&mut hash, repo.git_dir().as_os_str().as_encoded_bytes());
    hash.update([u8::from(head.is_unborn()), u8::from(head.is_detached())]);
    if let Some(name) = head.referent_name() {
        field(&mut hash, name.as_bstr());
    }
    if let Some(id) = head.id() {
        field(&mut hash, id.detach().as_slice());
    }
    let index = repo.index_or_empty().map_err(|_| stale())?;
    for entry in index.entries() {
        field(&mut hash, entry.path(&index));
        hash.update(entry.stage_raw().to_le_bytes());
        hash.update(entry.mode.bits().to_le_bytes());
        field(&mut hash, entry.id.as_slice());
    }
    Ok(gittsu_core::CommitReview(hash.finalize().into()))
}

pub(crate) fn hunk_review(
    repo: &gix::Repository,
    path: &Path,
    side: DiffSide,
    before: &[u8],
    after: &[u8],
) -> Result<([u8; 32], u32), GitError> {
    let rel = git_path(path)?;
    let index = repo.index().map_err(|_| stale())?;
    let entry = index.entry_by_path(rel.as_bstr()).ok_or_else(stale)?;
    if entry.stage_raw() != 0 {
        return Err(stale());
    }
    let mode = entry.mode.bits();
    let mut hash = Sha256::new();
    field(&mut hash, repo.git_dir().as_os_str().as_encoded_bytes());
    field(&mut hash, &rel);
    hash.update([u8::from(side == DiffSide::Staged)]);
    hash.update(mode.to_le_bytes());
    hash.update(entry.id.as_slice());
    field(&mut hash, before);
    field(&mut hash, after);
    Ok((hash.finalize().into(), mode))
}

fn hash_file(hash: &mut Sha256, path: &Path) -> Result<(), GitError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            hash.update([0]);
            return Ok(());
        }
        Err(_) => return Err(stale()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        hash.update(meta.permissions().mode().to_le_bytes());
    }
    if meta.is_symlink() {
        hash.update([1]);
        field(
            hash,
            fs::read_link(path)
                .map_err(|_| stale())?
                .as_os_str()
                .as_encoded_bytes(),
        );
    } else if meta.is_file() {
        hash.update([2]);
        hash.update(meta.len().to_le_bytes());
        let mut file = fs::File::open(path).map_err(|_| stale())?;
        let mut buf = [0u8; 16 * 1024];
        loop {
            use std::io::Read;
            let count = file.read(&mut buf).map_err(|_| stale())?;
            if count == 0 {
                break;
            }
            hash.update(&buf[..count]);
        }
    } else {
        return Err(GitError::InvalidInput { reason: "Discard works only on individual files. Review directories and submodules separately.".into() });
    }
    Ok(())
}

pub(crate) fn discard_review(
    repo: &gix::Repository,
    root: &Path,
    changes: &[FileChange],
) -> Result<[u8; 32], GitError> {
    let mut hash = Sha256::new();
    field(&mut hash, root.as_os_str().as_encoded_bytes());
    hash_file(&mut hash, &repo.index_path())?;
    let current = crate::read_status_changes(repo)?;
    for change in changes {
        let pos = current
            .binary_search_by(|c| c.path.cmp(&change.path))
            .map_err(|_| stale())?;
        let actual = &current[pos];
        if actual.unstaged != change.unstaged
            || actual.staged != change.staged
            || actual.previous_path != change.previous_path
            || matches!(actual.unstaged, None | Some(FileStatus::Conflicted))
        {
            return Err(stale());
        }
        for rel in std::iter::once(&change.path).chain(&change.previous_path) {
            field(&mut hash, &git_path(rel)?);
            let file = root.join(rel);
            let parent = file.parent().ok_or_else(stale)?;
            if parent.exists() && fs::canonicalize(parent).map_err(|_| stale())? != parent {
                return Err(stale());
            }
            hash_file(&mut hash, &file)?;
        }
    }
    Ok(hash.finalize().into())
}
