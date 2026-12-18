//! Case-insensitive find over the lines of a textual diff.
//!
//! Unlike list filters, find is literal: spaces and separators are significant and only
//! letter case is ignored. Matches never overlap and are reported in line order with byte
//! ranges on character boundaries, so they can be highlighted directly.

use std::ops::Range;

use crate::DiffHunk;

/// Most matches collected for one query. Further matches are counted as truncated so a
/// one-letter query on a huge diff stays bounded.
pub const MAX_DIFF_MATCHES: usize = 10_000;

/// One match: hunk index, line index within the hunk and byte range in the line content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffMatch {
    /// Zero-based hunk index.
    pub hunk: usize,
    /// Zero-based line index within the hunk.
    pub line: usize,
    /// Byte range of the match within the line content.
    pub range: Range<usize>,
}

/// All matches of one query in one diff, in line order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffMatches {
    matches: Vec<DiffMatch>,
    truncated: bool,
}

impl DiffMatches {
    /// Number of collected matches.
    #[must_use]
    pub fn len(&self) -> usize {
        self.matches.len()
    }

    /// Returns `true` when nothing matched.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    /// Returns `true` when matching stopped at [`MAX_DIFF_MATCHES`].
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// Match number `index` in line order.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&DiffMatch> {
        self.matches.get(index)
    }

    /// Index of the first match on one line, and the matches on that line.
    #[must_use]
    pub fn on_line(&self, hunk: usize, line: usize) -> (usize, &[DiffMatch]) {
        let start = self
            .matches
            .partition_point(|m| (m.hunk, m.line) < (hunk, line));
        let end = start
            + self.matches[start..]
                .iter()
                .take_while(|m| (m.hunk, m.line) == (hunk, line))
                .count();
        (start, &self.matches[start..end])
    }
}

/// Finds every non-overlapping, case-insensitive occurrence of `query` in the diff lines.
/// An empty query matches nothing.
#[must_use]
pub fn find_in_hunks(hunks: &[DiffHunk], query: &str) -> DiffMatches {
    let mut found = DiffMatches::default();
    if query.is_empty() {
        return found;
    }
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let ascii = query.is_ascii();
    let lowered = query.to_ascii_lowercase();
    for (hunk_index, hunk) in hunks.iter().enumerate() {
        for (line_index, line) in hunk.lines.iter().enumerate() {
            let mut push = |range: Range<usize>| {
                if found.matches.len() == MAX_DIFF_MATCHES {
                    found.truncated = true;
                    return false;
                }
                found.matches.push(DiffMatch {
                    hunk: hunk_index,
                    line: line_index,
                    range,
                });
                true
            };
            let complete = if ascii && line.content.is_ascii() {
                find_ascii(&line.content, lowered.as_bytes(), &mut push)
            } else {
                find_unicode(&line.content, &needle, &mut push)
            };
            if !complete {
                return found;
            }
        }
    }
    found
}

/// Reports matches to `push` until it returns `false`. Returns `false` when stopped.
fn find_ascii(text: &str, needle: &[u8], push: &mut impl FnMut(Range<usize>) -> bool) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at + needle.len() <= bytes.len() {
        if bytes[at..at + needle.len()]
            .iter()
            .zip(needle)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            if !push(at..at + needle.len()) {
                return false;
            }
            at += needle.len();
        } else {
            at += 1;
        }
    }
    true
}

/// Unicode path: compares lowercase expansions and maps them back to source characters,
/// so a match always starts and ends on a character boundary of `text`.
fn find_unicode(text: &str, needle: &[char], push: &mut impl FnMut(Range<usize>) -> bool) -> bool {
    // (source byte offset, lowercase char) for every lowercase char of the text.
    let folded: Vec<(usize, char)> = text
        .char_indices()
        .flat_map(|(at, c)| c.to_lowercase().map(move |lower| (at, lower)))
        .collect();
    let source_end = |slot: usize| folded.get(slot).map_or(text.len(), |&(at, _)| at);
    let mut slot = 0;
    while slot + needle.len() <= folded.len() {
        let window = &folded[slot..slot + needle.len()];
        let aligned_start = slot == 0 || folded[slot - 1].0 != folded[slot].0;
        let end_slot = slot + needle.len();
        let aligned_end = end_slot == folded.len() || folded[end_slot].0 != folded[end_slot - 1].0;
        if aligned_start && aligned_end && window.iter().map(|&(_, c)| c).eq(needle.iter().copied())
        {
            if !push(folded[slot].0..source_end(end_slot)) {
                return false;
            }
            slot = end_slot;
        } else {
            slot += 1;
        }
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{DiffLine, DiffLineKind};

    fn hunk(lines: &[&str]) -> DiffHunk {
        DiffHunk {
            header: "@@ -1 +1 @@".to_owned(),
            lines: lines
                .iter()
                .map(|content| DiffLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(1),
                    new_line: Some(1),
                    content: (*content).to_owned(),
                })
                .collect::<Vec<_>>()
                .into(),
        }
    }

    #[test]
    fn matches_are_case_insensitive_ordered_and_non_overlapping() {
        let hunks = [hunk(&["Foo foo", "bar"]), hunk(&["xFOOx", "aaaa"])];
        let found = find_in_hunks(&hunks, "foo");
        assert_eq!(found.len(), 3);
        assert_eq!(
            found.get(0).map(|m| (m.hunk, m.line, m.range.clone())),
            Some((0, 0, 0..3))
        );
        assert_eq!(found.get(1).map(|m| m.range.clone()), Some(4..7));
        assert_eq!(
            found.get(2).map(|m| (m.hunk, m.range.clone())),
            Some((1, 1..4))
        );
        assert_eq!(
            find_in_hunks(&hunks, "aa").len(),
            2,
            "no overlapping matches"
        );
        assert!(find_in_hunks(&hunks, "").is_empty());
        // Separators are literal in find.
        assert!(find_in_hunks(&[hunk(&["a/b"])], "a\\b").is_empty());
    }

    #[test]
    fn lines_index_their_matches() {
        let hunks = [hunk(&["one", "two two", "three"])];
        let found = find_in_hunks(&hunks, "two");
        let (first, on_line) = found.on_line(0, 1);
        assert_eq!(first, 0);
        assert_eq!(on_line.len(), 2);
        assert_eq!(found.on_line(0, 2).1, &[]);
    }

    #[test]
    fn unicode_matches_stay_on_character_boundaries() {
        let hunks = [hunk(&["Grüße ÜBER über", "İstanbul"])];
        let found = find_in_hunks(&hunks, "über");
        assert_eq!(found.len(), 2);
        for index in 0..found.len() {
            let m = found.get(index).expect("match");
            let text = &hunks[0].lines[m.line].content;
            assert!(text.is_char_boundary(m.range.start) && text.is_char_boundary(m.range.end));
            assert_eq!(text[m.range.clone()].to_lowercase(), "über");
        }
        // "İ" lowercases to two chars; a match may not split it.
        let found = find_in_hunks(&hunks, "i\u{307}stanbul");
        assert_eq!(
            found.get(0).map(|m| m.range.clone()),
            Some(0.."İstanbul".len())
        );
        assert!(find_in_hunks(&hunks, "\u{307}stanbul").is_empty());
    }

    #[test]
    fn matching_stops_at_the_cap() {
        let line = "a".repeat(MAX_DIFF_MATCHES + 5);
        let found = find_in_hunks(&[hunk(&[&line])], "a");
        assert_eq!(found.len(), MAX_DIFF_MATCHES);
        assert!(found.truncated());
        assert!(!find_in_hunks(&[hunk(&["a"])], "a").truncated());
    }
}
