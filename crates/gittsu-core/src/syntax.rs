//! Lexical syntax classes for diff lines.
//!
//! A small table-driven lexer: it recognizes comments, strings, numbers, keywords, types,
//! constants and calls for common languages. It is not a parser. Diff hunks show fragments
//! of a file, so the lexer state at the first line of a hunk is unknown and assumed to be
//! normal code. Within a hunk, block comments and multi-line strings carry over from line
//! to line on each side of the diff independently (see [`SyntaxIndex`]).
//!
//! Every token boundary falls on an ASCII byte or at the end of the line, so token ranges
//! are always valid `str` character boundaries.

mod languages;

use std::path::Path;

use crate::{DiffHunk, DiffLineKind};

/// Lines longer than this are shown as plain text and do not change the lexer state.
/// Minified files would otherwise produce thousands of runs for one visible row.
pub const MAX_HIGHLIGHTED_LINE_BYTES: usize = 4096;

/// Syntax class of a highlighted range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Reserved word, markup tag name or preprocessor directive.
    Keyword,
    /// Built-in or capitalized type name, variable with a sigil, or data key.
    Type,
    /// String or character literal.
    String,
    /// Number or language constant such as `true` or `null`.
    Number,
    /// Line or block comment.
    Comment,
    /// Name directly followed by a call parenthesis or a Rust macro bang.
    Function,
}

/// Highlighted byte range of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// First byte of the token.
    pub start: usize,
    /// One past the last byte of the token.
    pub end: usize,
    /// Syntax class.
    pub kind: TokenKind,
}

/// Lexer state carried from the end of one line to the start of the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum LexState {
    /// Ordinary code.
    #[default]
    Normal,
    /// Inside a block comment, with its nesting depth for languages that nest them.
    BlockComment {
        /// Number of unclosed comment openers.
        depth: u8,
    },
    /// Inside a string that may span lines, identified by its quote style.
    String {
        /// Index of the quote style in the language table.
        quote: u8,
    },
}

/// Languages recognized for highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust.
    Rust,
    /// C and C headers.
    C,
    /// C++.
    Cpp,
    /// C#.
    CSharp,
    /// Go.
    Go,
    /// Java.
    Java,
    /// Kotlin.
    Kotlin,
    /// Swift.
    Swift,
    /// JavaScript and JSX.
    JavaScript,
    /// TypeScript and TSX.
    TypeScript,
    /// Python.
    Python,
    /// Ruby.
    Ruby,
    /// PHP.
    Php,
    /// POSIX shells.
    Shell,
    /// PowerShell.
    PowerShell,
    /// SQL.
    Sql,
    /// CSS, SCSS and Less.
    Css,
    /// HTML, XML, SVG and XAML.
    Markup,
    /// JSON.
    Json,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
}

impl Language {
    /// Detects the language from a file name or extension. Returns `None` for plain text
    /// and unknown files, which render without highlighting.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "cargo.lock" => return Some(Self::Toml),
            "gemfile" | "rakefile" => return Some(Self::Ruby),
            ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" => return Some(Self::Shell),
            _ => {}
        }
        let extension = lower.rsplit_once('.')?.1;
        Some(match extension {
            "rs" => Self::Rust,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "ipp" | "inl" => Self::Cpp,
            "cs" | "csx" => Self::CSharp,
            "go" => Self::Go,
            "java" => Self::Java,
            "kt" | "kts" => Self::Kotlin,
            "swift" => Self::Swift,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" | "tsx" => Self::TypeScript,
            "py" | "pyi" | "pyw" => Self::Python,
            "rb" | "rake" | "gemspec" => Self::Ruby,
            "php" => Self::Php,
            "sh" | "bash" | "zsh" => Self::Shell,
            "ps1" | "psm1" | "psd1" => Self::PowerShell,
            "sql" => Self::Sql,
            "css" | "scss" | "less" => Self::Css,
            "html" | "htm" | "xhtml" | "xml" | "svg" | "xaml" | "csproj" | "vcxproj" | "props"
            | "targets" | "resx" | "plist" => Self::Markup,
            "json" | "jsonc" | "json5" => Self::Json,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            _ => return None,
        })
    }

    /// Display name for accessibility labels and diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Swift => "Swift",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Python => "Python",
            Self::Ruby => "Ruby",
            Self::Php => "PHP",
            Self::Shell => "Shell",
            Self::PowerShell => "PowerShell",
            Self::Sql => "SQL",
            Self::Css => "CSS",
            Self::Markup => "Markup",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
        }
    }

    const fn spec(self) -> &'static Spec {
        match self {
            Self::Rust => &languages::RUST,
            Self::C => &languages::C,
            Self::Cpp => &languages::CPP,
            Self::CSharp => &languages::CSHARP,
            Self::Go => &languages::GO,
            Self::Java => &languages::JAVA,
            Self::Kotlin => &languages::KOTLIN,
            Self::Swift => &languages::SWIFT,
            Self::JavaScript => &languages::JAVASCRIPT,
            Self::TypeScript => &languages::TYPESCRIPT,
            Self::Python => &languages::PYTHON,
            Self::Ruby => &languages::RUBY,
            Self::Php => &languages::PHP,
            Self::Shell => &languages::SHELL,
            Self::PowerShell => &languages::POWERSHELL,
            Self::Sql => &languages::SQL,
            Self::Css => &languages::CSS,
            Self::Markup => &languages::MARKUP,
            Self::Json => &languages::JSON,
            Self::Toml => &languages::TOML,
            Self::Yaml => &languages::YAML,
        }
    }

    #[cfg(test)]
    const ALL: [Self; 21] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::CSharp,
        Self::Go,
        Self::Java,
        Self::Kotlin,
        Self::Swift,
        Self::JavaScript,
        Self::TypeScript,
        Self::Python,
        Self::Ruby,
        Self::Php,
        Self::Shell,
        Self::PowerShell,
        Self::Sql,
        Self::Css,
        Self::Markup,
        Self::Json,
        Self::Toml,
        Self::Yaml,
    ];
}

/// One string delimiter style.
struct Quote {
    open: &'static str,
    close: &'static str,
    /// Whether a backslash escapes the next byte.
    escape: bool,
    /// Whether an unterminated string continues on the next line.
    multiline: bool,
}

/// Lexical rules for one language. Word lists are sorted (lowercase when the language is
/// case-insensitive) so lookups can binary search.
#[allow(
    clippy::struct_excessive_bools,
    reason = "a flat table of independent lexical switches reads best as data"
)]
struct Spec {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    nested_comments: bool,
    /// Longest openers first, so `"""` wins over `"`.
    quotes: &'static [Quote],
    case_insensitive: bool,
    /// Treat identifiers starting with an uppercase letter as types.
    capitalized_types: bool,
    /// Treat an identifier followed by `(` as a call.
    calls: bool,
    /// Extra identifier bytes, also accepted at the start when followed by a letter.
    ident_extra: &'static [u8],
    /// Variable sigil such as `$`.
    sigil: Option<u8>,
    /// Tag names after `<` are keywords and names before `=` are attributes.
    markup: bool,
    /// A name or string followed by `:` or `=` is a data key.
    keys: bool,
    /// An apostrophe starts a character literal only when it closes nearby (else a lifetime).
    rust_chars: bool,
    /// A line starting with `#` is a preprocessor directive.
    preprocessor: bool,
}

impl Spec {
    fn contains(&self, list: &[&str], word: &str) -> bool {
        if self.case_insensitive {
            let lower = word.to_ascii_lowercase();
            list.binary_search(&lower.as_str()).is_ok()
        } else {
            list.binary_search(&word).is_ok()
        }
    }

    fn is_ident_byte(&self, byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_' || self.ident_extra.contains(&byte)
    }

    fn is_ident_start(&self, bytes: &[u8], at: usize) -> bool {
        let byte = bytes[at];
        byte.is_ascii_alphabetic()
            || byte == b'_'
            || (self.ident_extra.contains(&byte)
                && bytes
                    .get(at + 1)
                    .is_some_and(|next| next.is_ascii_alphabetic() || *next == b'-'))
    }
}

/// Classifies one line of `language` starting in `state`. Returns the highlighted ranges in
/// order and the state at the end of the line.
#[must_use]
pub fn highlight_line(language: Language, line: &str, state: LexState) -> (Vec<Token>, LexState) {
    lex(language, line, state, true)
}

/// State at the end of `line` without collecting tokens, for building a [`SyntaxIndex`].
fn next_state(language: Language, line: &str, state: LexState) -> LexState {
    lex(language, line, state, false).1
}

fn lex(language: Language, line: &str, state: LexState, record: bool) -> (Vec<Token>, LexState) {
    if line.len() > MAX_HIGHLIGHTED_LINE_BYTES {
        return (Vec::new(), state);
    }
    let mut lexer = Lexer {
        spec: language.spec(),
        bytes: line.as_bytes(),
        line,
        at: 0,
        tokens: Vec::new(),
        record,
    };
    let state = lexer.run(state);
    (lexer.tokens, state)
}

struct Lexer<'a> {
    spec: &'static Spec,
    bytes: &'a [u8],
    line: &'a str,
    at: usize,
    tokens: Vec<Token>,
    /// False while only the end state is needed.
    record: bool,
}

impl Lexer<'_> {
    fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        if self.record && start < end {
            self.tokens.push(Token { start, end, kind });
        }
    }

    fn starts_with(&self, at: usize, prefix: &str) -> bool {
        !prefix.is_empty() && self.bytes[at..].starts_with(prefix.as_bytes())
    }

    fn run(&mut self, state: LexState) -> LexState {
        match state {
            LexState::Normal => {}
            LexState::BlockComment { depth } => {
                if let Some(state) = self.block_comment(0, depth) {
                    return state;
                }
            }
            LexState::String { quote } => {
                if let Some(state) = self.string(0, usize::from(quote), 0) {
                    return state;
                }
            }
        }
        while self.at < self.bytes.len() {
            if let Some(state) = self.step() {
                return state;
            }
        }
        LexState::Normal
    }

    /// Lexes one token. Returns a state when the line ends inside a multi-line construct.
    fn step(&mut self) -> Option<LexState> {
        let spec = self.spec;
        let at = self.at;
        let byte = self.bytes[at];
        if byte.is_ascii_whitespace() {
            self.at += 1;
            return None;
        }
        if spec.line_comments.iter().any(|p| self.starts_with(at, p)) {
            self.push(at, self.bytes.len(), TokenKind::Comment);
            self.at = self.bytes.len();
            return None;
        }
        if let Some((open, _)) = spec.block_comment
            && self.starts_with(at, open)
        {
            return self.block_comment(at + open.len(), 1);
        }
        if spec.preprocessor && byte == b'#' && self.line[..at].trim().is_empty() {
            let end = self.word_end(at + 1);
            self.push(at, end, TokenKind::Keyword);
            self.at = end;
            return None;
        }
        if let Some(index) = spec
            .quotes
            .iter()
            .position(|q| self.starts_with(at, q.open))
        {
            let open = spec.quotes[index].open;
            if spec.rust_chars && open == "'" && !self.is_char_literal(at) {
                // A lifetime or label: skip the apostrophe and the name.
                self.at = self.word_end(at + 1);
                return None;
            }
            return self.string(at + open.len(), index, at);
        }
        if let Some(sigil) = spec.sigil
            && byte == sigil
            && self
                .bytes
                .get(at + 1)
                .is_some_and(|next| next.is_ascii_alphabetic() || *next == b'_' || *next == b'{')
        {
            let end = self.word_end(at + 1);
            let name = self.line[at + 1..end].trim_start_matches('{');
            let kind = if spec.contains(spec.constants, name) {
                TokenKind::Number
            } else {
                TokenKind::Type
            };
            self.push(at, end, kind);
            self.at = end;
            return None;
        }
        if byte.is_ascii_digit()
            || (byte == b'.' && self.bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        {
            let mut end = at + 1;
            while end < self.bytes.len()
                && (self.bytes[end].is_ascii_alphanumeric()
                    || self.bytes[end] == b'_'
                    || (self.bytes[end] == b'.'
                        && self.bytes.get(end + 1).is_some_and(u8::is_ascii_digit)))
            {
                end += 1;
            }
            self.push(at, end, TokenKind::Number);
            self.at = end;
            return None;
        }
        if spec.is_ident_start(self.bytes, at) {
            let end = self.word_end(at);
            self.word(at, end);
            self.at = end;
            return None;
        }
        // Punctuation or a non-ASCII byte. Continuation bytes never start a token, so
        // advancing one byte cannot split a token boundary inside a character.
        self.at += 1;
        None
    }

    /// Scans a block comment body from `from` with `depth` openers. Records the token from
    /// the current position. Returns `Some` with the carried state if the line ends inside it.
    fn block_comment(&mut self, from: usize, depth: u8) -> Option<LexState> {
        let Some((open, close)) = self.spec.block_comment else {
            self.at = self.bytes.len();
            return None;
        };
        let start = self.at;
        let mut depth = depth;
        let mut at = from;
        while at < self.bytes.len() {
            if self.starts_with(at, close) {
                at += close.len();
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    self.push(start, at, TokenKind::Comment);
                    self.at = at;
                    return None;
                }
            } else if self.spec.nested_comments && self.starts_with(at, open) {
                at += open.len();
                depth = depth.saturating_add(1);
            } else {
                at += 1;
            }
        }
        self.push(start, self.bytes.len(), TokenKind::Comment);
        self.at = self.bytes.len();
        Some(LexState::BlockComment { depth })
    }

    /// Scans a string body from `from` for quote style `index`, recording a token from
    /// `start`. Returns `Some` when a multi-line string continues on the next line.
    fn string(&mut self, from: usize, index: usize, start: usize) -> Option<LexState> {
        let Some(quote) = self.spec.quotes.get(index) else {
            self.at = self.bytes.len();
            return None;
        };
        let mut at = from;
        while at < self.bytes.len() {
            if quote.escape && self.bytes[at] == b'\\' {
                at += 2;
                continue;
            }
            if self.starts_with(at, quote.close) {
                let end = at + quote.close.len();
                let kind = if self.record && self.spec.keys && self.followed_by_key_separator(end) {
                    TokenKind::Type
                } else {
                    TokenKind::String
                };
                self.push(start, end, kind);
                self.at = end;
                return None;
            }
            at += 1;
        }
        self.push(start, self.bytes.len(), TokenKind::String);
        self.at = self.bytes.len();
        quote.multiline.then(|| LexState::String {
            quote: u8::try_from(index).unwrap_or(u8::MAX),
        })
    }

    fn word_end(&self, from: usize) -> usize {
        let mut end = from;
        while end < self.bytes.len()
            && (self.spec.is_ident_byte(self.bytes[end])
                || (self.spec.sigil.is_some() && matches!(self.bytes[end], b'{' | b'}')))
        {
            end += 1;
        }
        end
    }

    fn next_non_space(&self, from: usize) -> Option<u8> {
        self.bytes[from..]
            .iter()
            .copied()
            .find(|byte| !byte.is_ascii_whitespace())
    }

    fn followed_by_key_separator(&self, end: usize) -> bool {
        matches!(self.next_non_space(end), Some(b':' | b'='))
    }

    fn previous_non_space(&self, before: usize) -> Option<u8> {
        self.bytes[..before]
            .iter()
            .rev()
            .copied()
            .find(|byte| !byte.is_ascii_whitespace())
    }

    fn word(&mut self, start: usize, end: usize) {
        if !self.record {
            // Names never change the carried state.
            return;
        }
        let spec = self.spec;
        let word = &self.line[start..end];
        let kind = if spec.markup {
            match self.previous_non_space(start) {
                Some(b'<') => Some(TokenKind::Keyword),
                Some(b'/') if start >= 2 && self.bytes[..start].ends_with(b"</") => {
                    Some(TokenKind::Keyword)
                }
                _ if self.next_non_space(end) == Some(b'=') => Some(TokenKind::Type),
                _ => None,
            }
        } else if spec.contains(spec.keywords, word) {
            Some(TokenKind::Keyword)
        } else if spec.contains(spec.constants, word) {
            Some(TokenKind::Number)
        } else if (spec.keys && self.followed_by_key_separator(end))
            || spec.contains(spec.types, word)
            || (spec.capitalized_types && word.as_bytes()[0].is_ascii_uppercase())
        {
            Some(TokenKind::Type)
        } else if spec.calls && self.is_call(end) {
            Some(TokenKind::Function)
        } else {
            None
        };
        if let Some(kind) = kind {
            self.push(start, end, kind);
        }
    }

    fn is_call(&self, end: usize) -> bool {
        match self.next_non_space(end) {
            Some(b'(') => true,
            Some(b'!') if self.spec.rust_chars => self.bytes.get(end + 1) == Some(&b'('),
            _ => false,
        }
    }

    /// `'a'`, `'\n'` and `'\u{1F600}'` are characters; `'a` and `'static` are lifetimes.
    fn is_char_literal(&self, at: usize) -> bool {
        let rest = &self.line[at + 1..];
        let mut chars = rest.char_indices();
        match chars.next() {
            Some((_, '\\')) => rest[1..].find('\'').is_some_and(|close| close <= 10),
            Some((_, first)) => rest[first.len_utf8()..].starts_with('\''),
            None => false,
        }
    }
}

/// Start state of every diff line, tracked separately for the old side (context and
/// removed lines) and the new side (context and added lines).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxIndex {
    language: Language,
    hunks: Vec<Box<[LexState]>>,
}

impl SyntaxIndex {
    /// Lexes every line of `hunks` once. Run this on a background worker for large diffs.
    #[must_use]
    pub fn build(language: Language, hunks: &[DiffHunk]) -> Self {
        let hunks = hunks
            .iter()
            .map(|hunk| {
                let mut old = LexState::Normal;
                let mut new = LexState::Normal;
                hunk.lines
                    .iter()
                    .map(|line| match line.kind {
                        DiffLineKind::Context => {
                            let start = new;
                            old = next_state(language, &line.content, old);
                            new = next_state(language, &line.content, new);
                            start
                        }
                        DiffLineKind::Added => {
                            let start = new;
                            new = next_state(language, &line.content, new);
                            start
                        }
                        DiffLineKind::Removed => {
                            let start = old;
                            old = next_state(language, &line.content, old);
                            start
                        }
                    })
                    .collect()
            })
            .collect();
        Self { language, hunks }
    }

    /// Language the index was built for.
    #[must_use]
    pub const fn language(&self) -> Language {
        self.language
    }

    /// Highlights one line of the indexed diff. Lines outside the index start in the
    /// normal state.
    #[must_use]
    pub fn highlight(&self, hunk: usize, line: usize, text: &str) -> Vec<Token> {
        let state = self
            .hunks
            .get(hunk)
            .and_then(|states| states.get(line))
            .copied()
            .unwrap_or_default();
        highlight_line(self.language, text, state).0
    }
}

#[cfg(test)]
mod tests;
