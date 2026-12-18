use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::DiffLine;

fn kinds(language: Language, line: &str) -> Vec<(&str, TokenKind)> {
    highlight_line(language, line, LexState::Normal)
        .0
        .into_iter()
        .map(|token| (&line[token.start..token.end], token.kind))
        .collect()
}

#[test]
fn every_word_list_is_sorted_unique_and_lowercase_when_case_insensitive() {
    for language in Language::ALL {
        let spec = language.spec();
        for list in [spec.keywords, spec.types, spec.constants] {
            assert!(
                list.windows(2).all(|pair| pair[0] < pair[1]),
                "{} list must be sorted and unique: {list:?}",
                language.name()
            );
            if spec.case_insensitive {
                assert!(list.iter().all(|w| *w == w.to_ascii_lowercase()));
            }
        }
        assert!(!spec.quotes.is_empty() || spec.markup);
    }
}

#[test]
fn detects_languages_from_extensions_and_names() {
    for (path, expected) in [
        ("src/main.rs", Some(Language::Rust)),
        ("include/a.H", Some(Language::C)),
        ("lib/x.hpp", Some(Language::Cpp)),
        ("App.xaml", Some(Language::Markup)),
        ("Cargo.lock", Some(Language::Toml)),
        ("Gemfile", Some(Language::Ruby)),
        ("scripts/smoke.ps1", Some(Language::PowerShell)),
        (".github/workflows/ci.yml", Some(Language::Yaml)),
        ("README.md", None),
        ("LICENSE", None),
        ("archive.tar.gz", None),
    ] {
        assert_eq!(Language::from_path(Path::new(path)), expected, "{path}");
    }
}

#[test]
fn classifies_rust_tokens() {
    let line =
        r#"pub fn load(path: &Path) -> Option<u32> { let s = "a\"b"; 0x1F_u8; vec!(1); } // done"#;
    assert_eq!(
        kinds(Language::Rust, line),
        vec![
            ("pub", TokenKind::Keyword),
            ("fn", TokenKind::Keyword),
            ("load", TokenKind::Function),
            ("Path", TokenKind::Type),
            ("Option", TokenKind::Type),
            ("u32", TokenKind::Type),
            ("let", TokenKind::Keyword),
            (r#""a\"b""#, TokenKind::String),
            ("0x1F_u8", TokenKind::Number),
            ("vec", TokenKind::Function),
            ("1", TokenKind::Number),
            ("// done", TokenKind::Comment),
        ]
    );
}

#[test]
fn rust_lifetimes_are_not_strings_but_chars_are() {
    assert_eq!(
        kinds(Language::Rust, "fn f<'a>(x: &'a str) -> char { 'x' }"),
        vec![
            ("fn", TokenKind::Keyword),
            ("str", TokenKind::Type),
            ("char", TokenKind::Type),
            ("'x'", TokenKind::String),
        ]
    );
    assert_eq!(
        kinds(Language::Rust, r"let c = '\n';"),
        vec![("let", TokenKind::Keyword), (r"'\n'", TokenKind::String)]
    );
}

#[test]
fn block_comments_and_multiline_strings_carry_between_lines() {
    let (tokens, state) = highlight_line(Language::C, "int a; /* open", LexState::Normal);
    assert_eq!(state, LexState::BlockComment { depth: 1 });
    assert_eq!(tokens.last().map(|t| t.kind), Some(TokenKind::Comment));
    let (tokens, state) = highlight_line(Language::C, "still */ return 1;", state);
    assert_eq!(state, LexState::Normal);
    assert_eq!(
        tokens[0],
        Token {
            start: 0,
            end: 8,
            kind: TokenKind::Comment
        }
    );
    assert_eq!(tokens[1].kind, TokenKind::Keyword);

    // Rust nests block comments.
    let (_, state) = highlight_line(Language::Rust, "/* a /* b */", LexState::Normal);
    assert_eq!(state, LexState::BlockComment { depth: 1 });

    let (_, state) = highlight_line(Language::Python, r#"doc = """start"#, LexState::Normal);
    assert!(matches!(state, LexState::String { .. }));
    let (tokens, state) = highlight_line(Language::Python, r#"end""" + x"#, state);
    assert_eq!(state, LexState::Normal);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert_eq!(tokens[0].end, 6);

    // A single-line string does not leak into the next line.
    let (_, state) = highlight_line(
        Language::Java,
        r#"String s = "unterminated"#,
        LexState::Normal,
    );
    assert_eq!(state, LexState::Normal);
}

#[test]
fn data_formats_mark_keys_and_constants() {
    assert_eq!(
        kinds(
            Language::Json,
            r#"  "name": "gittsu", "ok": true, "n": 1.5e3"#
        ),
        vec![
            (r#""name""#, TokenKind::Type),
            (r#""gittsu""#, TokenKind::String),
            (r#""ok""#, TokenKind::Type),
            ("true", TokenKind::Number),
            (r#""n""#, TokenKind::Type),
            ("1.5e3", TokenKind::Number),
        ]
    );
    assert_eq!(
        kinds(Language::Toml, r#"rust-version = "1.95" # minimum"#),
        vec![
            ("rust-version", TokenKind::Type),
            (r#""1.95""#, TokenKind::String),
            ("# minimum", TokenKind::Comment),
        ]
    );
    assert_eq!(
        kinds(Language::Yaml, "  runs-on: windows-latest"),
        vec![("runs-on", TokenKind::Type)]
    );
}

#[test]
fn shells_sql_and_markup() {
    assert_eq!(
        kinds(
            Language::PowerShell,
            "if ($Hidden -and $true) { Write-Host 'x' }"
        ),
        vec![
            ("if", TokenKind::Keyword),
            ("$Hidden", TokenKind::Type),
            ("$true", TokenKind::Number),
            ("'x'", TokenKind::String),
        ]
    );
    assert_eq!(
        kinds(Language::Sql, "SELECT id FROM t WHERE x = 'a' -- note"),
        vec![
            ("SELECT", TokenKind::Keyword),
            ("FROM", TokenKind::Keyword),
            ("WHERE", TokenKind::Keyword),
            ("'a'", TokenKind::String),
            ("-- note", TokenKind::Comment),
        ]
    );
    assert_eq!(
        kinds(
            Language::Markup,
            r#"<Button x:Name="ok">Hi</Button> <!-- c -->"#
        ),
        vec![
            ("Button", TokenKind::Keyword),
            ("x:Name", TokenKind::Type),
            (r#""ok""#, TokenKind::String),
            ("Button", TokenKind::Keyword),
            ("<!-- c -->", TokenKind::Comment),
        ]
    );
    assert_eq!(
        kinds(Language::C, "  #include <stdio.h>"),
        vec![("#include", TokenKind::Keyword)]
    );
}

#[test]
fn token_ranges_are_ordered_char_boundaries_for_any_text() {
    let samples = [
        "let ü = \"日本語\"; // コメント",
        "'é' 'ab' '\\' \"\\",
        "/* ünclosed",
        "$ü ${x} @'x' 0.5.6 .5 a.b",
        "\"\\é\"",
        "<a ü=\"x\">",
    ];
    for language in Language::ALL {
        for sample in samples {
            for state in [
                LexState::Normal,
                LexState::BlockComment { depth: 1 },
                LexState::String { quote: 0 },
            ] {
                let (tokens, _) = highlight_line(language, sample, state);
                let mut previous = 0;
                for token in tokens {
                    assert!(token.start < token.end && token.start >= previous);
                    assert!(sample.is_char_boundary(token.start));
                    assert!(sample.is_char_boundary(token.end));
                    previous = token.end;
                }
            }
        }
    }
}

#[test]
fn overlong_lines_render_plain_and_keep_state() {
    let line = format!("/* {}", "x".repeat(MAX_HIGHLIGHTED_LINE_BYTES));
    let state = LexState::BlockComment { depth: 1 };
    assert_eq!(
        highlight_line(Language::C, &line, state),
        (Vec::new(), state)
    );
}

fn line(kind: DiffLineKind, content: &str) -> DiffLine {
    DiffLine {
        kind,
        old_line: None,
        new_line: None,
        content: content.to_owned(),
    }
}

#[test]
fn index_tracks_old_and_new_sides_separately() {
    let hunk = DiffHunk {
        header: "@@ -1,3 +1,3 @@".to_owned(),
        lines: Arc::from(vec![
            line(DiffLineKind::Removed, "/* removed opener"),
            line(DiffLineKind::Added, "int added = 1;"),
            line(DiffLineKind::Context, "int shared = 2;"),
            line(DiffLineKind::Removed, "closing */ int old;"),
        ]),
    };
    let index = SyntaxIndex::build(Language::C, std::slice::from_ref(&hunk));
    // The added line is on the new side, which never saw the opener.
    assert_eq!(
        index.highlight(0, 1, "int added = 1;")[0].kind,
        TokenKind::Type
    );
    // Context shows the new side.
    assert_eq!(
        index.highlight(0, 2, "int shared = 2;")[0].kind,
        TokenKind::Type
    );
    // The old side is still inside the comment.
    let closing = index.highlight(0, 3, "closing */ int old;");
    assert_eq!(
        closing[0],
        Token {
            start: 0,
            end: 10,
            kind: TokenKind::Comment
        }
    );
    // Out of range lookups fall back to the normal state.
    assert_eq!(index.highlight(9, 9, "int").len(), 1);
}
