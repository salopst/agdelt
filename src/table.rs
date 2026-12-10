use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColAlign {
    Default,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableBlock {
    /// Inclusive starting line index in the document.
    pub start_line: usize,
    /// Inclusive ending line index in the document.
    pub end_line: usize,
    /// Leading prefix shared by rows (e.g. indentation or `> ` blockquote prefix).
    pub prefix: String,
    /// Parsed rows: `Some(alignments)` if separator row, `None` if content row.
    pub rows: Vec<TableRow>,
    /// Number of columns (max across all rows).
    pub num_cols: usize,
    /// Resolved alignment per column.
    pub alignments: Vec<ColAlign>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableRow {
    Content(Vec<String>),
    Separator(Vec<ColAlign>),
}

/// Returns `true` if `line` (outside a code fence) looks like a Markdown table row.
pub fn is_table_line(line: &str) -> bool {
    let (_, body) = split_table_prefix(line);
    let trimmed = body.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    has_unescaped_pipe(trimmed)
}

/// Locate the contiguous Markdown table containing `cursor_line` (outside fenced code blocks).
pub fn find_table_at_line(
    lines: &[String],
    in_fence: &[bool],
    cursor_line: usize,
) -> Option<TableBlock> {
    if cursor_line >= lines.len()
        || in_fence.get(cursor_line).copied().unwrap_or(false)
        || !is_table_line(&lines[cursor_line])
    {
        return None;
    }

    let mut start = cursor_line;
    while start > 0
        && !in_fence.get(start - 1).copied().unwrap_or(false)
        && is_table_line(&lines[start - 1])
    {
        start -= 1;
    }
    let mut end = cursor_line;
    while end + 1 < lines.len()
        && !in_fence.get(end + 1).copied().unwrap_or(false)
        && is_table_line(&lines[end + 1])
    {
        end += 1;
    }

    build_table_block(lines, start, end)
}

/// Find every valid Markdown table block in `lines` (skipping fenced code blocks).
pub fn find_all_tables(lines: &[String], in_fence: &[bool]) -> Vec<TableBlock> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !in_fence.get(i).copied().unwrap_or(false) && is_table_line(&lines[i]) {
            let start = i;
            let mut end = i;
            while end + 1 < lines.len()
                && !in_fence.get(end + 1).copied().unwrap_or(false)
                && is_table_line(&lines[end + 1])
            {
                end += 1;
            }
            if let Some(tbl) = build_table_block(lines, start, end) {
                out.push(tbl);
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn build_table_block(lines: &[String], start: usize, end: usize) -> Option<TableBlock> {
    if end < start {
        return None;
    }
    let row_count = end - start + 1;
    let (prefix, _) = split_table_prefix(&lines[start]);

    let mut rows = Vec::with_capacity(row_count);
    let mut num_cols = 0usize;
    let mut has_separator = false;

    for line in &lines[start..=end] {
        let (_, body) = split_table_prefix(line);
        let raw_cells = split_table_cells(body.trim());
        if raw_cells.is_empty() {
            return None;
        }
        if let Some(seps) = parse_separator_cells(&raw_cells) {
            has_separator = true;
            num_cols = num_cols.max(seps.len());
            rows.push(TableRow::Separator(seps));
        } else {
            num_cols = num_cols.max(raw_cells.len());
            rows.push(TableRow::Content(raw_cells));
        }
    }

    // Require at least 2 rows (or a single pipe-wrapped row with >= 2 cells) to avoid
    // misclassifying a stray prose line containing a single `|` as a table.
    if row_count == 1 && !has_separator {
        let trimmed = split_table_prefix(&lines[start]).1.trim();
        let wrapped = trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2;
        if !wrapped || num_cols < 1 {
            return None;
        }
    }
    if num_cols == 0 {
        return None;
    }
    // For multi-row blocks without a GFM separator, require either outer pipes or >=2 columns.
    if !has_separator && num_cols < 2 {
        let all_wrapped = lines[start..=end].iter().all(|l| {
            let t = split_table_prefix(l).1.trim();
            t.starts_with('|') && t.ends_with('|') && t.len() >= 2
        });
        if !all_wrapped {
            return None;
        }
    }

    let mut alignments = vec![ColAlign::Default; num_cols];
    for row in &rows {
        if let TableRow::Separator(seps) = row {
            for (c, &align) in seps.iter().enumerate() {
                if c < alignments.len() {
                    alignments[c] = align;
                }
            }
            break;
        }
    }

    Some(TableBlock {
        start_line: start,
        end_line: end,
        prefix: prefix.to_string(),
        rows,
        num_cols,
        alignments,
    })
}

/// Format a `TableBlock` into cleanly aligned GFM Markdown lines.
pub fn format_table(block: &TableBlock) -> Vec<String> {
    let widths = column_widths(block);
    let mut out = Vec::with_capacity(block.rows.len());

    for row in &block.rows {
        let mut line = String::new();
        line.push_str(&block.prefix);
        line.push('|');
        match row {
            TableRow::Content(cells) => {
                for (c, &w) in widths.iter().enumerate() {
                    let text = cells.get(c).map(String::as_str).unwrap_or("");
                    let align = block.alignments.get(c).copied().unwrap_or(ColAlign::Default);
                    line.push(' ');
                    push_aligned(&mut line, text, w, align);
                    line.push_str(" |");
                }
            }
            TableRow::Separator(seps) => {
                for (c, &w) in widths.iter().enumerate() {
                    let align = seps
                        .get(c)
                        .copied()
                        .or_else(|| block.alignments.get(c).copied())
                        .unwrap_or(ColAlign::Default);
                    line.push(' ');
                    push_separator_cell(&mut line, w, align);
                    line.push_str(" |");
                }
            }
        }
        out.push(line);
    }
    out
}

/// Build an empty aligned content row matching `block`'s column widths (used when pressing Tab
/// on the very last cell of a table, Org-mode style).
pub fn format_empty_row(block: &TableBlock) -> String {
    let widths = column_widths(block);
    let mut line = String::new();
    line.push_str(&block.prefix);
    line.push('|');
    for &w in &widths {
        line.push(' ');
        for _ in 0..w {
            line.push(' ');
        }
        line.push_str(" |");
    }
    line
}

/// Determine which 0-based column index `byte_col` falls in on a raw table row.
pub fn cell_index_at_col(line: &str, byte_col: usize) -> usize {
    let (prefix, body) = split_table_prefix(line);
    let body_start = prefix.len();
    let rel = byte_col.saturating_sub(body_start).min(body.len());
    let trimmed_lead = body.len() - body.trim_start().len();
    let trimmed = body.trim_start();
    let has_leading_pipe = trimmed.starts_with('|');

    let mut pipes_before = 0usize;
    let mut in_code = false;
    let mut escaped = false;
    let bytes = body.as_bytes();
    let mut i = trimmed_lead;
    while i < rel {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && !in_code {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if b == b'|' && !in_code {
            pipes_before += 1;
        }
        i += 1;
    }

    if has_leading_pipe {
        pipes_before.saturating_sub(1)
    } else {
        pipes_before
    }
}

/// Return the byte offset of the start of content inside column `col_idx` on a formatted table row.
pub fn cell_start_byte_col(formatted_line: &str, col_idx: usize) -> usize {
    let (prefix, body) = split_table_prefix(formatted_line);
    let mut pipe_count = 0usize;
    let mut in_code = false;
    let mut escaped = false;
    let bytes = body.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' && !in_code {
            escaped = true;
            continue;
        }
        if b == b'`' {
            in_code = !in_code;
            continue;
        }
        if b == b'|' && !in_code {
            if pipe_count == col_idx {
                let mut target = prefix.len() + i + 1;
                // Skip the single padding space after `|`
                if formatted_line.as_bytes().get(target) == Some(&b' ') {
                    target += 1;
                }
                return target.min(formatted_line.len());
            }
            pipe_count += 1;
        }
    }
    formatted_line.len()
}

fn column_widths(block: &TableBlock) -> Vec<usize> {
    let mut widths = vec![3usize; block.num_cols];
    for row in &block.rows {
        if let TableRow::Content(cells) = row {
            for (c, cell) in cells.iter().enumerate() {
                if c < widths.len() {
                    widths[c] = widths[c].max(display_width(cell));
                }
            }
        }
    }
    widths
}

fn push_aligned(out: &mut String, text: &str, width: usize, align: ColAlign) {
    let w = display_width(text);
    let pad = width.saturating_sub(w);
    match align {
        ColAlign::Default | ColAlign::Left => {
            out.push_str(text);
            for _ in 0..pad {
                out.push(' ');
            }
        }
        ColAlign::Right => {
            for _ in 0..pad {
                out.push(' ');
            }
            out.push_str(text);
        }
        ColAlign::Center => {
            let left = pad / 2;
            let right = pad - left;
            for _ in 0..left {
                out.push(' ');
            }
            out.push_str(text);
            for _ in 0..right {
                out.push(' ');
            }
        }
    }
}

fn push_separator_cell(out: &mut String, width: usize, align: ColAlign) {
    let w = width.max(3);
    match align {
        ColAlign::Default => {
            for _ in 0..w {
                out.push('-');
            }
        }
        ColAlign::Left => {
            out.push(':');
            for _ in 0..(w - 1) {
                out.push('-');
            }
        }
        ColAlign::Right => {
            for _ in 0..(w - 1) {
                out.push('-');
            }
            out.push(':');
        }
        ColAlign::Center => {
            out.push(':');
            for _ in 0..(w - 2) {
                out.push('-');
            }
            out.push(':');
        }
    }
}

fn split_table_prefix(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' || bytes[i] == b'\t' {
            i += 1;
        } else if bytes[i] == b'>' {
            i += 1;
            if i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
        } else {
            break;
        }
    }
    (&line[..i], &line[i..])
}

fn has_unescaped_pipe(s: &str) -> bool {
    let mut escaped = false;
    let mut in_code = false;
    for b in s.bytes() {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' && !in_code {
            escaped = true;
            continue;
        }
        if b == b'`' {
            in_code = !in_code;
            continue;
        }
        if b == b'|' && !in_code {
            return true;
        }
    }
    false
}

/// Split a trimmed Markdown table row into trimmed cell strings, respecting `\|` escapes
/// and inline `` `code | pipe` `` spans.
fn split_table_cells(trimmed: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut escaped = false;
    let mut in_code = false;
    let bytes = trimmed.as_bytes();

    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && !in_code {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if b == b'|' && !in_code {
            parts.push(&trimmed[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    parts.push(&trimmed[start..]);

    // Drop empty outer segments created by leading and trailing `|`.
    if trimmed.starts_with('|') && !parts.is_empty() && parts[0].trim().is_empty() {
        parts.remove(0);
    }
    if trimmed.ends_with('|')
        && !ends_with_escaped_pipe(trimmed)
        && !parts.is_empty()
        && parts.last().is_some_and(|p| p.trim().is_empty())
    {
        parts.pop();
    }

    parts.into_iter().map(|s| s.trim().to_string()).collect()
}

fn ends_with_escaped_pipe(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.last() != Some(&b'|') {
        return false;
    }
    let mut backslashes = 0usize;
    let mut i = bytes.len().saturating_sub(1);
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    backslashes % 2 == 1
}

fn parse_separator_cells(cells: &[String]) -> Option<Vec<ColAlign>> {
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let t = cell.trim();
        if t.is_empty() {
            return None;
        }
        let left = t.starts_with(':');
        let right = t.ends_with(':');
        let inner = t
            .strip_prefix(':')
            .unwrap_or(t)
            .strip_suffix(':')
            .unwrap_or(t.strip_prefix(':').unwrap_or(t));
        if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
            return None;
        }
        let align = match (left, right) {
            (true, true) => ColAlign::Center,
            (true, false) => ColAlign::Left,
            (false, true) => ColAlign::Right,
            (false, false) => ColAlign::Default,
        };
        aligns.push(align);
    }
    Some(aligns)
}

/// Terminal / monospace display width of a cell (handles wide CJK & colour emojis cleanly).
pub fn display_width(s: &str) -> usize {
    let mut w = 0usize;
    for g in s.graphemes(true) {
        let Some(first) = g.chars().next() else {
            continue;
        };
        if is_wide_grapheme(g, first) {
            w += 2;
        } else {
            w += 1;
        }
    }
    w
}

fn is_wide_grapheme(grapheme: &str, first: char) -> bool {
    let cp = first as u32;
    // Emoji with variation selector-16 (text-default symbol promoted to emoji presentation)
    if grapheme.contains('\u{FE0F}') {
        return true;
    }
    matches!(
        cp,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x25FD..=0x25FE
            | 0x2600..=0x27BF
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_lines(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn formats_ragged_gfm_table_with_alignments_code_pipes_and_emoji() {
        let lines = to_lines(&[
            "before",
            "| Feature | Status | Score | Notes |",
            "|---|:---:|---:|:---|",
            "| Bold | ✅ | 10 | `a | b` works |",
            "| Strike | ❌ | 100 | escaped \\| pipe |",
            "| Short | ok |",
            "after",
        ]);
        let in_fence = vec![false; lines.len()];
        let tbl = find_table_at_line(&lines, &in_fence, 3).expect("table found");
        assert_eq!(tbl.start_line, 1);
        assert_eq!(tbl.end_line, 5);
        assert_eq!(tbl.num_cols, 4);

        let formatted = format_table(&tbl);
        assert_eq!(
            formatted,
            vec![
                "| Feature | Status | Score | Notes           |",
                "| ------- | :----: | ----: | :-------------- |",
                "| Bold    |   ✅   |    10 | `a | b` works   |",
                "| Strike  |   ❌   |   100 | escaped \\| pipe |",
                "| Short   |   ok   |       |                 |",
            ]
        );
    }

    #[test]
    fn formats_pipe_less_outer_table_and_preserves_blockquote_prefix() {
        let lines = to_lines(&[
            "> Name | Value",
            "> --- | ---: ",
            "> alpha | 1",
            "> beta | 420",
        ]);
        let in_fence = vec![false; lines.len()];
        let tbl = find_table_at_line(&lines, &in_fence, 0).expect("table found");
        let formatted = format_table(&tbl);
        assert_eq!(
            formatted,
            vec![
                "> | Name  | Value |",
                "> | ----- | ----: |",
                "> | alpha |     1 |",
                "> | beta  |   420 |",
            ]
        );
    }

    #[test]
    fn skips_tables_inside_code_fences_and_computes_cell_offsets() {
        let lines = to_lines(&[
            "```markdown",
            "| a | b |",
            "|---|---|",
            "| 1 | 2 |",
            "```",
            "",
            "| Key | Action |",
            "|---|---|",
            "| Tab | Align |",
        ]);
        let in_fence = crate::syntax::fenced_line_mask(&lines);
        assert!(find_table_at_line(&lines, &in_fence, 2).is_none());

        let all = find_all_tables(&lines, &in_fence);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].start_line, 6);
        assert_eq!(all[0].end_line, 8);

        let formatted = format_table(&all[0]);
        assert_eq!(formatted[0], "| Key | Action |");
        assert_eq!(cell_index_at_col(&formatted[0], 0), 0);
        assert_eq!(cell_index_at_col(&formatted[0], 2), 0);
        assert_eq!(cell_index_at_col(&formatted[0], 8), 1);
        assert_eq!(cell_start_byte_col(&formatted[0], 0), 2);
        assert_eq!(cell_start_byte_col(&formatted[0], 1), 8);
    }
}
