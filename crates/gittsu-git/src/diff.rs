//! Unified diff generation and hunk application with binary and large-file guards,
//! using `gix::diff::blob` on exact bytes.
//!
//! Lines are diffed as raw bytes including their terminators, so the hunks used for
//! display are the very hunks [`apply_hunk_to_index`] splices into new index content.
//! Working-tree files pass through Git's clean filters (`core.autocrlf`, `.gitattributes`
//! `eol`/`text`, `ident`, filter drivers) before comparison, exactly as `git add` would
//! store them, so line-ending conversion never shows up as a change.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::review::{git_path, hunk_review};
use gittsu_core::{
    DiffHunk, DiffLine, DiffLineKind, DiffSide, FileChange, FileDiff, FileStatus, GitError,
};
use gix::bstr::ByteSlice;
use gix::diff::blob::{Algorithm, Hunk, InternedInput, diff_with_slider_heuristics};

/// Maximum single-file size eligible for inline unified diff generation (1 MiB).
pub const MAX_DIFF_FILE_BYTES: u64 = 1_048_576;

/// Number of leading bytes inspected for NUL bytes to detect binary content.
const BINARY_SNIFF_BYTES: usize = 8192;

/// Number of unchanged context lines included above and below each diff hunk.
pub const DEFAULT_CONTEXT_LINES: u32 = 3;

/// The exact content on both sides of one [`DiffSide`] of a file change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideContent {
    /// Both sides fit the inline limit.
    Bytes {
        /// Older side: index (unstaged diff) or `HEAD` (staged diff).
        before: Vec<u8>,
        /// Newer side: cleaned working tree (unstaged diff) or index (staged diff).
        after: Vec<u8>,
    },
    /// One side exceeds [`MAX_DIFF_FILE_BYTES`]; carries its size.
    TooLarge(u64),
}

/// Computes a [`FileDiff`] for one `side` of `change` inside `repo` / `workdir`.
///
/// # Errors
///
/// Returns [`GitError::BackendFailure`] if reading repository objects or worktree files fails.
pub fn load_file_diff(
    repo: &gix::Repository,
    workdir: &Path,
    change: &FileChange,
    side: DiffSide,
) -> Result<FileDiff, GitError> {
    match load_side_content(repo, workdir, change, side)? {
        SideContent::Bytes { before, after } => {
            let mut diff = compute_unified_diff(&before, &after, None);
            let status = match side {
                DiffSide::Staged => change.staged,
                DiffSide::Unstaged => change.unstaged,
            };
            if status == Some(FileStatus::Modified)
                && let FileDiff::Unified { review, .. } = &mut diff
            {
                *review = Some(hunk_review(repo, &change.path, side, &before, &after)?.0);
            }
            Ok(diff)
        }
        SideContent::TooLarge(size_bytes) => Ok(FileDiff::TooLarge {
            size_bytes,
            limit_bytes: MAX_DIFF_FILE_BYTES,
        }),
    }
}

/// Reads the exact `before`/`after` content of one `side` of `change`.
///
/// # Errors
///
/// Returns [`GitError::BackendFailure`] if reading repository objects or worktree files fails.
pub fn load_side_content(
    repo: &gix::Repository,
    workdir: &Path,
    change: &FileChange,
    side: DiffSide,
) -> Result<SideContent, GitError> {
    let (before, after) = match side {
        DiffSide::Unstaged => {
            let Some(status) = change.unstaged else {
                return Ok(empty_content());
            };
            let before = if status == FileStatus::Untracked {
                BlobData::Bytes(Vec::new())
            } else {
                read_index_blob(repo, &change.path)?.unwrap_or(BlobData::Bytes(Vec::new()))
            };
            let after = if status == FileStatus::Deleted {
                BlobData::Bytes(Vec::new())
            } else {
                read_clean_worktree_file(repo, workdir, &change.path)?
            };
            (before, after)
        }
        DiffSide::Staged => {
            let Some(status) = change.staged else {
                return Ok(empty_content());
            };
            let before = if status == FileStatus::Added {
                BlobData::Bytes(Vec::new())
            } else {
                read_head_blob(
                    repo,
                    change.previous_path.as_deref().unwrap_or(&change.path),
                )?
            };
            let after = if status == FileStatus::Deleted {
                BlobData::Bytes(Vec::new())
            } else {
                read_index_blob(repo, &change.path)?.unwrap_or(BlobData::Bytes(Vec::new()))
            };
            (before, after)
        }
    };
    match (before, after) {
        (BlobData::Bytes(before), BlobData::Bytes(after)) => {
            Ok(SideContent::Bytes { before, after })
        }
        (BlobData::TooLarge(byte_len), _) | (_, BlobData::TooLarge(byte_len)) => {
            Ok(SideContent::TooLarge(byte_len))
        }
    }
}

const fn empty_content() -> SideContent {
    SideContent::Bytes {
        before: Vec::new(),
        after: Vec::new(),
    }
}

/// Computes a unified diff from raw `before` and `after` byte slices with binary and size guards.
#[must_use]
pub fn compute_unified_diff(before: &[u8], after: &[u8], header_suffix: Option<&str>) -> FileDiff {
    let max_len = before.len().max(after.len()) as u64;
    if max_len > MAX_DIFF_FILE_BYTES {
        return FileDiff::TooLarge {
            size_bytes: max_len,
            limit_bytes: MAX_DIFF_FILE_BYTES,
        };
    }

    if is_binary_content(before) || is_binary_content(after) {
        return FileDiff::Binary {
            size_bytes: Some(after.len().max(before.len()) as u64),
        };
    }

    let hunks = compute_unified_hunks(before, after, DEFAULT_CONTEXT_LINES, header_suffix);
    FileDiff::unified(Arc::from(hunks))
}

/// Computes structured unified [`DiffHunk`]s for two text slices.
#[must_use]
pub fn compute_unified_hunks(
    before: &[u8],
    after: &[u8],
    context_lines: u32,
    header_suffix: Option<&str>,
) -> Vec<DiffHunk> {
    let input = InternedInput::new(before, after);
    let groups = grouped_hunks(&input, context_lines);
    groups
        .iter()
        .filter_map(|group| build_diff_hunk(&input, group, context_lines, header_suffix))
        .collect()
}

/// Returns new index content with the `hunk_index`-th displayed hunk of the
/// `before` → `after` diff staged ([`DiffSide::Unstaged`]: `before` is the index,
/// `after` the cleaned working tree) or unstaged ([`DiffSide::Staged`]: `before` is
/// `HEAD`, `after` the index).
///
/// # Errors
///
/// Returns [`GitError::StaleContent`] when the hunk no longer exists or its header differs
/// from `expected_header`, and [`GitError::InvalidInput`] for binary content.
pub fn apply_hunk_to_index(
    before: &[u8],
    after: &[u8],
    side: DiffSide,
    hunk_index: usize,
    expected_header: &str,
) -> Result<Vec<u8>, GitError> {
    if is_binary_content(before) || is_binary_content(after) {
        return Err(GitError::InvalidInput {
            reason: "Hunks of binary files cannot be staged individually.".to_owned(),
        });
    }
    let input = InternedInput::new(before, after);
    let groups = grouped_hunks(&input, DEFAULT_CONTEXT_LINES);
    let stale = || GitError::StaleContent {
        reason: format!(
            "Hunk {} (`{expected_header}`) no longer matches the file.",
            hunk_index + 1
        ),
    };
    let group = groups.get(hunk_index).ok_or_else(stale)?;
    let bounds = HunkBounds::new(&input, group, DEFAULT_CONTEXT_LINES).ok_or_else(stale)?;
    if bounds.header(None) != expected_header.trim() {
        return Err(stale());
    }

    // Staging applies the hunk to the index side; unstaging reverts it on the index side.
    let forward = side == DiffSide::Unstaged;
    let (base, replacement) = if forward {
        (&input.before, &input.after)
    } else {
        (&input.after, &input.before)
    };
    let mut output = Vec::with_capacity(before.len().max(after.len()));
    let mut cursor = 0_usize;
    for hunk in group {
        let (base_range, replacement_range) = if forward {
            (hunk.before.clone(), hunk.after.clone())
        } else {
            (hunk.after.clone(), hunk.before.clone())
        };
        let base_start = base_range.start as usize;
        for &token in base.get(cursor..base_start).unwrap_or_default() {
            output.extend_from_slice(input.interner[token]);
        }
        let replacement_tokens = replacement
            .get(replacement_range.start as usize..replacement_range.end as usize)
            .unwrap_or_default();
        for &token in replacement_tokens {
            output.extend_from_slice(input.interner[token]);
        }
        cursor = base_range.end as usize;
    }
    for &token in base.get(cursor..).unwrap_or_default() {
        output.extend_from_slice(input.interner[token]);
    }
    Ok(output)
}

/// Groups raw change hunks whose context windows touch into displayed hunks.
fn grouped_hunks(input: &InternedInput<&[u8]>, context_lines: u32) -> Vec<Vec<Hunk>> {
    let diff = diff_with_slider_heuristics(Algorithm::Histogram, input);
    let mut groups: Vec<Vec<Hunk>> = Vec::new();
    for hunk in diff.hunks() {
        if let Some(last_group) = groups.last_mut()
            && let Some(prev) = last_group.last()
            && hunk.before.start
                <= prev
                    .before
                    .end
                    .saturating_add(context_lines.saturating_mul(2))
        {
            last_group.push(hunk);
            continue;
        }
        groups.push(vec![hunk]);
    }
    groups
}

/// Line window (zero-based, end-exclusive) covered by one displayed hunk.
struct HunkBounds {
    old_start: u32,
    old_end: u32,
    new_start: u32,
    new_end: u32,
}

impl HunkBounds {
    fn new(input: &InternedInput<&[u8]>, group: &[Hunk], context_lines: u32) -> Option<Self> {
        let first = group.first()?;
        let last = group.last()?;
        let before_total = u32::try_from(input.before.len()).unwrap_or(u32::MAX);
        let after_total = u32::try_from(input.after.len()).unwrap_or(u32::MAX);
        Some(Self {
            old_start: first.before.start.saturating_sub(context_lines),
            old_end: last
                .before
                .end
                .saturating_add(context_lines)
                .min(before_total),
            new_start: first.after.start.saturating_sub(context_lines),
            new_end: last
                .after
                .end
                .saturating_add(context_lines)
                .min(after_total),
        })
    }

    fn header(&self, suffix: Option<&str>) -> String {
        let old_len = self.old_end.saturating_sub(self.old_start);
        let new_len = self.new_end.saturating_sub(self.new_start);
        let old_display = if old_len == 0 {
            self.old_start
        } else {
            self.old_start + 1
        };
        let new_display = if new_len == 0 {
            self.new_start
        } else {
            self.new_start + 1
        };
        match suffix {
            Some(suffix) => {
                format!("@@ -{old_display},{old_len} +{new_display},{new_len} @@ {suffix}")
            }
            None => format!("@@ -{old_display},{old_len} +{new_display},{new_len} @@"),
        }
    }
}

fn build_diff_hunk(
    input: &InternedInput<&[u8]>,
    group: &[Hunk],
    context_lines: u32,
    header_suffix: Option<&str>,
) -> Option<DiffHunk> {
    let bounds = HunkBounds::new(input, group, context_lines)?;
    let header = bounds.header(header_suffix);

    let mut lines = Vec::new();
    let mut cursor_old = bounds.old_start;
    let mut cursor_new = bounds.new_start;

    for hunk in group {
        while cursor_old < hunk.before.start && cursor_new < hunk.after.start {
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_line: Some(cursor_old + 1),
                new_line: Some(cursor_new + 1),
                content: interned_line(input, input.before[cursor_old as usize]),
            });
            cursor_old += 1;
            cursor_new += 1;
        }

        for idx in hunk.before.start..hunk.before.end {
            lines.push(DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(idx + 1),
                new_line: None,
                content: interned_line(input, input.before[idx as usize]),
            });
        }
        for idx in hunk.after.start..hunk.after.end {
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(idx + 1),
                content: interned_line(input, input.after[idx as usize]),
            });
        }

        cursor_old = hunk.before.end;
        cursor_new = hunk.after.end;
    }

    while cursor_old < bounds.old_end && cursor_new < bounds.new_end {
        lines.push(DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(cursor_old + 1),
            new_line: Some(cursor_new + 1),
            content: interned_line(input, input.before[cursor_old as usize]),
        });
        cursor_old += 1;
        cursor_new += 1;
    }

    Some(DiffHunk {
        header,
        lines: Arc::from(lines),
    })
}

/// Returns `true` when `bytes` appears to be binary (contains a NUL byte in the leading window).
#[must_use]
pub fn is_binary_content(bytes: &[u8]) -> bool {
    let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
    bytes[..sniff_len].contains(&0)
}

enum BlobData {
    Bytes(Vec<u8>),
    TooLarge(u64),
}

/// Reads the working-tree file at `rel_path` and converts it to the form Git would store
/// (`git add` clean filters). Symbolic links yield their target path.
fn read_clean_worktree_file(
    repo: &gix::Repository,
    workdir: &Path,
    rel_path: &Path,
) -> Result<BlobData, GitError> {
    let full_path = workdir.join(rel_path);
    let metadata = match std::fs::symlink_metadata(&full_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BlobData::Bytes(Vec::new()));
        }
        Err(err) => {
            return Err(GitError::BackendFailure {
                message: "Failed to inspect file metadata in working tree.".to_owned(),
                detail: err.to_string(),
            });
        }
    };

    if metadata.file_type().is_symlink() {
        let target = std::fs::read_link(&full_path).map_err(|err| GitError::BackendFailure {
            message: "Failed to read symbolic link in working tree.".to_owned(),
            detail: err.to_string(),
        })?;
        let bytes = gix::path::into_bstr(target.as_path()).map_err(|_| crate::review::stale())?;
        return Ok(BlobData::Bytes(bytes.to_vec()));
    }

    if metadata.len() > MAX_DIFF_FILE_BYTES {
        return Ok(BlobData::TooLarge(metadata.len()));
    }

    let file = std::fs::File::open(&full_path).map_err(|err| GitError::BackendFailure {
        message: "Failed to read file contents from working tree.".to_owned(),
        detail: err.to_string(),
    })?;
    let filter_failure = |detail: String| GitError::BackendFailure {
        message: "Failed to apply Git clean filters to a working-tree file.".to_owned(),
        detail,
    };
    let (mut pipeline, index) = repo
        .filter_pipeline(None)
        .map_err(|err| filter_failure(err.to_string()))?;
    let converted = pipeline
        .convert_to_git(file, rel_path, &index)
        .map_err(|err| filter_failure(err.to_string()))?;
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    converted
        .take(MAX_DIFF_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| filter_failure(err.to_string()))?;
    if bytes.len() as u64 > MAX_DIFF_FILE_BYTES {
        return Ok(BlobData::TooLarge(bytes.len() as u64));
    }
    Ok(BlobData::Bytes(bytes))
}

fn read_index_blob(repo: &gix::Repository, rel_path: &Path) -> Result<Option<BlobData>, GitError> {
    let index = repo
        .index_or_empty()
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to read repository staging index.".to_owned(),
            detail: err.to_string(),
        })?;

    let git_path = git_path(rel_path)?;
    let Some(entry) = index.entry_by_path(git_path.as_bstr()) else {
        return Ok(None);
    };

    read_object_blob(repo, entry.id).map(Some)
}

fn read_head_blob(repo: &gix::Repository, rel_path: &Path) -> Result<BlobData, GitError> {
    let head = repo.head().map_err(|err| GitError::BackendFailure {
        message: "Failed to inspect HEAD reference.".to_owned(),
        detail: err.to_string(),
    })?;
    if head.is_unborn() {
        return Ok(BlobData::Bytes(Vec::new()));
    }

    let commit = repo.head_commit().map_err(|err| GitError::BackendFailure {
        message: "Failed to read HEAD commit.".to_owned(),
        detail: err.to_string(),
    })?;
    let tree = commit.tree().map_err(|err| GitError::BackendFailure {
        message: "Failed to read HEAD tree.".to_owned(),
        detail: err.to_string(),
    })?;

    let git_path = git_path(rel_path)?;
    let entry = tree
        .lookup_entry_by_path(
            gix::path::from_bstr(git_path.as_bstr())
                .map_err(|_| crate::review::stale())?
                .as_ref(),
        )
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to look up path in HEAD tree.".to_owned(),
            detail: err.to_string(),
        })?;

    let Some(entry) = entry else {
        return Ok(BlobData::Bytes(Vec::new()));
    };

    read_object_blob(repo, entry.object_id())
}

/// Reads a Git blob object by OID, enforcing [`MAX_DIFF_FILE_BYTES`] before full allocation.
///
/// # Errors
///
/// Returns [`GitError::BackendFailure`] if looking up or reading the blob fails.
pub fn read_blob_capped(
    repo: &gix::Repository,
    id: gix::ObjectId,
) -> Result<Option<Vec<u8>>, GitError> {
    match read_object_blob(repo, id)? {
        BlobData::Bytes(bytes) => Ok(Some(bytes)),
        BlobData::TooLarge(_) => Ok(None),
    }
}

fn read_object_blob(repo: &gix::Repository, id: gix::ObjectId) -> Result<BlobData, GitError> {
    let header = repo
        .find_header(id)
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to inspect Git object header.".to_owned(),
            detail: err.to_string(),
        })?;
    if header.size() > MAX_DIFF_FILE_BYTES {
        return Ok(BlobData::TooLarge(header.size()));
    }

    let object = repo
        .find_object(id)
        .map_err(|err| GitError::BackendFailure {
            message: "Failed to read Git blob object.".to_owned(),
            detail: err.to_string(),
        })?;

    Ok(BlobData::Bytes(object.data.clone()))
}

fn interned_line(input: &InternedInput<&[u8]>, token: gix::diff::blob::Token) -> String {
    String::from_utf8_lossy(input.interner[token].trim_end_with(|c| c == '\r' || c == '\n'))
        .into_owned()
}
