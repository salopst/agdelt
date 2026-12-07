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

    // Code fence markers ```
    if trimmed.starts_with("```") {
        return vec![Span {
            start: 0,
            end: line.len(),
            kind: TokenKind::Code,
            bold: false,
        }];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_headings_rules_and_inline_elements() {
        let h = highlight_markdown_line("##  Sun 2026-12-06 23:25");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].kind, TokenKind::Heading);
        assert!(h[0].bold);

        let r = highlight_markdown_line("───────────────────────── agdelt scratch ───────────────────────────");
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
}
