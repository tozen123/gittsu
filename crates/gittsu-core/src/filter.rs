//! Case-insensitive text filters for the changed-file and commit lists.
//!
//! Matching is a plain substring test, not fuzzy ranking, so a filtered list keeps the
//! order Git reported. Path separators are normalized so `src\ui` and `src/ui` match the
//! same repository-relative path.

use std::path::Path;

use crate::CommitSummary;

/// Shortest query treated as a possible commit ID prefix, matching Git's minimum
/// abbreviation. Shorter hexadecimal queries only match subjects and authors.
pub const MIN_COMMIT_ID_PREFIX: usize = 4;

/// A trimmed, non-empty filter query. Queries that differ only in case or separators are
/// equal, because they match the same rows.
#[derive(Debug, Clone)]
pub struct TextQuery {
    text: String,
    folded: String,
    id_prefix: bool,
}

impl TextQuery {
    /// Builds a query from user input. Returns `None` when `text` is empty after trimming,
    /// meaning "no filter".
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let folded = fold(text);
        let id_prefix =
            folded.len() >= MIN_COMMIT_ID_PREFIX && folded.bytes().all(|b| b.is_ascii_hexdigit());
        Some(Self {
            text: text.to_owned(),
            folded,
            id_prefix,
        })
    }

    /// The trimmed query as typed.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Returns `true` when `haystack` contains the query, ignoring case and treating `\`
    /// and `/` as the same character.
    #[must_use]
    pub fn matches(&self, haystack: &str) -> bool {
        contains_folded(haystack, &self.folded)
    }

    /// Returns `true` when the repository-relative `path` contains the query.
    #[must_use]
    pub fn matches_path(&self, path: &Path) -> bool {
        match path.to_str() {
            Some(text) => self.matches(text),
            None => self.matches(&path.to_string_lossy()),
        }
    }

    /// Returns `true` when the commit subject or author name contains the query, or the
    /// commit ID starts with a hexadecimal query of at least [`MIN_COMMIT_ID_PREFIX`]
    /// characters.
    #[must_use]
    pub fn matches_commit(&self, commit: &CommitSummary) -> bool {
        (self.id_prefix && starts_with_folded(&commit.id, &self.folded))
            || self.matches(&commit.summary)
            || self.matches(&commit.author_name)
    }
}

impl PartialEq for TextQuery {
    fn eq(&self, other: &Self) -> bool {
        self.folded == other.folded
    }
}

impl Eq for TextQuery {}

fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == '\\' { '/' } else { c })
        .collect()
}

const fn fold_byte(byte: u8) -> u8 {
    if byte == b'\\' {
        b'/'
    } else {
        byte.to_ascii_lowercase()
    }
}

fn contains_folded(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        // Allocation-free path for the common case of ASCII paths and names.
        let (hay, needle) = (haystack.as_bytes(), needle.as_bytes());
        return needle.is_empty()
            || hay
                .windows(needle.len())
                .any(|window| window.iter().zip(needle).all(|(a, b)| fold_byte(*a) == *b));
    }
    fold(haystack).contains(needle)
}

fn starts_with_folded(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len()
        && haystack
            .bytes()
            .zip(needle.bytes())
            .all(|(a, b)| fold_byte(a) == b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::FileDiff;

    fn commit(id: &str, summary: &str, author: &str) -> CommitSummary {
        CommitSummary {
            id: id.to_owned(),
            short_id: id.chars().take(7).collect(),
            parents: Arc::from([]),
            refs: Arc::from([]),
            summary: summary.to_owned(),
            body: None,
            author_name: author.to_owned(),
            author_email: String::new(),
            timestamp_display: String::new(),
            changed_files: Arc::from([]),
            diff: FileDiff::Unavailable {
                reason: String::new(),
            },
        }
    }

    #[test]
    fn blank_queries_mean_no_filter() {
        assert!(TextQuery::new("").is_none());
        assert!(TextQuery::new("  \t").is_none());
        assert_eq!(
            TextQuery::new("  ui ").map(|q| q.as_str().to_owned()),
            Some("ui".into())
        );
    }

    #[test]
    fn paths_match_case_insensitively_with_either_separator() {
        let query = TextQuery::new("SRC\\Work").expect("query");
        assert!(query.matches_path(&PathBuf::from("crates/src/workspace.rs")));
        assert!(query.matches_path(&PathBuf::from("crates\\src\\Workspace.rs")));
        assert!(!query.matches_path(&PathBuf::from("crates/src/lib.rs")));
    }

    #[test]
    fn non_ascii_text_matches_through_unicode_folding() {
        let query = TextQuery::new("ÜBER").expect("query");
        assert!(query.matches("docs/über-uns.md"));
        assert!(!query.matches("docs/uber.md"));
        let query = TextQuery::new("ß").expect("query");
        assert!(query.matches("Straße"));
    }

    #[test]
    fn commits_match_subject_author_and_id_prefix() {
        let c = commit("3cf16d8a1b2c", "Fix staging race", "Ada Lovelace");
        assert!(TextQuery::new("staging").expect("q").matches_commit(&c));
        assert!(TextQuery::new("lovelace").expect("q").matches_commit(&c));
        assert!(TextQuery::new("3CF16").expect("q").matches_commit(&c));
        // Too short or not a prefix: no ID match.
        let short = commit("abcd1234", "Other", "Someone");
        assert!(!TextQuery::new("abc").expect("q").matches_commit(&short));
        assert!(!TextQuery::new("1234").expect("q").matches_commit(&short));
        assert!(TextQuery::new("abcd").expect("q").matches_commit(&short));
    }
}
