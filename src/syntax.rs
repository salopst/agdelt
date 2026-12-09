use crate::config::{ResolvedTheme, Rgb};
use std::sync::OnceLock;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Normal,
    Heading,
    Rule,
    Bold,
    Italic,
    BoldItalic,
    Strikethrough,
    Highlight,
    Subscript,
    Superscript,
    MarkupDelim,
    Code,
    Link,
    ListBullet,
    Quote,
    Comment,
    // Expressive syntax tokens (used inside fenced code blocks & TOML)
    SynKeyword,
    SynString,
    SynNumber,
    SynFunction,
    SynType,
    SynVariable,
    SynOperator,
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
            TokenKind::BoldItalic => theme.bold,
            TokenKind::Strikethrough => theme.comment,
            TokenKind::Highlight => theme.bold,
            TokenKind::Subscript => theme.code,
            TokenKind::Superscript => theme.code,
            TokenKind::MarkupDelim => theme.comment,
            TokenKind::Code => theme.code,
            TokenKind::Link => theme.link,
            TokenKind::ListBullet => theme.list_bullet,
            TokenKind::Quote => theme.quote,
            TokenKind::Comment => theme.comment,
            TokenKind::SynKeyword => theme.syn_keyword,
            TokenKind::SynString => theme.syn_string,
            TokenKind::SynNumber => theme.syn_number,
            TokenKind::SynFunction => theme.syn_function,
            TokenKind::SynType => theme.syn_type,
            TokenKind::SynVariable => theme.syn_variable,
            TokenKind::SynOperator => theme.syn_operator,
        }
    }

    pub const fn is_italic(self) -> bool {
        matches!(self, Self::Italic | Self::BoldItalic)
    }

    pub const fn is_strikethrough(self) -> bool {
        matches!(self, Self::Strikethrough)
    }

    pub const fn is_highlight(self) -> bool {
        matches!(self, Self::Highlight)
    }

    pub const fn is_subscript(self) -> bool {
        matches!(self, Self::Subscript)
    }

    pub const fn is_superscript(self) -> bool {
        matches!(self, Self::Superscript)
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

        // Highlight `==...==` (Obsidian / iA Writer / Markdown-it-mark)
        if line[pos..].starts_with("==")
            && pos + 2 < bytes.len()
            && !bytes[pos + 2].is_ascii_whitespace()
            && bytes[pos + 2] != b'='
            && let Some(rel_end) = line[pos + 2..].find("==")
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 2;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 2;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Highlight,
                bold: false,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Strikethrough `~~...~~`
        if line[pos..].starts_with("~~")
            && pos + 2 < bytes.len()
            && !bytes[pos + 2].is_ascii_whitespace()
            && bytes[pos + 2] != b'~'
            && let Some(rel_end) = line[pos + 2..].find("~~")
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 2;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 2;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Strikethrough,
                bold: false,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Pandoc subscript `~sub~` (strict no-space rule, single `~` so `~~` never collides)
        if bytes[pos] == b'~'
            && pos + 1 < bytes.len()
            && bytes[pos + 1] != b'~'
            && !bytes[pos + 1].is_ascii_whitespace()
            && let Some(inner_end) = scan_pandoc_script_end(line, pos + 1, b'~')
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 1;
            let end = inner_end + 1;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Subscript,
                bold: false,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Pandoc superscript `^super^` (strict no-space rule)
        if bytes[pos] == b'^'
            && pos + 1 < bytes.len()
            && bytes[pos + 1] != b'^'
            && !bytes[pos + 1].is_ascii_whitespace()
            && let Some(inner_end) = scan_pandoc_script_end(line, pos + 1, b'^')
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 1;
            let end = inner_end + 1;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Superscript,
                bold: false,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Bold + Italic `***...***`
        if line[pos..].starts_with("***")
            && pos + 3 < bytes.len()
            && !bytes[pos + 3].is_ascii_whitespace()
            && bytes[pos + 3] != b'*'
            && let Some(rel_end) = line[pos + 3..].find("***")
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 3;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 3;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::BoldItalic,
                bold: true,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Bold `**...**`
        if line[pos..].starts_with("**")
            && pos + 2 < bytes.len()
            && !bytes[pos + 2].is_ascii_whitespace()
            && let Some(rel_end) = line[pos + 2..].find("**")
            && rel_end > 0
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 2;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 2;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Bold,
                bold: true,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }

        // Bold `__...__` (word-boundary guarded so `foo__bar__baz` is untouched)
        if line[pos..].starts_with("__")
            && (pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric())
            && pos + 2 < bytes.len()
            && !bytes[pos + 2].is_ascii_whitespace()
            && bytes[pos + 2] != b'_'
            && let Some(rel_end) = line[pos + 2..].find("__")
            && rel_end > 0
            && (pos + 2 + rel_end + 2 >= bytes.len()
                || !bytes[pos + 2 + rel_end + 2].is_ascii_alphanumeric())
        {
            push_normal(&mut spans, normal_start, pos);
            let inner_start = pos + 2;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 2;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Bold,
                bold: true,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
                bold: false,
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
            let inner_start = pos + 1;
            let inner_end = inner_start + rel_end;
            let end = inner_end + 1;
            spans.push(Span {
                start: pos,
                end: inner_start,
                kind: TokenKind::MarkupDelim,
                bold: false,
            });
            spans.push(Span {
                start: inner_start,
                end: inner_end,
                kind: TokenKind::Italic,
                bold: false,
            });
            spans.push(Span {
                start: inner_end,
                end,
                kind: TokenKind::MarkupDelim,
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

/// Scan from `start` (right after opening `~` or `^`) to a matching single closing delimiter
/// with Pandoc's strict no-whitespace rule (so `a ^ b ^ c` or `~/path` never false-matches).
fn scan_pandoc_script_end(line: &str, start: usize, delim: u8) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            return None;
        }
        if b == delim {
            if i == start {
                return None;
            }
            // Do not split a double delimiter like `~~`
            if bytes.get(i + 1) == Some(&delim) {
                return None;
            }
            return Some(i);
        }
        i += line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

fn push_merged_span(spans: &mut Vec<Span>, start: usize, end: usize, kind: TokenKind, bold: bool) {
    if start >= end {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.end == start
        && last.kind == kind
        && last.bold == bold
    {
        last.end = end;
        return;
    }
    spans.push(Span {
        start,
        end,
        kind,
        bold,
    });
}

fn is_heading(trimmed: &str) -> bool {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ')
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

/// Produce expressive, non-overlapping TOML syntax spans for a single line (used for config.toml and ```toml).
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
            kind: TokenKind::SynKeyword,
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
    let val_start = if let Some(eq) = eq_pos
        && eq < code_end
    {
        spans.push(Span {
            start: 0,
            end: eq,
            kind: TokenKind::SynType,
            bold: false,
        });
        spans.push(Span {
            start: eq,
            end: eq + 1,
            kind: TokenKind::SynOperator,
            bold: false,
        });
        eq + 1
    } else {
        0
    };

    // Highlight TOML values (strings, numbers, booleans)
    let bytes = line.as_bytes();
    let mut pos = val_start;
    let mut normal_start = pos;
    while pos < code_end {
        if bytes[pos] == b'"' || bytes[pos] == b'\'' {
            let quote = bytes[pos];
            push_normal(&mut spans, normal_start, pos);
            let end = scan_quoted_string(&line[..code_end], pos, quote);
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::SynString,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if (bytes[pos].is_ascii_digit()
            || (bytes[pos] == b'-'
                && pos + 1 < code_end
                && bytes[pos + 1].is_ascii_digit()))
            && (pos == val_start || !bytes[pos - 1].is_ascii_alphanumeric())
        {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            while end < code_end
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'.' | b'_'))
            {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::SynNumber,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos].is_ascii_alphabetic() {
            let mut end = pos + 1;
            while end < code_end && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if matches!(&line[pos..end], "true" | "false") {
                push_normal(&mut spans, normal_start, pos);
                spans.push(Span {
                    start: pos,
                    end,
                    kind: TokenKind::SynNumber,
                    bold: true,
                });
                pos = end;
                normal_start = pos;
                continue;
            }
            pos = end;
            continue;
        }
        pos += line[pos..code_end]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
    }
    push_normal(&mut spans, normal_start, code_end);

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

// ---- Lazy syntect engine (pure-Rust fancy-regex + Sublime Text .sublime-syntax grammars) ----

fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

struct ScopePrefixes {
    comment: Scope,
    escape: Scope,
    placeholder: Scope,
    string: Scope,
    mapping_key: Scope,
    dict_key: Scope,
    property_name: Scope,
    yaml_tag: Scope,
    const_numeric: Scope,
    const_lang: Scope,
    const_other: Scope,
    kw_operator: Scope,
    keyword: Scope,
    storage: Scope,
    entity_fn: Scope,
    support_fn: Scope,
    var_fn: Scope,
    support_macro: Scope,
    meta_macro: Scope,
    entity_type: Scope,
    entity_struct: Scope,
    entity_enum: Scope,
    entity_trait: Scope,
    entity_class: Scope,
    entity_iface: Scope,
    entity_inherited: Scope,
    support_type: Scope,
    support_class: Scope,
    entity_tag: Scope,
    var_param: Scope,
    var_lang: Scope,
    var_other: Scope,
    entity_attr: Scope,
    meta_annot: Scope,
    meta_attr: Scope,
    markup_inserted: Scope,
    markup_deleted: Scope,
    markup_changed: Scope,
    diff_range: Scope,
    diff_header: Scope,
    punct_tag: Scope,
}

fn scope_prefixes() -> &'static ScopePrefixes {
    static PREFIXES: OnceLock<ScopePrefixes> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let s = |name: &str| Scope::new(name).expect("valid static scope name");
        ScopePrefixes {
            comment: s("comment"),
            escape: s("constant.character.escape"),
            placeholder: s("constant.other.placeholder"),
            string: s("string"),
            mapping_key: s("meta.mapping.key"),
            dict_key: s("meta.structure.dictionary.key"),
            property_name: s("support.type.property-name"),
            yaml_tag: s("entity.name.tag"),
            const_numeric: s("constant.numeric"),
            const_lang: s("constant.language"),
            const_other: s("constant.other"),
            kw_operator: s("keyword.operator"),
            keyword: s("keyword"),
            storage: s("storage"),
            entity_fn: s("entity.name.function"),
            support_fn: s("support.function"),
            var_fn: s("variable.function"),
            support_macro: s("support.macro"),
            meta_macro: s("meta.macro"),
            entity_type: s("entity.name.type"),
            entity_struct: s("entity.name.struct"),
            entity_enum: s("entity.name.enum"),
            entity_trait: s("entity.name.trait"),
            entity_class: s("entity.name.class"),
            entity_iface: s("entity.name.interface"),
            entity_inherited: s("entity.other.inherited-class"),
            support_type: s("support.type"),
            support_class: s("support.class"),
            entity_tag: s("entity.name.tag"),
            var_param: s("variable.parameter"),
            var_lang: s("variable.language"),
            var_other: s("variable.other"),
            entity_attr: s("entity.other.attribute-name"),
            meta_annot: s("meta.annotation"),
            meta_attr: s("meta.attribute"),
            markup_inserted: s("markup.inserted"),
            markup_deleted: s("markup.deleted"),
            markup_changed: s("markup.changed"),
            diff_range: s("meta.diff.range"),
            diff_header: s("meta.diff.header"),
            punct_tag: s("punctuation.definition.tag"),
        }
    })
}

fn classify_scope_stack(stack: &ScopeStack) -> (TokenKind, bool) {
    let p = scope_prefixes();
    let scopes = stack.as_slice();
    let is_key = scopes.iter().any(|&sc| {
        p.mapping_key.is_prefix_of(sc)
            || p.dict_key.is_prefix_of(sc)
            || p.property_name.is_prefix_of(sc)
            || p.yaml_tag.is_prefix_of(sc)
    });

    for &sc in scopes.iter().rev() {
        if p.comment.is_prefix_of(sc) {
            return (TokenKind::Comment, false);
        }
        if p.escape.is_prefix_of(sc) || p.placeholder.is_prefix_of(sc) {
            return (TokenKind::SynNumber, true);
        }
        if p.markup_inserted.is_prefix_of(sc) {
            return (TokenKind::SynString, false);
        }
        if p.markup_deleted.is_prefix_of(sc) {
            return (TokenKind::SynVariable, false);
        }
        if p.markup_changed.is_prefix_of(sc) || p.diff_range.is_prefix_of(sc) {
            return (TokenKind::SynKeyword, true);
        }
        if p.diff_header.is_prefix_of(sc) {
            return (TokenKind::SynType, true);
        }
        if p.string.is_prefix_of(sc) {
            return if is_key {
                (TokenKind::SynType, false)
            } else {
                (TokenKind::SynString, false)
            };
        }
        if p.const_numeric.is_prefix_of(sc)
            || p.const_lang.is_prefix_of(sc)
            || p.const_other.is_prefix_of(sc)
        {
            return (TokenKind::SynNumber, p.const_lang.is_prefix_of(sc));
        }
        if p.kw_operator.is_prefix_of(sc) || p.punct_tag.is_prefix_of(sc) {
            return (TokenKind::SynOperator, false);
        }
        if p.keyword.is_prefix_of(sc) || p.storage.is_prefix_of(sc) {
            return (TokenKind::SynKeyword, true);
        }
        if p.entity_fn.is_prefix_of(sc)
            || p.support_fn.is_prefix_of(sc)
            || p.var_fn.is_prefix_of(sc)
            || p.support_macro.is_prefix_of(sc)
            || p.meta_macro.is_prefix_of(sc)
        {
            return (TokenKind::SynFunction, false);
        }
        if p.entity_type.is_prefix_of(sc)
            || p.entity_struct.is_prefix_of(sc)
            || p.entity_enum.is_prefix_of(sc)
            || p.entity_trait.is_prefix_of(sc)
            || p.entity_class.is_prefix_of(sc)
            || p.entity_iface.is_prefix_of(sc)
            || p.entity_inherited.is_prefix_of(sc)
            || p.support_type.is_prefix_of(sc)
            || p.support_class.is_prefix_of(sc)
            || p.entity_tag.is_prefix_of(sc)
            || p.mapping_key.is_prefix_of(sc)
            || p.property_name.is_prefix_of(sc)
        {
            return (TokenKind::SynType, false);
        }
        if p.var_param.is_prefix_of(sc)
            || p.var_lang.is_prefix_of(sc)
            || p.var_other.is_prefix_of(sc)
            || p.entity_attr.is_prefix_of(sc)
            || p.meta_annot.is_prefix_of(sc)
            || p.meta_attr.is_prefix_of(sc)
        {
            return (TokenKind::SynVariable, false);
        }
    }
    (TokenKind::Normal, false)
}

fn find_syntect_syntax(ss: &'static SyntaxSet, raw_tag: &str) -> Option<&'static SyntaxReference> {
    if raw_tag.is_empty() {
        return None;
    }
    if let Some(syn) = ss.find_syntax_by_token(raw_tag) {
        return Some(syn);
    }
    // Common Markdown fence tag aliases not directly registered in Sublime's default set
    let fallback_token = match raw_tag {
        "ts" | "tsx" | "typescript" | "jsx" | "mjs" | "cjs" => "js",
        "shell" | "zsh" | "fish" | "console" => "bash",
        "py3" | "python3" => "py",
        "golang" => "go",
        "jsonc" | "json5" => "json",
        "postgres" | "postgresql" | "sqlite" | "mysql" => "sql",
        "patch" => "diff",
        "scss" | "sass" | "less" => "css",
        "htm" | "svg" => "html",
        "conf" | "cfg" | "ini" => "ini",
        _ => return None,
    };
    ss.find_syntax_by_token(fallback_token)
}

/// Multi-line state for Markdown highlighting (tracks active fenced code blocks via lazy syntect).
#[derive(Debug, Default)]
pub struct MarkdownHighlightState {
    fence: Option<FenceState>,
}

#[derive(Debug)]
struct FenceState {
    marker: u8,
    marker_len: usize,
    engine: FenceEngine,
}

#[derive(Debug)]
enum FenceEngine {
    Syntect {
        parse_state: ParseState,
        scope_stack: ScopeStack,
    },
    Toml,
    Lisp,
    Plain,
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
        return highlight_fence_body_line(line, &mut fence.engine);
    }

    if let Some((marker, marker_len, tag)) = parse_opening_fence(line) {
        let engine = build_fence_engine(&tag);
        state.fence = Some(FenceState {
            marker,
            marker_len,
            engine,
        });
        return highlight_fence_marker_line(line);
    }

    highlight_markdown_line(line)
}

fn build_fence_engine(tag: &str) -> FenceEngine {
    if tag.is_empty() {
        return FenceEngine::Plain;
    }
    if matches!(tag, "toml" | "ini" | "conf" | "cfg") {
        return FenceEngine::Toml;
    }
    if matches!(
        tag,
        "elisp" | "emacs-lisp" | "el" | "scheme" | "scm" | "racket"
    ) {
        return FenceEngine::Lisp;
    }
    let ss = syntax_set();
    if let Some(syn) = find_syntect_syntax(ss, tag) {
        return FenceEngine::Syntect {
            parse_state: ParseState::new(syn),
            scope_stack: ScopeStack::new(),
        };
    }
    if matches!(tag, "lisp" | "clj" | "clojure") {
        return FenceEngine::Lisp;
    }
    FenceEngine::Plain
}

fn highlight_fence_body_line(line: &str, engine: &mut FenceEngine) -> Vec<Span> {
    if line.is_empty() {
        return Vec::new();
    }
    match engine {
        FenceEngine::Syntect {
            parse_state,
            scope_stack,
        } => {
            let ss = syntax_set();
            let with_nl = format!("{line}\n");
            let Ok(ops) = parse_state.parse_line(&with_nl, ss) else {
                return vec![Span {
                    start: 0,
                    end: line.len(),
                    kind: TokenKind::Code,
                    bold: false,
                }];
            };
            let mut spans = Vec::new();
            let mut cur_byte = 0usize;
            let line_len = line.len();
            for (op_byte, op) in ops {
                let clamped = op_byte.min(line_len);
                if clamped > cur_byte && line.is_char_boundary(clamped) {
                    let (kind, bold) = classify_scope_stack(scope_stack);
                    push_merged_span(&mut spans, cur_byte, clamped, kind, bold);
                    cur_byte = clamped;
                }
                let _ = scope_stack.apply(&op);
            }
            if cur_byte < line_len {
                let (kind, bold) = classify_scope_stack(scope_stack);
                push_merged_span(&mut spans, cur_byte, line_len, kind, bold);
            }
            spans
        }
        FenceEngine::Toml => highlight_toml_line(line),
        FenceEngine::Lisp => highlight_lisp_line(line),
        FenceEngine::Plain => vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Code,
            bold: false,
        }],
    }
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

fn parse_opening_fence(line: &str) -> Option<(u8, usize, String)> {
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
    let tag = info
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{' || c == ';')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    Some((first, marker_len, tag))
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
            kind: TokenKind::SynType,
            bold: true,
        });
    }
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

/// Lightweight Emacs Lisp / Scheme fallback (not bundled in Sublime's default syntax set).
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
                kind: TokenKind::SynString,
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
                kind: TokenKind::SynType,
                bold: false,
            });
            pos = end;
            normal_start = pos;
            continue;
        }
        if bytes[pos].is_ascii_digit() && (pos == 0 || !is_lisp_sym_char(bytes[pos - 1])) {
            push_normal(&mut spans, normal_start, pos);
            let mut end = pos + 1;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'.') {
                end += 1;
            }
            spans.push(Span {
                start: pos,
                end,
                kind: TokenKind::SynNumber,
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
                    kind: TokenKind::SynKeyword,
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
                    kind: TokenKind::SynNumber,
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
        assert_eq!(s[0].kind, TokenKind::SynKeyword);
        assert!(s[0].bold);

        let kv = highlight_toml_line("max_count = 30 # keep");
        assert!(kv.iter().any(|sp| sp.kind == TokenKind::SynType));
        assert!(kv.iter().any(|sp| sp.kind == TokenKind::SynNumber));
        assert!(kv.iter().any(|sp| sp.kind == TokenKind::Comment));
    }

    #[test]
    fn highlights_fenced_code_blocks_with_syntect_and_fallbacks() {
        let mut st = MarkdownHighlightState::default();

        // Rust fence via syntect: keywords, functions, types, strings, escapes, numbers, multi-line /* */ comments
        let open = highlight_markdown_line_with_state("```rust", &mut st);
        assert!(open.iter().any(|s| s.kind == TokenKind::Comment));
        assert!(open.iter().any(|s| s.kind == TokenKind::SynType && s.bold));

        let rs = highlight_markdown_line_with_state(
            "pub fn greet(name: &str) -> String { println!(\"hi\\n\"); /* start",
            &mut st,
        );
        assert!(rs.iter().any(|s| s.kind == TokenKind::SynKeyword && s.bold));
        assert!(rs.iter().any(|s| s.kind == TokenKind::SynFunction));
        assert!(rs.iter().any(|s| s.kind == TokenKind::SynString));
        assert!(rs.iter().any(|s| s.kind == TokenKind::Comment));

        let mid = highlight_markdown_line_with_state("still a comment */ let x = 42;", &mut st);
        assert_eq!(mid[0].kind, TokenKind::Comment);
        assert!(mid.iter().any(|s| s.kind == TokenKind::SynKeyword));
        assert!(mid.iter().any(|s| s.kind == TokenKind::SynNumber));

        let close = highlight_markdown_line_with_state("```", &mut st);
        assert_eq!(close.len(), 1);
        assert_eq!(close[0].kind, TokenKind::Comment);

        // Bash fence via syntect: `# comment` is Comment, `$HOME` is Variable, `"..."` is String
        highlight_markdown_line_with_state("```bash", &mut st);
        let sh_comment = highlight_markdown_line_with_state("# bash comment", &mut st);
        assert_eq!(sh_comment.len(), 1);
        assert_eq!(sh_comment[0].kind, TokenKind::Comment);
        let sh_line = highlight_markdown_line_with_state("echo \"$HOME\"", &mut st);
        assert!(sh_line.iter().any(|s| s.kind == TokenKind::SynString));
        assert!(sh_line.iter().any(|s| s.kind == TokenKind::SynVariable));
        highlight_markdown_line_with_state("```", &mut st);

        // JSON fence via syntect: keys inside `{ ... }` -> SynType, values -> SynString
        highlight_markdown_line_with_state("```json", &mut st);
        highlight_markdown_line_with_state("{", &mut st);
        let json_line = highlight_markdown_line_with_state("  \"name\": \"agdelt\"", &mut st);
        assert!(json_line.iter().any(|s| s.kind == TokenKind::SynType));
        assert!(json_line.iter().any(|s| s.kind == TokenKind::SynString));
        highlight_markdown_line_with_state("}", &mut st);
        highlight_markdown_line_with_state("```", &mut st);

        // Emacs Lisp fallback: `;` comments, `use-package` keyword, `:bind` keyword-sym, `t` literal
        highlight_markdown_line_with_state("```elisp", &mut st);
        let el_line =
            highlight_markdown_line_with_state("(use-package multiple-cursors :bind t) ; mc", &mut st);
        assert!(el_line.iter().any(|s| s.kind == TokenKind::SynKeyword));
        assert!(el_line.iter().any(|s| s.kind == TokenKind::SynType));
        assert!(el_line.iter().any(|s| s.kind == TokenKind::SynNumber));
        assert!(el_line.iter().any(|s| s.kind == TokenKind::Comment));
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

    #[test]
    fn highlights_strikethrough_bold_italic_and_mutes_delimiters_without_touching_code() {
        let line = "~~wrong~~ **strong** __also__ *slant* ***both*** ==mark== H~2~O 2^10^ snake__case a ^ b ^ c ~/home";
        let spans = highlight_markdown_line(line);

        let slice_kind = |k: TokenKind| -> Vec<&str> {
            spans
                .iter()
                .filter(|s| s.kind == k)
                .map(|s| &line[s.start..s.end])
                .collect()
        };

        assert_eq!(slice_kind(TokenKind::Strikethrough), vec!["wrong"]);
        assert_eq!(slice_kind(TokenKind::Bold), vec!["strong", "also"]);
        assert_eq!(slice_kind(TokenKind::Italic), vec!["slant"]);
        assert_eq!(slice_kind(TokenKind::BoldItalic), vec!["both"]);
        assert_eq!(slice_kind(TokenKind::Highlight), vec!["mark"]);
        assert_eq!(slice_kind(TokenKind::Subscript), vec!["2"]);
        assert_eq!(slice_kind(TokenKind::Superscript), vec!["10"]);
        // Delimiters are muted cleanly
        assert!(slice_kind(TokenKind::MarkupDelim).contains(&"~~"));
        assert!(slice_kind(TokenKind::MarkupDelim).contains(&"**"));
        assert!(slice_kind(TokenKind::MarkupDelim).contains(&"=="));
        assert!(slice_kind(TokenKind::MarkupDelim).contains(&"~"));
        assert!(slice_kind(TokenKind::MarkupDelim).contains(&"^"));

        // Inside a code fence, `~~wrong~~`, `==mark==`, `H~2~O`, `2^10^`, and `**strong**` must NOT trigger Markdown spans
        let mut st = MarkdownHighlightState::default();
        highlight_markdown_line_with_state("```rust", &mut st);
        let code_spans = highlight_markdown_line_with_state(
            "let x = \"~~wrong~~ **strong** ==mark== H~2~O 2^10^\";",
            &mut st,
        );
        assert!(!code_spans.iter().any(|s| s.kind == TokenKind::Strikethrough));
        assert!(!code_spans.iter().any(|s| s.kind == TokenKind::Bold));
        assert!(!code_spans.iter().any(|s| s.kind == TokenKind::Highlight));
        assert!(!code_spans.iter().any(|s| s.kind == TokenKind::Subscript));
        assert!(!code_spans.iter().any(|s| s.kind == TokenKind::Superscript));
    }
}
