use crate::config::{ResolvedTheme, Rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Normal,
    Heading,
    Rule,
    Bold,
    Italic,
    Code,
    Link,
    ListBullet,
    Quote,
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
    pub bold: bool,
}

impl TokenKind {
    pub fn color(self, theme: &ResolvedTheme) -> Rgb {
        match self {
            TokenKind::Normal => theme.foreground,
            TokenKind::Heading => theme.heading,
            TokenKind::Rule => theme.rule,
            TokenKind::Bold => theme.bold,
            TokenKind::Italic => theme.italic,
            TokenKind::Code => theme.code,
            TokenKind::Link => theme.link,
            TokenKind::ListBullet => theme.list_bullet,
            TokenKind::Quote => theme.quote,
            TokenKind::Comment => theme.comment,
        }
    }
}

/// Produce subtle, non-overlapping Markdown syntax spans for a single line.
pub fn highlight_markdown_line(line: &str) -> Vec<Span> {
    if line.is_empty() {
        return Vec::new();
    }

    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();

    // Box-drawing rules / Markdown horizontal rules (`────`, `---`, `***`, `___`)
    if is_rule_line(trimmed) {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Rule,
            bold: false,
        }];
    }

    // HTML / Markdown single-line comments `<!-- ... -->`
    if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Comment,
            bold: false,
        }];
    }

    // Code fence markers ``` or ~~~
    if parse_opening_fence(line).is_some() {
        return highlight_fence_marker_line(line);
    }

    // ATX Headings (`# `, `## `, ...)
    if is_heading(trimmed) {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Heading,
            bold: true,
        }];
    }

    // Blockquotes (`> ...`)
    if trimmed.starts_with('>') {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Quote,
            bold: false,
        }];
    }

    let mut spans = Vec::new();
    let mut pos = 0;

    // Leading list bullet or task checkbox (`- `, `* `, `+ `, `1. `, `- [ ] `, `- [x] `)
    if let Some(bullet_len) = list_prefix_len(trimmed) {
        if indent > 0 {
            spans.push(Span {
                start: 0,
                end: indent,
                kind: TokenKind::Normal,
                bold: false,
            });
        }
        spans.push(Span {
            start: indent,
            end: indent + bullet_len,
            kind: TokenKind::ListBullet,
            bold: true,
        });
        pos = indent + bullet_len;
    }

    // Inline scanning for `code`, **bold**, *italic*, ![alt](url), [text](url), <!-- comment -->
    let bytes = line.as_bytes();
    let mut normal_start = pos;

    while pos < bytes.len() {
        // Inline HTML comment
        if line[pos..].starts_with("<!--")
            && let Some(rel_end) = line[pos + 4..].find("-->")
        {
            push_normal(&mut spans, normal_start, pos);
            let end = pos + 4 + rel_end + 3;
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Comment,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Inline code `...`
        if bytes[pos] == b'`'
            && let Some(rel_end) = line[pos + 1..].find('`')
        {
            push_normal(&mut spans, normal_start, pos);
            let end = pos + 1 + rel_end + 1;
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Code,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Markdown image or link `![alt](url)` or `[text](url)`
        if (bytes[pos] == b'!' && pos + 1 < bytes.len() && bytes[pos + 1] == b'[')
            || bytes[pos] == b'['
        {
            let bracket_start = if bytes[pos] == b'!' { pos + 1 } else { pos };
            if let Some(close_bracket) = line[bracket_start + 1..].find(']') {
                let after_bracket = bracket_start + 1 + close_bracket + 1;
                if after_bracket < bytes.len()
                    && bytes[after_bracket] == b'('
                    && let Some(close_paren) = line[after_bracket + 1..].find(')')
                {
                    push_normal(&mut spans, normal_start, pos);
                    let end = after_bracket + 1 + close_paren + 1;
                    spans.push(Span {
                        start: pos,
                        end,
                        kind: TokenKind::Link,
                        bold: false,
                    });
                    pos = end;
                    normal_start = pos;
                    continue;
                }
            }
        }

        // Bold `**...**`
        if line[pos..].starts_with("**")
            && pos + 2 < bytes.len()
            && !bytes[pos + 2].is_ascii_whitespace()
            && let Some(rel_end) = line[pos + 2..].find("**")
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let end = pos + 2 + rel_end + 2;
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Bold,
                bold: true,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Italic `*...*`
        if bytes[pos] == b'*'
            && pos + 1 < bytes.len()
            && !bytes[pos + 1].is_ascii_whitespace()
            && bytes[pos + 1] != b'*'
            && let Some(rel_end) = line[pos + 1..].find('*')
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let end = pos + 1 + rel_end + 1;
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Italic,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Advance one UTF-8 character safely
        let ch_len = line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        pos += ch_len;
    }

    push_normal(&mut spans, normal_start, bytes.len());
    spans
}

fn push_normal(spans: &mut Vec<Span>, start: usize, end: usize) {
    if start < end {
        spans.push(Span {
            start,
            end,
            kind: TokenKind::Normal,
            bold: false,
        });
    }
}

fn is_heading(trimmed: &str) -> bool {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    hashes >= 1 && hashes <= 6 && trimmed.as_bytes().get(hashes) == Some(&b' ')
}

fn is_rule_line(trimmed: &str) -> bool {
    if trimmed.starts_with("────") {
        return true;
    }
    let no_space: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if no_space.len() >= 3 {
        let first = no_space.chars().next().unwrap();
        if matches!(first, '-' | '*' | '_' | '─') && no_space.chars().all(|c| c == first) {
            return true;
        }
    }
    false
}

fn list_prefix_len(trimmed: &str) -> Option<usize> {
    // Task list `- [ ] ` / `- [x] `
    for prefix in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "* [X] "] {
        if trimmed.starts_with(prefix) {
            return Some(prefix.len());
        }
    }
    // Unordered bullet `- `, `* `, `+ `
    for prefix in ["- ", "* ", "+ "] {
        if trimmed.starts_with(prefix) {
            return Some(prefix.len());
        }
    }
    // Ordered list `1. ` / `12) `
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let rest = &trimmed[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return Some(digits + 2);
        }
    }
    None
}

/// Produce subtle, non-overlapping TOML syntax spans for a single line (used when editing config.toml).
pub fn highlight_toml_line(line: &str) -> Vec<Span> {
    if line.is_empty() {
        return Vec::new();
    }
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Comment,
            bold: false,
        }];
    }
    if trimmed.starts_with('[') && trimmed.trim_end().ends_with(']') {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Heading,
            bold: true,
        }];
    }

    // Split off an inline `#` comment outside quotes
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut comment_start = None;
    let mut eq_pos = None;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '=' if !in_double && !in_single && eq_pos.is_none() => eq_pos = Some(idx),
            '#' if !in_double && !in_single => {
                comment_start = Some(idx);
                break;
            }
            _ => {}
        }
    }

    let code_end = comment_start.unwrap_or(line.len());
    let mut spans = Vec::new();
    if let Some(eq) = eq_pos
        && eq < code_end
    {
        spans.push(Span {
            start: 0,
            end: eq,
            kind: TokenKind::Link,
            bold: false,
        });
        if eq < code_end {
            spans.push(Span {
                start: eq,
                end: code_end,
                kind: TokenKind::Normal,
                bold: false,
            });
        }
    } else if code_end > 0 {
        spans.push(Span {
            start: 0,
            end: code_end,
            kind: TokenKind::Normal,
            bold: false,
        });
    }

    if let Some(cs) = comment_start {
        spans.push(Span {
            start: cs,
            end: line.len(),
            kind: TokenKind::Comment,
            bold: false,
        });
    }
    spans
}

/// Multi-line state for Markdown highlighting (tracks active fenced code blocks and block comments).
#[derive(Debug, Clone, Default)]
pub struct MarkdownHighlightState {
    fence: Option<FenceState>,
}

#[derive(Debug, Clone)]
struct FenceState {
    marker: u8,
    marker_len: usize,
    lang: CodeLang,
    in_block_comment: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeLang {
    Plain,
    Rust,
    Python,
    Shell,
    JsTs,
    CFamily,
    Json,
    Toml,
    Yaml,
    Sql,
    Lisp,
    HtmlXml,
    Css,
    Diff,
}

impl CodeLang {
    fn from_info(info: &str) -> Self {
        let tag = info
            .trim()
            .split(|c: char| c.is_whitespace() || c == ',' || c == '{' || c == ';')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match tag.as_str() {
            "rs" | "rust" => Self::Rust,
            "py" | "python" | "python3" | "py3" => Self::Python,
            "sh" | "bash" | "zsh" | "shell" | "fish" | "console" => Self::Shell,
            "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "mjs" | "cjs" => {
                Self::JsTs
            }
            "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "go" | "golang" | "java" | "cs"
            | "csharp" | "swift" | "kt" | "kotlin" | "zig" | "php" => Self::CFamily,
            "json" | "jsonc" | "json5" => Self::Json,
            "toml" | "ini" | "conf" | "cfg" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" | "postgres" | "postgresql" | "sqlite" | "mysql" => Self::Sql,
            "elisp" | "emacs-lisp" | "lisp" | "el" | "scm" | "scheme" | "clj" | "clojure" => {
                Self::Lisp
            }
            "html" | "htm" | "xml" | "svg" => Self::HtmlXml,
            "css" | "scss" | "sass" | "less" => Self::Css,
            "diff" | "patch" => Self::Diff,
            _ => Self::Plain,
        }
    }
}

/// Highlight a Markdown line while tracking fenced code blocks (` ```lang ` / `~~~lang`) across lines.
pub fn highlight_markdown_line_with_state(
    line: &str,
    state: &mut MarkdownHighlightState,
) -> Vec<Span> {
    if let Some(fence) = state.fence.as_mut() {
        if is_closing_fence(line, fence.marker, fence.marker_len) {
            state.fence = None;
            return vec![Span {
                start: 0,
                end: line.len(),
                kind: TokenKind::Comment,
                bold: false,
            }];
        }
        return highlight_code_line(line, fence.lang, &mut fence.in_block_comment);
    }

    if let Some((marker, marker_len, lang)) = parse_opening_fence(line) {
        state.fence = Some(FenceState {
            marker,
            marker_len,
            lang,
            in_block_comment: false,
        });
        return highlight_fence_marker_line(line);
    }

    highlight_markdown_line(line)
}

/// Return a per-line mask where `true` marks lines that belong to a fenced code block
/// (opening fence, body lines, or closing fence). Used by heading navigation and narrowing
/// so `# comments` inside code blocks are never mistaken for Markdown headings.
pub fn fenced_line_mask(lines: &[String]) -> Vec<bool> {
    let mut mask = Vec::with_capacity(lines.len());
    let mut active: Option<(u8, usize)> = None;
    for line in lines {
        if let Some((marker, marker_len)) = active {
            mask.push(true);
            if is_closing_fence(line, marker, marker_len) {
                active = None;
            }
        } else if let Some((marker, marker_len, _)) = parse_opening_fence(line) {
            mask.push(true);
            active = Some((marker, marker_len));
        } else {
            mask.push(false);
        }
    }
    mask
}

fn parse_opening_fence(line: &str) -> Option<(u8, usize, CodeLang)> {
    let trimmed = line.trim_start();
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let marker_len = trimmed.bytes().take_while(|&b| b == first).count();
    if marker_len < 3 {
        return None;
    }
    let info = &trimmed[marker_len..];
    // CommonMark: backtick fence info strings cannot contain backticks (prevents matching inline ```code```).
    if first == b'`' && info.contains('`') {
        return None;
    }
    Some((first, marker_len, CodeLang::from_info(info)))
}

fn is_closing_fence(line: &str, marker: u8, min_len: usize) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed.bytes().take_while(|&b| b == marker).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn highlight_fence_marker_line(line: &str) -> Vec<Span> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let first = match trimmed.as_bytes().first() {
        Some(&b) => b,
        None => return Vec::new(),
    };
    let marker_len = trimmed.bytes().take_while(|&b| b == first).count();
    let marker_end = indent + marker_len;
    let mut spans = vec![Span {
        start: 0,
        end: marker_end,
        kind: TokenKind::Comment,
        bold: false,
    }];
    if marker_end < line.len() {
        spans.push(Span {
            start: marker_end,
            end: line.len(),
            kind: TokenKind::Code,
            bold: true,
        });
    }
    spans
}

fn highlight_code_line(line: &str, lang: CodeLang, in_block_comment: &mut bool) -> Vec<Span> {
    if line.is_empty() {
        return Vec::new();
    }
    match lang {
        CodeLang::Plain => vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Code,
            bold: false,
        }],
        CodeLang::Toml => highlight_toml_line(line),
        CodeLang::Diff => highlight_diff_line(line),
        CodeLang::Yaml => highlight_yaml_line(line),
        CodeLang::Json => highlight_json_line(line, in_block_comment),
        CodeLang::Lisp => highlight_lisp_line(line),
        CodeLang::HtmlXml => highlight_html_line(line, in_block_comment),
        CodeLang::Rust
        | CodeLang::Python
        | CodeLang::Shell
        | CodeLang::JsTs
        | CodeLang::CFamily
        | CodeLang::Sql
        | CodeLang::Css => highlight_general_code_line(line, lang, in_block_comment),
    }
}

fn highlight_diff_line(line: &str) -> Vec<Span> {
    let (kind, bold) = if line.starts_with("@@") {
        (TokenKind::Heading, true)
    } else if line.starts_with("+++")
        || line.starts_with("---")
        || line.starts_with("diff ")
        || line.starts_with("index ")
    {
        (TokenKind::Link, true)
    } else if line.starts_with('+') {
        (TokenKind::Code, false)
    } else if line.starts_with('-') {
        (TokenKind::Quote, false)
    } else {
        (TokenKind::Normal, false)
    };
    vec![Span {
        start: 0,
        end: line.len(),
        kind,
        bold,
    }]
}

fn highlight_yaml_line(line: &str) -> Vec<Span> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if trimmed.starts_with('#') {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Comment,
            bold: false,
        }];
    }
    if trimmed == "---" || trimmed == "..." {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Rule,
            bold: false,
        }];
    }

    let mut spans = Vec::new();
    let mut pos = indent;
    push_normal(&mut spans, 0, indent);

    if trimmed.starts_with("- ") {
        spans.push(Span {
            start: pos,
            end: pos + 2,
            kind: TokenKind::ListBullet,
            bold: true,
        });
        pos += 2;
    }

    // Detect `key:` before any quotes or `#`
    let rest = &line[pos..];
    if let Some(colon_rel) = find_yaml_colon(rest) {
        let key_end = pos + colon_rel;
        if key_end > pos {
            spans.push(Span {
                start: pos,
                end: key_end,
                kind: TokenKind::Link,
                bold: false,
            });
        }
        spans.push(Span {
            start: key_end,
            end: key_end + 1,
            kind: TokenKind::Normal,
            bold: false,
        });
        pos = key_end + 1;
    }

    // Highlight value portion (strings, comments, numbers, booleans)
    let mut dummy = false;
    let tail_spans = highlight_general_code_line(&line[pos..], CodeLang::Python, &mut dummy);
    for mut sp in tail_spans {
        sp.start += pos;
        sp.end += pos;
        spans.push(sp);
    }
    spans
}

fn find_yaml_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' | b'\'' | b'#' => return None,
            b':' => {
                if i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace() {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn highlight_json_line(line: &str, in_block_comment: &mut bool) -> Vec<Span> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut pos = 0;
    let mut normal_start = 0;

    while pos < bytes.len() {
        if *in_block_comment {
            if let Some(rel) = line[pos..].find("*/") {
                let end = pos + rel + 2;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                *in_block_comment = false;
                pos = end;
                normal_start = pos;
                continue;
            } else {
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
        }
        if line[pos..].starts_with("//") {
            push_normal(&mut spans, normal_start, pos);
            spans.push(Span {
                start: pos,
                end: bytes.len(),
                kind: TokenKind::Comment,
                bold: false,
            });
            return spans;
        }
        if line[pos..].starts_with("/*") {
            push_normal(&mut spans, normal_start, pos);
            if let Some(rel) = line[pos + 2..].find("*/") {
                let end = pos + 2 + rel + 2;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
            } else {
                *in_block_comment = true;
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
            continue;
        }
        if bytes[pos] == b'"' {
            push_normal(&mut spans, normal_start, pos);
            let end = scan_quoted_string(line, pos, b'"');
            let is_key = line[end..].trim_start().starts_with(':');
            spans.push(Span {
                start: pos,
                end,
                kind: if is_key {
                    TokenKind::Link
                } else {
                    TokenKind::Code
                },
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if (bytes[pos].is_ascii_digit()
            || (bytes[pos] == b'-'
                && pos + 1 < bytes.len()
                && bytes[pos + 1].is_ascii_digit()))
            && (pos == 0 || !is_ident_continue(bytes[pos - 1]))
        {
            push_normal(&mut spans, normal_start, pos);
            let end = scan_number(bytes, pos);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::ListBullet,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos].is_ascii_alphabetic() {
            let end = scan_ascii_ident(bytes, pos);
            let word = &line[pos..end];
            if matches!(word, "true" | "false" | "null") {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::ListBullet,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            pos = end;
            continue;
        }
        pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    push_normal(&mut spans, normal_start, bytes.len());
    spans
}

fn highlight_lisp_line(line: &str) -> Vec<Span> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut pos = 0;
    let mut normal_start = 0;

    while pos < bytes.len() {
        if bytes[pos] == b';' {
            push_normal(&mut spans, normal_start, pos);
            spans.push(Span {
                start: pos,
                end: bytes.len(),
                kind: TokenKind::Comment,
                bold: false,
            });
            return spans;
        }
        if bytes[pos] == b'"' {
            push_normal(&mut spans, normal_start, pos);
            let end = scan_quoted_string(line, pos, b'"');
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Code,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos] == b':' && pos + 1 < bytes.len() && is_lisp_sym_char(bytes[pos + 1]) {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            while end < bytes.len() && is_lisp_sym_char(bytes[end]) {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Link,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos].is_ascii_digit() && (pos == 0 || !is_lisp_sym_char(bytes[pos - 1])) {
            push_normal(&mut spans, normal_start, pos);
            let end = scan_number(bytes, pos);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::ListBullet,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if is_lisp_sym_start(bytes[pos]) && (pos == 0 || !is_lisp_sym_char(bytes[pos - 1])) {
            let mut end = pos + 1;
            while end < bytes.len() && is_lisp_sym_char(bytes[end]) {
                end += 1;
            }
            let sym = &line[pos..end];
            if is_lisp_keyword(sym) {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Heading,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            } else if matches!(sym, "t" | "nil" | "true" | "false") {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::ListBullet,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            pos = end;
            continue;
        }
        pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    push_normal(&mut spans, normal_start, bytes.len());
    spans
}

fn highlight_html_line(line: &str, in_block_comment: &mut bool) -> Vec<Span> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut pos = 0;
    let mut normal_start = 0;

    while pos < bytes.len() {
        if *in_block_comment {
            if let Some(rel) = line[pos..].find("-->") {
                let end = pos + rel + 3;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                *in_block_comment = false;
                pos = end;
                normal_start = pos;
                continue;
            } else {
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
        }
        if line[pos..].starts_with("<!--") {
            push_normal(&mut spans, normal_start, pos);
            if let Some(rel) = line[pos + 4..].find("-->") {
                let end = pos + 4 + rel + 3;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
            } else {
                *in_block_comment = true;
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
            continue;
        }
        if bytes[pos] == b'"' || bytes[pos] == b'\'' {
            let quote = bytes[pos];
            push_normal(&mut spans, normal_start, pos);
            let end = scan_quoted_string(line, pos, quote);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Code,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos] == b'<'
            && pos + 1 < bytes.len()
            && (bytes[pos + 1].is_ascii_alphabetic()
                || bytes[pos + 1] == b'/'
                || bytes[pos + 1] == b'!'
                || bytes[pos + 1] == b'?')
        {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            if end < bytes.len() && matches!(bytes[end], b'/' | b'!' | b'?') {
                end += 1;
            }
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'-' | b'_' | b':'))
            {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Link,
                bold: true,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos] == b'>' || line[pos..].starts_with("/>") {
            push_normal(&mut spans, normal_start, pos);
            let end = if bytes[pos] == b'/' { pos + 2 } else { pos + 1 };
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Link,
                bold: true,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    push_normal(&mut spans, normal_start, bytes.len());
    spans
}

fn highlight_general_code_line(
    line: &str,
    lang: CodeLang,
    in_block_comment: &mut bool,
) -> Vec<Span> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut pos = 0;
    let mut normal_start = 0;

    let has_c_comments = matches!(
        lang,
        CodeLang::Rust | CodeLang::JsTs | CodeLang::CFamily | CodeLang::Css
    );
    let has_slash_line_comment = matches!(
        lang,
        CodeLang::Rust | CodeLang::JsTs | CodeLang::CFamily
    );
    let has_hash_comment = matches!(lang, CodeLang::Python | CodeLang::Shell);
    let has_dash_comment = matches!(lang, CodeLang::Sql);
    let has_block_comments = has_c_comments || matches!(lang, CodeLang::Sql);

    while pos < bytes.len() {
        // Multi-line /* ... */ block comment continuation
        if *in_block_comment {
            if let Some(rel) = line[pos..].find("*/") {
                let end = pos + rel + 2;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                *in_block_comment = false;
                pos = end;
                normal_start = pos;
                continue;
            } else {
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
        }

        // Line comments: `//`, `#`, `--`
        if (has_slash_line_comment && line[pos..].starts_with("//"))
            || (has_dash_comment && line[pos..].starts_with("--"))
            || (has_hash_comment
                && bytes[pos] == b'#'
                && (lang != CodeLang::Shell
                    || pos == 0
                    || bytes[pos - 1].is_ascii_whitespace()))
        {
            push_normal(&mut spans, normal_start, pos);
            spans.push(Span {
                start: pos,
                end: bytes.len(),
                kind: TokenKind::Comment,
                bold: false,
            });
            return spans;
        }

        // Block comments: `/* ... */`
        if has_block_comments && line[pos..].starts_with("/*") {
            push_normal(&mut spans, normal_start, pos);
            if let Some(rel) = line[pos + 2..].find("*/") {
                let end = pos + 2 + rel + 2;
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Comment,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
            } else {
                *in_block_comment = true;
                spans.push(Span {
                    start: pos,
                    end: bytes.len(),
                    kind: TokenKind::Comment,
                    bold: false,
                });
                return spans;
            }
            continue;
        }

        // Rust attributes `#[...]` / `#![...]` or C preprocessor `#include`
        if bytes[pos] == b'#'
            && matches!(lang, CodeLang::Rust | CodeLang::CFamily)
            && line[..pos].trim().is_empty()
        {
            push_normal(&mut spans, normal_start, pos);
            let end = if lang == CodeLang::CFamily {
                let mut e = pos + 1;
                while e < bytes.len() && bytes[e].is_ascii_whitespace() {
                    e += 1;
                }
                while e < bytes.len() && is_ident_continue(bytes[e]) {
                    e += 1;
                }
                e
            } else {
                bytes.len()
            };
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Link,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Python decorators `@foo`
        if lang == CodeLang::Python && bytes[pos] == b'@' && line[..pos].trim().is_empty() {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            while end < bytes.len()
                && (is_ident_continue(bytes[end]) || bytes[end] == b'.')
            {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Link,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Shell variables `$VAR` / `${VAR}`
        if lang == CodeLang::Shell && bytes[pos] == b'$' && pos + 1 < bytes.len() {
            let next = bytes[pos + 1];
            let end = if next == b'{' {
                line[pos + 2..]
                    .find('}')
                    .map(|r| pos + 2 + r + 1)
                    .unwrap_or(pos + 2)
            } else if next.is_ascii_alphanumeric() || matches!(next, b'_' | b'?' | b'@' | b'#' | b'*' | b'$') {
                let mut e = pos + 2;
                if next.is_ascii_alphabetic() || next == b'_' {
                    while e < bytes.len() && is_ident_continue(bytes[e]) {
                        e += 1;
                    }
                }
                e
            } else {
                pos
            };
            if end > pos {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Link,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
        }

        // CSS hex colors `#0B1020`
        if lang == CodeLang::Css
            && bytes[pos] == b'#'
            && pos + 1 < bytes.len()
            && bytes[pos + 1].is_ascii_hexdigit()
        {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::ListBullet,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Strings: `"..."`, `'...'`, and JS template `` `...` ``
        if bytes[pos] == b'"' || (lang == CodeLang::JsTs && bytes[pos] == b'`') {
            let quote = bytes[pos];
            push_normal(&mut spans, normal_start, pos);
            let end = scan_quoted_string(line, pos, quote);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::Code,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos] == b'\'' {
            if lang == CodeLang::Rust {
                if let Some(end) = scan_rust_char_literal(line, pos) {
                    push_normal(&mut spans, normal_start, pos);
                    spans.push(Span {
                        start: pos,
                        end,
                        kind: TokenKind::Code,
                        bold: false,
                    });
                    pos = end;
                    normal_start = pos;
                    continue;
                } else if pos + 1 < bytes.len()
                    && (bytes[pos + 1].is_ascii_alphabetic() || bytes[pos + 1] == b'_')
                {
                    // Rust lifetime `'a` / `'static`
                    push_normal(&mut spans, normal_start, pos);
                    let end = scan_ascii_ident(bytes, pos + 1);
                    spans.push(Span {
                        start: pos,
                        end,
                        kind: TokenKind::Italic,
                        bold: false,
                    });
                    pos = end;
                    normal_start = pos;
                    continue;
                }
            } else {
                push_normal(&mut spans, normal_start, pos);
                let end = scan_quoted_string(line, pos, b'\'');
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Code,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
        }

        // Numbers (decimal, hex, binary, float)
        if bytes[pos].is_ascii_digit() && (pos == 0 || !is_ident_continue(bytes[pos - 1])) {
            push_normal(&mut spans, normal_start, pos);
            let end = scan_number(bytes, pos);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::ListBullet,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Identifiers, keywords, literals, types, macros
        if is_ident_start(bytes[pos]) {
            let end = scan_ascii_ident(bytes, pos);
            let word = &line[pos..end];
            if lang == CodeLang::Rust && end < bytes.len() && bytes[end] == b'!' {
                // Rust macro invocation `println!`
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end: end + 1,
                    kind: TokenKind::Link,
                    bold: false,
                });
                pos = end + 1;
                normal_start = pos;
                continue;
            }
            if is_keyword(lang, word) {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Heading,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            if is_literal_word(lang, word) {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::ListBullet,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            if matches!(lang, CodeLang::Rust | CodeLang::JsTs | CodeLang::CFamily)
                && word.as_bytes()[0].is_ascii_uppercase()
                && word.bytes().any(|b| b.is_ascii_lowercase())
            {
                // PascalCase type name (`String`, `Option`, `Vec`, `HashMap`, ...)
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::Link,
                    bold: false,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            pos = end;
            continue;
        }

        pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    push_normal(&mut spans, normal_start, bytes.len());
    spans
}

fn scan_quoted_string(line: &str, start: usize, quote: u8) -> usize {
    let bytes = line.as_bytes();
    let mut i = start + 1;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if b == quote {
            return i + 1;
        }
        i += line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    bytes.len()
}

fn scan_rust_char_literal(line: &str, start: usize) -> Option<usize> {
    let rest = &line[start + 1..];
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if first == '\'' {
        return None;
    }
    if first == '\\' {
        // Escaped char like `'\n'`, `'\''`, `'\x7f'`, `'\u{1F600}'`
        for (rel, c) in chars {
            if c == '\'' {
                return Some(start + 1 + rel + 1);
            }
            if rel > 12 {
                return None;
            }
        }
        None
    } else {
        let (rel, next) = chars.next()?;
        if next == '\'' {
            Some(start + 1 + rel + 1)
        } else {
            None
        }
    }
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    if i + 1 < bytes.len()
        && bytes[i] == b'0'
        && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
    {
        i += 2;
        while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
        return i;
    }
    let mut seen_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() || b == b'_' {
            i += 1;
        } else if b == b'.' && !seen_dot && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            seen_dot = true;
            i += 1;
        } else {
            break;
        }
    }
    // Optional unit/type suffix (`usize`, `f32`, `px`, `ms`, `rem`)
    while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
        i += 1;
    }
    i
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_ascii_ident(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() && is_ident_continue(bytes[i]) {
        i += 1;
    }
    i
}

fn is_lisp_sym_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'*' | b'+' | b'-' | b'/' | b'<' | b'>' | b'=')
}

fn is_lisp_sym_char(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(b, b'-' | b'_' | b'*' | b'+' | b'/' | b'?' | b'!' | b'<' | b'>' | b'=')
}

fn is_lisp_keyword(sym: &str) -> bool {
    matches!(
        sym,
        "defun"
            | "defmacro"
            | "defvar"
            | "defcustom"
            | "defconst"
            | "defn"
            | "def"
            | "define"
            | "setq"
            | "setf"
            | "let"
            | "let*"
            | "lambda"
            | "fn"
            | "if"
            | "when"
            | "unless"
            | "cond"
            | "case"
            | "progn"
            | "do"
            | "loop"
            | "dolist"
            | "dotimes"
            | "while"
            | "require"
            | "provide"
            | "use-package"
            | "global-set-key"
            | "define-key"
            | "add-hook"
            | "interactive"
            | "and"
            | "or"
            | "not"
            | "quote"
    )
}

fn is_keyword(lang: CodeLang, word: &str) -> bool {
    match lang {
        CodeLang::Rust => matches!(
            word,
            "fn" | "let"
                | "mut"
                | "pub"
                | "struct"
                | "enum"
                | "impl"
                | "trait"
                | "for"
                | "in"
                | "while"
                | "loop"
                | "match"
                | "if"
                | "else"
                | "return"
                | "use"
                | "mod"
                | "crate"
                | "self"
                | "Self"
                | "super"
                | "where"
                | "async"
                | "await"
                | "move"
                | "ref"
                | "const"
                | "static"
                | "type"
                | "as"
                | "break"
                | "continue"
                | "unsafe"
                | "extern"
                | "dyn"
        ),
        CodeLang::Python => matches!(
            word,
            "def"
                | "class"
                | "return"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "in"
                | "while"
                | "break"
                | "continue"
                | "import"
                | "from"
                | "as"
                | "with"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "pass"
                | "yield"
                | "lambda"
                | "and"
                | "or"
                | "not"
                | "is"
                | "async"
                | "await"
                | "global"
                | "nonlocal"
                | "del"
                | "assert"
                | "match"
                | "case"
        ),
        CodeLang::Shell => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "do"
                | "done"
                | "while"
                | "until"
                | "case"
                | "esac"
                | "in"
                | "function"
                | "local"
                | "export"
                | "return"
                | "exit"
                | "set"
                | "unset"
                | "readonly"
                | "shift"
                | "source"
                | "echo"
                | "printf"
                | "cd"
                | "sudo"
        ),
        CodeLang::JsTs => matches!(
            word,
            "function"
                | "const"
                | "let"
                | "var"
                | "return"
                | "if"
                | "else"
                | "for"
                | "of"
                | "in"
                | "while"
                | "do"
                | "switch"
                | "case"
                | "default"
                | "break"
                | "continue"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "new"
                | "class"
                | "extends"
                | "implements"
                | "interface"
                | "type"
                | "enum"
                | "import"
                | "export"
                | "from"
                | "as"
                | "async"
                | "await"
                | "yield"
                | "typeof"
                | "instanceof"
                | "void"
                | "delete"
                | "this"
                | "super"
                | "public"
                | "private"
                | "protected"
                | "readonly"
        ),
        CodeLang::CFamily => matches!(
            word,
            "func"
                | "package"
                | "defer"
                | "go"
                | "chan"
                | "select"
                | "struct"
                | "interface"
                | "map"
                | "range"
                | "var"
                | "const"
                | "type"
                | "if"
                | "else"
                | "for"
                | "while"
                | "do"
                | "switch"
                | "case"
                | "default"
                | "break"
                | "continue"
                | "return"
                | "void"
                | "int"
                | "char"
                | "float"
                | "double"
                | "bool"
                | "long"
                | "short"
                | "unsigned"
                | "signed"
                | "static"
                | "extern"
                | "sizeof"
                | "typedef"
                | "enum"
                | "union"
                | "class"
                | "public"
                | "private"
                | "protected"
                | "virtual"
                | "override"
                | "template"
                | "typename"
                | "namespace"
                | "using"
                | "new"
                | "delete"
                | "auto"
                | "try"
                | "catch"
                | "throw"
                | "final"
                | "abstract"
                | "extends"
                | "implements"
                | "import"
                | "fn"
                | "pub"
                | "comptime"
                | "orelse"
                | "errdefer"
        ),
        CodeLang::Sql => {
            let up = word.to_ascii_uppercase();
            matches!(
                up.as_str(),
                "SELECT"
                    | "FROM"
                    | "WHERE"
                    | "JOIN"
                    | "LEFT"
                    | "RIGHT"
                    | "INNER"
                    | "OUTER"
                    | "CROSS"
                    | "ON"
                    | "AS"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "IN"
                    | "IS"
                    | "INSERT"
                    | "INTO"
                    | "VALUES"
                    | "UPDATE"
                    | "SET"
                    | "DELETE"
                    | "CREATE"
                    | "ALTER"
                    | "DROP"
                    | "TABLE"
                    | "INDEX"
                    | "VIEW"
                    | "GROUP"
                    | "BY"
                    | "ORDER"
                    | "ASC"
                    | "DESC"
                    | "LIMIT"
                    | "OFFSET"
                    | "HAVING"
                    | "DISTINCT"
                    | "UNION"
                    | "ALL"
                    | "CASE"
                    | "WHEN"
                    | "THEN"
                    | "ELSE"
                    | "END"
                    | "WITH"
                    | "RETURNING"
                    | "PRIMARY"
                    | "KEY"
                    | "FOREIGN"
                    | "REFERENCES"
            )
        }
        CodeLang::Css => matches!(
            word,
            "important" | "inherit" | "initial" | "unset" | "none" | "auto" | "flex" | "grid"
                | "block" | "inline" | "solid" | "dashed" | "relative" | "absolute" | "fixed"
        ),
        _ => false,
    }
}

fn is_literal_word(lang: CodeLang, word: &str) -> bool {
    match lang {
        CodeLang::Rust => matches!(word, "true" | "false" | "Some" | "None" | "Ok" | "Err"),
        CodeLang::Python => matches!(word, "True" | "False" | "None" | "self"),
        CodeLang::Shell => matches!(word, "true" | "false"),
        CodeLang::JsTs => matches!(word, "true" | "false" | "null" | "undefined" | "NaN"),
        CodeLang::CFamily => matches!(word, "true" | "false" | "null" | "nil" | "NULL" | "nullptr"),
        CodeLang::Sql => {
            let up = word.to_ascii_uppercase();
            matches!(up.as_str(), "TRUE" | "FALSE" | "NULL")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_headings_rules_and_inline_elements() {
        let h = highlight_markdown_line("##  Sun 2026-12-06 23:25");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].kind, TokenKind::Heading);
        assert!(h[0].bold);

        let b = highlight_markdown_line(
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
        );
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].kind, TokenKind::Heading);
        assert!(b[0].bold);

        let r = highlight_markdown_line("────────────────────────");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].kind, TokenKind::Rule);

        let mixed = highlight_markdown_line("- See `code` and ![](assets/a.png) **now**");
        assert!(mixed.iter().any(|s| s.kind == TokenKind::ListBullet));
        assert!(mixed.iter().any(|s| s.kind == TokenKind::Code));
        assert!(mixed.iter().any(|s| s.kind == TokenKind::Link));
        assert!(mixed.iter().any(|s| s.kind == TokenKind::Bold));
    }

    #[test]
    fn highlights_toml_comments_sections_and_keys() {
        let c = highlight_toml_line("# a comment");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, TokenKind::Comment);

        let s = highlight_toml_line("[backups]");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, TokenKind::Heading);
        assert!(s[0].bold);

        let kv = highlight_toml_line("max_count = 30 # keep");
        assert!(kv.iter().any(|sp| sp.kind == TokenKind::Link));
        assert!(kv.iter().any(|sp| sp.kind == TokenKind::Comment));
    }

    #[test]
    fn highlights_fenced_code_blocks_by_language_and_multiline_comments() {
        let mut st = MarkdownHighlightState::default();

        // Rust fence: keywords, strings, macros, types, lifetimes, and multi-line /* */ comments
        let open = highlight_markdown_line_with_state("```rust", &mut st);
        assert!(open.iter().any(|s| s.kind == TokenKind::Comment));
        assert!(open.iter().any(|s| s.kind == TokenKind::Code && s.bold));

        let rs = highlight_markdown_line_with_state(
            "pub fn greet<'a>(name: &'a str) -> String { println!(\"hi\"); /* start",
            &mut st,
        );
        assert!(rs.iter().any(|s| s.kind == TokenKind::Heading && s.bold)); // pub, fn
        assert!(rs.iter().any(|s| s.kind == TokenKind::Italic)); // 'a lifetime
        assert!(rs.iter().any(|s| s.kind == TokenKind::Link)); // String / println!
        assert!(rs.iter().any(|s| s.kind == TokenKind::Code)); // "hi"
        assert!(rs.iter().any(|s| s.kind == TokenKind::Comment)); // /* start

        let mid = highlight_markdown_line_with_state("still a comment */ let x = 42;", &mut st);
        assert_eq!(mid[0].kind, TokenKind::Comment);
        assert!(mid.iter().any(|s| s.kind == TokenKind::Heading)); // let
        assert!(mid.iter().any(|s| s.kind == TokenKind::ListBullet)); // 42

        let close = highlight_markdown_line_with_state("```", &mut st);
        assert_eq!(close.len(), 1);
        assert_eq!(close[0].kind, TokenKind::Comment);

        // Bash fence: `# comment` MUST be Comment (NOT Markdown Heading!), `$VAR` -> Link
        highlight_markdown_line_with_state("```bash", &mut st);
        let sh_comment = highlight_markdown_line_with_state("# bash comment", &mut st);
        assert_eq!(sh_comment.len(), 1);
        assert_eq!(sh_comment[0].kind, TokenKind::Comment);
        let sh_line = highlight_markdown_line_with_state("echo \"$HOME\"", &mut st);
        assert!(sh_line.iter().any(|s| s.kind == TokenKind::Heading)); // echo
        assert!(sh_line.iter().any(|s| s.kind == TokenKind::Code)); // "$HOME"
        highlight_markdown_line_with_state("```", &mut st);

        // JSON fence: keys -> Link, values -> Code, numbers/bools -> ListBullet
        highlight_markdown_line_with_state("```json", &mut st);
        let json_line = highlight_markdown_line_with_state("  \"name\": \"agdelt\",", &mut st);
        assert!(json_line.iter().any(|s| s.kind == TokenKind::Link));
        assert!(json_line.iter().any(|s| s.kind == TokenKind::Code));
        highlight_markdown_line_with_state("```", &mut st);

        // Emacs Lisp fence: `;` comments, `defun` keyword, `:keyword`
        highlight_markdown_line_with_state("```elisp", &mut st);
        let el_line =
            highlight_markdown_line_with_state("(use-package multiple-cursors :bind t) ; mc", &mut st);
        assert!(el_line.iter().any(|s| s.kind == TokenKind::Heading)); // use-package
        assert!(el_line.iter().any(|s| s.kind == TokenKind::Link)); // :bind
        assert!(el_line.iter().any(|s| s.kind == TokenKind::ListBullet)); // t
        assert!(el_line.iter().any(|s| s.kind == TokenKind::Comment)); // ; mc
        highlight_markdown_line_with_state("```", &mut st);

        // Back outside fence: Markdown headings resume normally!
        let md = highlight_markdown_line_with_state("##  Back to Markdown", &mut st);
        assert_eq!(md.len(), 1);
        assert_eq!(md[0].kind, TokenKind::Heading);
    }

    #[test]
    fn fenced_line_mask_handles_tilde_and_longer_backtick_fences() {
        let lines: Vec<String> = vec![
            "# Title",
            "````markdown",
            "```bash",
            "# nested comment",
            "```",
            "````",
            "## Real Heading",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            fenced_line_mask(&lines),
            vec![false, true, true, true, true, true, false]
        );
    }
}
