//! Diff line text with syntax colors and find matches.
use std::ops::Range;

use gittsu_core::{Token, TokenKind};
use gittsu_ui::Theme;
use gpui::{AnyElement, HighlightStyle, Hsla, IntoElement, SharedString, StyledText};

/// A find match inside one line, as a byte range on character boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// Byte range of the match in the line content.
    pub range: Range<usize>,
    /// Whether this is the match the find bar points at.
    pub current: bool,
}

/// Highlights for one line of diff text.
#[derive(Debug, Clone, Copy, Default)]
pub struct LineDecor<'a> {
    /// Syntax tokens, `Some` when the file's language is known.
    pub tokens: Option<&'a [Token]>,
    /// Find matches on this line, in order.
    pub marks: &'a [Mark],
}

impl LineDecor<'_> {
    /// Whether the line text uses the primary color with syntax colors.
    #[must_use]
    pub const fn has_syntax(&self) -> bool {
        self.tokens.is_some()
    }
}

/// Theme color for a syntax class.
#[must_use]
pub(crate) const fn token_color(kind: TokenKind, theme: &Theme) -> Hsla {
    let colors = &theme.colors;
    match kind {
        TokenKind::Keyword => colors.syntax_keyword,
        TokenKind::Type => colors.syntax_type,
        TokenKind::String => colors.syntax_string,
        TokenKind::Number => colors.syntax_number,
        TokenKind::Comment => colors.syntax_comment,
        TokenKind::Function => colors.syntax_function,
    }
}

/// Line content. With syntax tokens the caller uses the primary text color as the base so
/// syntax colors are not mixed with the Git colors. Find matches draw a fill and switch to
/// a readable text color for their range, over any syntax color.
pub(crate) fn line_text(content: &SharedString, decor: LineDecor<'_>, theme: &Theme) -> AnyElement {
    let tokens = decor.tokens.unwrap_or_default();
    if tokens.is_empty() && decor.marks.is_empty() {
        return content.clone().into_any_element();
    }
    StyledText::new(content.clone())
        .with_highlights(merge_highlights(tokens, decor.marks, theme))
        .into_any_element()
}

/// Splits the line at every token and mark edge so the resulting ranges never overlap, as
/// GPUI requires, and combines the syntax color with any match fill.
fn merge_highlights(
    tokens: &[Token],
    marks: &[Mark],
    theme: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let colors = &theme.colors;
    let mut edges: Vec<usize> = tokens
        .iter()
        .flat_map(|t| [t.start, t.end])
        .chain(marks.iter().flat_map(|m| [m.range.start, m.range.end]))
        .collect();
    edges.sort_unstable();
    edges.dedup();

    let (mut token_at, mut mark_at) = (0, 0);
    let mut styled = Vec::with_capacity(edges.len());
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        while tokens.get(token_at).is_some_and(|t| t.end <= start) {
            token_at += 1;
        }
        while marks.get(mark_at).is_some_and(|m| m.range.end <= start) {
            mark_at += 1;
        }
        let token = tokens.get(token_at).filter(|t| t.start <= start);
        let mark = marks.get(mark_at).filter(|m| m.range.start <= start);
        let style = match (mark, token) {
            (Some(mark), _) => HighlightStyle {
                color: Some(if mark.current {
                    colors.accent_foreground
                } else {
                    colors.text_primary
                }),
                background_color: Some(if mark.current {
                    colors.accent
                } else {
                    colors.find_match
                }),
                ..HighlightStyle::default()
            },
            (None, Some(token)) => HighlightStyle {
                color: Some(token_color(token.kind, theme)),
                ..HighlightStyle::default()
            },
            (None, None) => continue,
        };
        styled.push((start..end, style));
    }
    styled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_split_tokens_without_overlap() {
        let theme = Theme::dark();
        let tokens = [
            Token {
                start: 0,
                end: 2,
                kind: TokenKind::Keyword,
            },
            Token {
                start: 3,
                end: 8,
                kind: TokenKind::Function,
            },
        ];
        let marks = [
            Mark {
                range: 1..5,
                current: false,
            },
            Mark {
                range: 9..10,
                current: true,
            },
        ];
        let styled = merge_highlights(&tokens, &marks, &theme);
        let ranges: Vec<_> = styled.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..1, 1..2, 2..3, 3..5, 5..8, 9..10]);
        let fill = |ix: usize| styled[ix].1.background_color;
        assert_eq!(fill(0), None);
        assert_eq!(fill(1), Some(theme.colors.find_match));
        assert_eq!(fill(2), Some(theme.colors.find_match), "gap inside a match");
        assert_eq!(styled[1].1.color, Some(theme.colors.text_primary));
        assert_eq!(styled[4].1.color, Some(theme.colors.syntax_function));
        assert_eq!(fill(5), Some(theme.colors.accent));
        assert_eq!(styled[5].1.color, Some(theme.colors.accent_foreground));
    }

    #[test]
    fn plain_lines_with_matches_only_style_the_matches() {
        let theme = Theme::light();
        let marks = [Mark {
            range: 4..7,
            current: false,
        }];
        let styled = merge_highlights(&[], &marks, &theme);
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].0, 4..7);
    }
}
