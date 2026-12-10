use crate::keymap::Action;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Cursor {
    pub line: usize,
    /// Byte offset within `lines[line]`, always on a UTF-8 char boundary.
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Normal,
    Find,
    Command,
    Help,
    Menu,
    Passphrase,
    BabelConfirm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionEffect {
    None,
    CopyToClipboard(String),
    RequestPaste,
    RequestSave,
    RequestQuit,
    ToggleLineNumbers,
    ToggleWordWrap,
    ToggleTheme,
    CycleTheme(isize),
    SetThemePreset(crate::config::ThemePreset),
    SetKeybindPreset(crate::config::KeybindPreset),
    CycleKeybindPreset(isize),
    ReloadConfig,
    InitConfig,
    OpenConfig,
    OpenMenu,
    OpenFileFinder,
    OpenNote(String),
    NewSecretNote(String),
    ChangePassphrase,
    LockNote,
    NewEntry,
    InsertTimestamp,
    GitInit,
    GitCommit,
    GitStatus,
    GitLog,
    BabelRun,
    BabelClear,
    EscapeClean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraCursor {
    pub cursor: Cursor,
    pub anchor: Option<Cursor>,
    pub preferred_char_col: Option<usize>,
}

impl ExtraCursor {
    fn selection_range(&self) -> Option<(Cursor, Cursor)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            return None;
        }
        if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    fn bounds(&self) -> (Cursor, Cursor) {
        self.selection_range().unwrap_or((self.cursor, self.cursor))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldState {
    /// Org FOLDED: hide body and all subheadings under this heading.
    Folded,
    /// Org CHILDREN: hide direct body before the first child subheading; direct children stay folded.
    Children,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlobalFoldPhase {
    ShowAll,
    Overview,
    Contents,
}

#[derive(Debug, Clone)]
struct UndoState {
    lines: Vec<String>,
    cursor: Cursor,
    anchor: Option<Cursor>,
    extra_cursors: Vec<ExtraCursor>,
    folded_headings: BTreeMap<usize, FoldState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditGroup {
    None,
    InsertText,
    Backspace,
    Delete,
}

#[derive(Debug, Clone)]
struct NarrowRange {
    prefix: Vec<String>,
    suffix: Vec<String>,
}

pub struct Editor {
    pub lines: Vec<String>,
    pub cursor: Cursor,
    pub anchor: Option<Cursor>,
    pub extra_cursors: Vec<ExtraCursor>,
    pub mark_mode: bool,
    pub preferred_char_col: Option<usize>,
    pub dirty: bool,
    pub revision: u64,

    pub mode: EditorMode,
    pub find_query: String,
    pub find_regex: bool,
    pub find_case_sensitive: bool,
    pub find_error: Option<String>,
    pub replace_query: String,
    pub replace_active: bool,
    pub replace_focus_replace: bool,
    pub find_matches: Vec<(usize, usize, usize)>,
    pub find_current: Option<usize>,
    pub command_input: String,
    pub status_message: Option<String>,

    pub tab_width: usize,
    pub comment_format: String,
    /// Enable Org-style heading folding (`Tab` / `Shift-Tab` / `Ctrl-Shift-[` / `]`).
    /// Disabled automatically when editing raw non-Markdown files like `config.toml`.
    pub fold_enabled: bool,

    narrow: Option<NarrowRange>,
    folded_headings: BTreeMap<usize, FoldState>,
    global_fold_phase: GlobalFoldPhase,
    shown_image_lines: BTreeSet<usize>,
    show_all_images: bool,
    kill_ring: Vec<String>,
    last_was_kill: bool,
    undo_stack: Vec<UndoState>,
    redo_stack: Vec<UndoState>,
    last_edit_group: EditGroup,
}

const MAX_UNDO: usize = 500;

impl Editor {
    pub fn new(
        lines: Vec<String>,
        initial_line: usize,
        tab_width: usize,
        comment_format: String,
    ) -> Self {
        let lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        let line = initial_line.min(lines.len().saturating_sub(1));
        Self {
            lines,
            cursor: Cursor { line, col: 0 },
            anchor: None,
            extra_cursors: Vec::new(),
            mark_mode: false,
            preferred_char_col: None,
            dirty: false,
            revision: 0,
            mode: EditorMode::Normal,
            find_query: String::new(),
            find_regex: true,
            find_case_sensitive: false,
            find_error: None,
            replace_query: String::new(),
            replace_active: false,
            replace_focus_replace: false,
            find_matches: Vec::new(),
            find_current: None,
            command_input: String::new(),
            status_message: None,
            tab_width: tab_width.max(1),
            comment_format,
            fold_enabled: true,
            narrow: None,
            folded_headings: BTreeMap::new(),
            global_fold_phase: GlobalFoldPhase::ShowAll,
            shown_image_lines: BTreeSet::new(),
            show_all_images: false,
            kill_ring: Vec::new(),
            last_was_kill: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit_group: EditGroup::None,
        }
    }

    pub fn set_cursor(&mut self, line: usize, col: usize, extend_selection: bool) {
        let line = line.min(self.lines.len().saturating_sub(1));
        let col = clamp_char_boundary(&self.lines[line], col);
        if extend_selection || self.mark_mode {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = Cursor { line, col };
        self.preferred_char_col = None;
        self.last_was_kill = false;
        self.last_edit_group = EditGroup::None;
    }

    pub fn selection_range(&self) -> Option<(Cursor, Cursor)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            return None;
        }
        if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        Some(self.extract_range(start, end))
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
        self.mark_mode = false;
        for extra in &mut self.extra_cursors {
            extra.anchor = None;
        }
    }

    pub fn has_extra_cursors(&self) -> bool {
        !self.extra_cursors.is_empty()
    }

    pub fn cursor_count(&self) -> usize {
        1 + self.extra_cursors.len()
    }

    pub fn clear_extra_cursors(&mut self) {
        self.extra_cursors.clear();
    }

    pub fn all_cursors(&self) -> Vec<Cursor> {
        let mut out = Vec::with_capacity(1 + self.extra_cursors.len());
        out.push(self.cursor);
        for extra in &self.extra_cursors {
            out.push(extra.cursor);
        }
        out
    }

    pub fn all_selection_ranges(&self) -> Vec<(Cursor, Cursor)> {
        let mut out = Vec::new();
        if let Some(r) = self.selection_range() {
            out.push(r);
        }
        for extra in &self.extra_cursors {
            if let Some(r) = extra.selection_range() {
                out.push(r);
            }
        }
        out
    }

    /// Alt+Click: add an extra cursor at `(line, col)`, or remove one if already present there.
    pub fn toggle_cursor_at(&mut self, line: usize, col: usize) {
        let line = line.min(self.lines.len().saturating_sub(1));
        let col = clamp_char_boundary(&self.lines[line], col);
        let pos = Cursor { line, col };

        if let Some(idx) = self.extra_cursors.iter().position(|e| e.cursor == pos) {
            self.extra_cursors.remove(idx);
            self.set_status(format!("{} cursors", self.cursor_count()));
            return;
        }
        if self.cursor == pos {
            if !self.extra_cursors.is_empty() {
                let promoted = self.extra_cursors.remove(0);
                self.cursor = promoted.cursor;
                self.anchor = promoted.anchor;
                self.preferred_char_col = promoted.preferred_char_col;
                self.set_status(format!("{} cursors", self.cursor_count()));
            }
            return;
        }

        self.extra_cursors.push(ExtraCursor {
            cursor: pos,
            anchor: None,
            preferred_char_col: None,
        });
        self.merge_overlapping_cursors();
        self.set_status(format!("{} cursors", self.cursor_count()));
    }

    pub fn add_cursor_above(&mut self) {
        let mut top = ExtraCursor {
            cursor: self.cursor,
            anchor: self.anchor,
            preferred_char_col: self.preferred_char_col,
        };
        for &e in &self.extra_cursors {
            if (e.cursor.line, e.cursor.col) < (top.cursor.line, top.cursor.col) {
                top = e;
            }
        }
        if top.cursor.line == 0 {
            self.set_status("Already at top line");
            return;
        }
        let target_line = top.cursor.line - 1;
        let char_col = top.preferred_char_col.unwrap_or_else(|| {
            self.lines[top.cursor.line][..top.cursor.col].chars().count()
        });
        let target_col = byte_offset_for_char_col(&self.lines[target_line], char_col);
        self.extra_cursors.push(ExtraCursor {
            cursor: Cursor {
                line: target_line,
                col: target_col,
            },
            anchor: None,
            preferred_char_col: Some(char_col),
        });
        self.merge_overlapping_cursors();
        self.set_status(format!("{} cursors", self.cursor_count()));
    }

    pub fn add_cursor_below(&mut self) {
        let mut bot = ExtraCursor {
            cursor: self.cursor,
            anchor: self.anchor,
            preferred_char_col: self.preferred_char_col,
        };
        for &e in &self.extra_cursors {
            if (e.cursor.line, e.cursor.col) > (bot.cursor.line, bot.cursor.col) {
                bot = e;
            }
        }
        if bot.cursor.line + 1 >= self.lines.len() {
            self.set_status("Already at last line");
            return;
        }
        let target_line = bot.cursor.line + 1;
        let char_col = bot.preferred_char_col.unwrap_or_else(|| {
            self.lines[bot.cursor.line][..bot.cursor.col].chars().count()
        });
        let target_col = byte_offset_for_char_col(&self.lines[target_line], char_col);
        self.extra_cursors.push(ExtraCursor {
            cursor: Cursor {
                line: target_line,
                col: target_col,
            },
            anchor: None,
            preferred_char_col: Some(char_col),
        });
        self.merge_overlapping_cursors();
        self.set_status(format!("{} cursors", self.cursor_count()));
    }

    /// `mc/edit-lines` / VS Code `Shift+Alt+I`: place a cursor at the end of every selected line.
    pub fn add_cursors_to_lines(&mut self) {
        let Some((start, end)) = self.selection_range() else {
            self.set_status("Select multiple lines first");
            return;
        };
        let last_line = if end.col == 0 && end.line > start.line {
            end.line - 1
        } else {
            end.line
        };
        if last_line == start.line {
            self.set_status("Selection spans only one line");
            return;
        }
        self.extra_cursors.clear();
        self.mark_mode = false;
        self.anchor = None;
        self.cursor = Cursor {
            line: start.line,
            col: self.lines[start.line].len(),
        };
        for l in (start.line + 1)..=last_line {
            self.extra_cursors.push(ExtraCursor {
                cursor: Cursor {
                    line: l,
                    col: self.lines[l].len(),
                },
                anchor: None,
                preferred_char_col: None,
            });
        }
        self.preferred_char_col = None;
        self.set_status(format!("{} cursors on lines", self.cursor_count()));
    }

    /// `mc/mark-next-like-this` / VS Code `Ctrl-D`:
    /// First press selects word under cursor; subsequent presses add a cursor on the next match.
    pub fn add_cursor_next_match(&mut self) {
        self.add_cursor_match(true);
    }

    /// `mc/mark-previous-like-this`: add a cursor on the previous occurrence of the selected text.
    pub fn add_cursor_prev_match(&mut self) {
        self.add_cursor_match(false);
    }

    fn add_cursor_match(&mut self, forward: bool) {
        let Some(needle) = self.selected_text() else {
            // No selection yet: select the word under cursor first.
            let line = self.cursor.line;
            let col = self.cursor.col;
            self.select_word_at(line, col);
            if self.selection_range().is_some() {
                self.set_status("Selected word — repeat to add next match");
            } else {
                self.set_status("No word under cursor");
            }
            return;
        };
        if needle.is_empty() || needle.contains('\n') {
            self.set_status("Select single-line text to match");
            return;
        }

        let occurrences = self.find_literal_occurrences(&needle);
        if occurrences.is_empty() {
            return;
        }
        let existing = self.all_selection_ranges();
        let is_taken = |line: usize, start: usize, end: usize| {
            let s = Cursor { line, col: start };
            let e = Cursor { line, col: end };
            existing.iter().any(|&(es, ee)| !(e <= es || s >= ee))
        };

        let chosen = if forward {
            let anchor_pos = existing
                .iter()
                .map(|&(_, e)| e)
                .max()
                .unwrap_or(self.cursor);
            occurrences
                .iter()
                .find(|&&(l, s, e)| Cursor { line: l, col: s } >= anchor_pos && !is_taken(l, s, e))
                .or_else(|| occurrences.iter().find(|&&(l, s, e)| !is_taken(l, s, e)))
        } else {
            let anchor_pos = existing
                .iter()
                .map(|&(s, _)| s)
                .min()
                .unwrap_or(self.cursor);
            occurrences
                .iter()
                .rev()
                .find(|&&(l, s, e)| Cursor { line: l, col: e } <= anchor_pos && !is_taken(l, s, e))
                .or_else(|| {
                    occurrences
                        .iter()
                        .rev()
                        .find(|&&(l, s, e)| !is_taken(l, s, e))
                })
        };

        if let Some(&(l, s, e)) = chosen {
            self.extra_cursors.push(ExtraCursor {
                cursor: Cursor { line: l, col: e },
                anchor: Some(Cursor { line: l, col: s }),
                preferred_char_col: None,
            });
            self.merge_overlapping_cursors();
            self.set_status(format!("{} cursors", self.cursor_count()));
        } else {
            self.set_status("All matches already selected");
        }
    }

    /// `mc/mark-all-like-this` / VS Code `Ctrl-Shift-L`: place cursors on every occurrence.
    pub fn add_cursor_all_matches(&mut self) {
        if self.selected_text().is_none() {
            let line = self.cursor.line;
            let col = self.cursor.col;
            self.select_word_at(line, col);
        }
        let Some(needle) = self.selected_text() else {
            self.set_status("No word or selection to match");
            return;
        };
        if needle.is_empty() || needle.contains('\n') {
            self.set_status("Select single-line text to match");
            return;
        }
        let occurrences = self.find_literal_occurrences(&needle);
        if occurrences.is_empty() {
            return;
        }
        let primary_range = self.selection_range();
        self.extra_cursors.clear();
        for (l, s, e) in occurrences {
            let r = (Cursor { line: l, col: s }, Cursor { line: l, col: e });
            if Some(r) == primary_range {
                continue;
            }
            self.extra_cursors.push(ExtraCursor {
                cursor: r.1,
                anchor: Some(r.0),
                preferred_char_col: None,
            });
        }
        self.merge_overlapping_cursors();
        self.set_status(format!("{} cursors on all matches", self.cursor_count()));
    }

    fn find_literal_occurrences(&self, needle: &str) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        if needle.is_empty() {
            return out;
        }
        for (line_idx, line) in self.lines.iter().enumerate() {
            let mut offset = 0usize;
            while offset <= line.len() {
                let Some(rel) = line[offset..].find(needle) else {
                    break;
                };
                let start = offset + rel;
                let end = start + needle.len();
                out.push((line_idx, start, end));
                offset = end;
            }
        }
        out
    }

    fn merge_overlapping_cursors(&mut self) {
        if self.extra_cursors.is_empty() {
            return;
        }
        let mut all: Vec<(bool, ExtraCursor)> = Vec::with_capacity(1 + self.extra_cursors.len());
        all.push((
            true,
            ExtraCursor {
                cursor: self.cursor,
                anchor: self.anchor,
                preferred_char_col: self.preferred_char_col,
            },
        ));
        for extra in self.extra_cursors.drain(..) {
            all.push((false, extra));
        }
        all.sort_by_key(|(_, e)| e.bounds());

        let mut merged: Vec<(bool, ExtraCursor)> = Vec::with_capacity(all.len());
        for (is_prim, cur) in all {
            if let Some((prev_prim, prev)) = merged.last_mut() {
                let (ps, pe) = prev.bounds();
                let (cs, ce) = cur.bounds();
                let overlaps = if ps == pe && cs == ce {
                    ps == cs
                } else {
                    cs < pe || (cs == pe && (ps == pe || cs == ce))
                };
                if overlaps {
                    let new_start = ps.min(cs);
                    let new_end = pe.max(ce);
                    *prev_prim = *prev_prim || is_prim;
                    if new_start == new_end {
                        prev.cursor = new_start;
                        prev.anchor = None;
                    } else {
                        prev.anchor = Some(new_start);
                        prev.cursor = new_end;
                    }
                    continue;
                }
            }
            merged.push((is_prim, cur));
        }

        let prim_idx = merged.iter().position(|(p, _)| *p).unwrap_or(0);
        let (_, primary) = merged.remove(prim_idx);
        self.cursor = primary.cursor;
        self.anchor = primary.anchor;
        self.preferred_char_col = primary.preferred_char_col;
        self.extra_cursors = merged.into_iter().map(|(_, e)| e).collect();
    }

    fn move_all_cursors<F>(&mut self, mut move_one: F)
    where
        F: FnMut(&mut Self),
    {
        if self.extra_cursors.is_empty() {
            move_one(self);
            return;
        }
        move_one(self);
        let prim_c = self.cursor;
        let prim_a = self.anchor;
        let prim_p = self.preferred_char_col;
        let mut extras = std::mem::take(&mut self.extra_cursors);
        for extra in &mut extras {
            self.cursor = extra.cursor;
            self.anchor = extra.anchor;
            self.preferred_char_col = extra.preferred_char_col;
            move_one(self);
            extra.cursor = self.cursor;
            extra.anchor = self.anchor;
            extra.preferred_char_col = self.preferred_char_col;
        }
        self.cursor = prim_c;
        self.anchor = prim_a;
        self.preferred_char_col = prim_p;
        self.extra_cursors = extras;
        self.merge_overlapping_cursors();
    }

    /// Replace `[start..end]` with `replacement` (single or multi-line) and return the end cursor.
    fn replace_range_raw(&mut self, start: Cursor, end: Cursor, replacement: &str) -> Cursor {
        let old_len = self.lines.len();
        if start.line != end.line || replacement.contains('\n') {
            self.unfold_at(start.line);
        }
        if start != end {
            if start.line == end.line {
                self.lines[start.line].replace_range(start.col..end.col, "");
            } else {
                let suffix = self.lines[end.line][end.col..].to_string();
                self.lines[start.line].truncate(start.col);
                self.lines[start.line].push_str(&suffix);
                self.lines.drain((start.line + 1)..=end.line);
            }
        }
        let result = if replacement.is_empty() {
            start
        } else {
            let parts: Vec<&str> = replacement.split('\n').collect();
            if parts.len() == 1 {
                self.lines[start.line].insert_str(start.col, parts[0]);
                Cursor {
                    line: start.line,
                    col: start.col + parts[0].len(),
                }
            } else {
                let tail = self.lines[start.line].split_off(start.col);
                self.lines[start.line].push_str(parts[0]);
                let mut insert_idx = start.line + 1;
                for mid in &parts[1..parts.len() - 1] {
                    self.lines.insert(insert_idx, (*mid).to_string());
                    insert_idx += 1;
                }
                let last_part = parts[parts.len() - 1];
                let mut last_line = String::with_capacity(last_part.len() + tail.len());
                last_line.push_str(last_part);
                last_line.push_str(&tail);
                self.lines.insert(insert_idx, last_line);
                Cursor {
                    line: insert_idx,
                    col: last_part.len(),
                }
            }
        };
        if self.lines.len() != old_len {
            self.adjust_folds_after_line_change(old_len, start.line);
        }
        result
    }

    /// Execute a multi-cursor edit in strict reverse document order, adjusting all already-processed
    /// cursors after each edit and coalescing overlapping cursors at the end.
    fn apply_multi_cursor_edit<F>(&mut self, group: EditGroup, mut compute: F)
    where
        F: FnMut(&Self, &ExtraCursor, usize) -> Option<(Cursor, Cursor, String)>,
    {
        self.push_undo(group);
        self.mark_mode = false;

        let mut slots: Vec<(bool, ExtraCursor)> = Vec::with_capacity(1 + self.extra_cursors.len());
        slots.push((
            true,
            ExtraCursor {
                cursor: self.cursor,
                anchor: self.anchor,
                preferred_char_col: self.preferred_char_col,
            },
        ));
        for extra in self.extra_cursors.drain(..) {
            slots.push((false, extra));
        }
        slots.sort_by_key(|(_, e)| e.bounds());

        let n = slots.len();
        for idx in (0..n).rev() {
            let snapshot = slots[idx].1;
            if let Some((start, old_end, text)) = compute(self, &snapshot, idx) {
                let new_end = self.replace_range_raw(start, old_end, &text);
                slots[idx].1 = ExtraCursor {
                    cursor: new_end,
                    anchor: None,
                    preferred_char_col: None,
                };
                for (_, later) in slots.iter_mut().skip(idx + 1) {
                    later.cursor = adjust_cursor_after_edit(later.cursor, old_end, new_end);
                    if let Some(a) = later.anchor {
                        later.anchor = Some(adjust_cursor_after_edit(a, old_end, new_end));
                    }
                }
            } else {
                slots[idx].1.anchor = None;
                slots[idx].1.preferred_char_col = None;
            }
        }

        let prim_idx = slots.iter().position(|(p, _)| *p).unwrap_or(0);
        let (_, primary) = slots.remove(prim_idx);
        self.cursor = primary.cursor;
        self.anchor = primary.anchor;
        self.preferred_char_col = primary.preferred_char_col;
        self.extra_cursors = slots.into_iter().map(|(_, e)| e).collect();
        self.merge_overlapping_cursors();
        self.mark_dirty();
    }

    fn copy_all_cursors(&self) -> String {
        let mut slots: Vec<ExtraCursor> = Vec::with_capacity(1 + self.extra_cursors.len());
        slots.push(ExtraCursor {
            cursor: self.cursor,
            anchor: self.anchor,
            preferred_char_col: None,
        });
        slots.extend(self.extra_cursors.iter().copied());
        slots.sort_by_key(|e| e.bounds());

        let mut parts = Vec::with_capacity(slots.len());
        for s in slots {
            if let Some((start, end)) = s.selection_range() {
                parts.push(self.extract_range(start, end));
            } else {
                parts.push(self.lines[s.cursor.line].clone());
            }
        }
        parts.join("\n")
    }

    fn cut_all_cursors(&mut self) -> String {
        let mut slots: Vec<ExtraCursor> = Vec::with_capacity(1 + self.extra_cursors.len());
        slots.push(ExtraCursor {
            cursor: self.cursor,
            anchor: self.anchor,
            preferred_char_col: None,
        });
        slots.extend(self.extra_cursors.iter().copied());
        slots.sort_by_key(|e| e.bounds());

        let any_sel = slots.iter().any(|s| s.selection_range().is_some());
        if !any_sel {
            // No selections on any cursor: cut each cursor's current line
            let copied = self.copy_all_cursors();
            self.apply_multi_cursor_edit(EditGroup::None, |ed, c, _| {
                let line = c.cursor.line;
                if line + 1 < ed.lines.len() {
                    Some((
                        Cursor { line, col: 0 },
                        Cursor {
                            line: line + 1,
                            col: 0,
                        },
                        String::new(),
                    ))
                } else {
                    Some((
                        Cursor { line, col: 0 },
                        Cursor {
                            line,
                            col: ed.lines[line].len(),
                        },
                        String::new(),
                    ))
                }
            });
            return copied;
        }

        let copied = self.copy_all_cursors();
        self.apply_multi_cursor_edit(EditGroup::None, |_, c, _| {
            let (s, e) = c.selection_range()?;
            Some((s, e, String::new()))
        });
        copied
    }

    /// Paste text: with N active cursors, if `text` has exactly N lines, distribute one line
    /// per cursor (VS Code / `multiple-cursors.el` behavior); otherwise insert full text at each.
    pub fn paste_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.has_extra_cursors() {
            let trimmed_nl = normalized.strip_suffix('\n').unwrap_or(&normalized);
            let parts: Vec<&str> = trimmed_nl.split('\n').collect();
            if parts.len() == self.cursor_count() {
                let owned: Vec<String> = parts.into_iter().map(String::from).collect();
                self.apply_multi_cursor_edit(EditGroup::None, |_, c, doc_idx| {
                    let (s, e) = c.bounds();
                    Some((s, e, owned[doc_idx].clone()))
                });
                return;
            }
        }
        self.insert_str(&normalized);
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = Some(msg.into());
    }

    pub fn clear_status(&mut self) {
        self.status_message = None;
    }

    pub fn is_narrowed(&self) -> bool {
        self.narrow.is_some()
    }

    pub fn narrow_line_offset(&self) -> usize {
        self.narrow.as_ref().map(|n| n.prefix.len()).unwrap_or(0)
    }

    /// Return the full document lines for saving/finalizing (splicing hidden narrowed
    /// prefix and suffix around the visible `lines` slice so hidden notes are never lost).
    pub fn full_lines(&self) -> Cow<'_, [String]> {
        match &self.narrow {
            None => Cow::Borrowed(&self.lines),
            Some(nr) => {
                let mut out =
                    Vec::with_capacity(nr.prefix.len() + self.lines.len() + nr.suffix.len());
                out.extend(nr.prefix.iter().cloned());
                out.extend(self.lines.iter().cloned());
                out.extend(nr.suffix.iter().cloned());
                Cow::Owned(out)
            }
        }
    }

    /// Jump forward (`dir > 0`) or backward (`dir < 0`) to the next/previous visible Markdown heading
    /// (including timestamped `##  ...` entries), skipping `#` comments inside fenced code blocks
    /// and wrapping around at buffer ends.
    pub fn jump_heading(&mut self, dir: isize) {
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let (hidden, _) = self.fold_layout();
        let mut headings: Vec<usize> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                if in_fence[i] || hidden[i] || (i == 0 && is_banner_line(l)) {
                    None
                } else {
                    is_heading_line(l).map(|_| i)
                }
            })
            .collect();
        if headings.is_empty()
            && self
                .lines
                .first()
                .is_some_and(|l| !in_fence[0] && !hidden[0] && is_heading_line(l).is_some())
        {
            headings.push(0);
        }
        if headings.is_empty() {
            self.set_status("No headings found");
            return;
        }

        let cur = self.cursor.line;
        let (target, wrapped) = if dir >= 0 {
            if let Some(&next) = headings.iter().find(|&&h| h > cur) {
                (next, false)
            } else {
                (headings[0], headings.len() > 1 || headings[0] != cur)
            }
        } else if let Some(&prev) = headings.iter().rev().find(|&&h| h < cur) {
            (prev, false)
        } else {
            let last = *headings.last().unwrap();
            (last, headings.len() > 1 || last != cur)
        };

        self.set_cursor(target, 0, self.mark_mode);
        if wrapped {
            if dir >= 0 {
                self.set_status("Wrapped to first heading");
            } else {
                self.set_status("Wrapped to last heading");
            }
        } else {
            let idx = headings.iter().position(|&h| h == target).unwrap_or(0) + 1;
            self.set_status(format!("Heading {idx}/{}", headings.len()));
        }
    }

    /// Emacs-style narrowing:
    /// - If a selection/mark is active, narrow to the selected lines (`narrow-to-region`).
    /// - Otherwise, narrow to the enclosing timestamped entry / heading block.
    pub fn narrow(&mut self) {
        self.extra_cursors.clear();
        self.folded_headings.clear();
        self.global_fold_phase = GlobalFoldPhase::ShowAll;
        self.shown_image_lines.clear();
        let (start_line, end_line, label) = if let Some((s, e)) = self.selection_range() {
            (s.line, e.line, "region")
        } else {
            let (s, e) = enclosing_block_range(&self.lines, self.cursor.line);
            (s, e, "entry")
        };

        if start_line == 0 && end_line + 1 >= self.lines.len() {
            self.set_status("Already focused on this block");
            return;
        }

        let mut new_prefix = self.lines[..start_line].to_vec();
        let visible = self.lines[start_line..=end_line].to_vec();
        let mut new_suffix = self.lines[end_line + 1..].to_vec();

        if let Some(existing) = self.narrow.take() {
            let mut combined_prefix = existing.prefix;
            combined_prefix.append(&mut new_prefix);
            new_suffix.extend(existing.suffix);
            self.narrow = Some(NarrowRange {
                prefix: combined_prefix,
                suffix: new_suffix,
            });
        } else {
            self.narrow = Some(NarrowRange {
                prefix: new_prefix,
                suffix: new_suffix,
            });
        }

        let count = visible.len();
        self.lines = visible;
        self.cursor.line = self
            .cursor
            .line
            .saturating_sub(start_line)
            .min(self.lines.len().saturating_sub(1));
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        self.clear_selection();
        self.preferred_char_col = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_edit_group = EditGroup::None;
        self.revision = self.revision.wrapping_add(1);
        if !self.find_query.is_empty() {
            self.recompute_find_matches(false);
        }
        self.set_status(format!(
            "Narrowed to {label} ({count} lines — Ctrl-Shift-n / widen to restore)"
        ));
    }

    /// Restore the full buffer from a narrowed view, preserving edits and cursor position.
    pub fn widen(&mut self) {
        self.extra_cursors.clear();
        self.folded_headings.clear();
        self.global_fold_phase = GlobalFoldPhase::ShowAll;
        self.shown_image_lines.clear();
        let Some(nr) = self.narrow.take() else {
            self.set_status("Buffer is not narrowed");
            return;
        };
        let offset = nr.prefix.len();
        let mut full = Vec::with_capacity(offset + self.lines.len() + nr.suffix.len());
        full.extend(nr.prefix);
        full.extend(std::mem::take(&mut self.lines));
        full.extend(nr.suffix);
        let total = full.len();

        self.lines = full;
        self.cursor.line = (self.cursor.line + offset).min(total.saturating_sub(1));
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        if let Some(a) = &mut self.anchor {
            a.line = (a.line + offset).min(total.saturating_sub(1));
            a.col = clamp_char_boundary(&self.lines[a.line], a.col);
        }
        self.preferred_char_col = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_edit_group = EditGroup::None;
        self.revision = self.revision.wrapping_add(1);
        if !self.find_query.is_empty() {
            self.recompute_find_matches(false);
        }
        self.set_status(format!("Widened ({total} lines)"));
    }

    pub fn toggle_narrow(&mut self) {
        if self.is_narrowed() {
            self.widen();
        } else {
            self.narrow();
        }
    }

    // ---- Org-style heading folding ----

    pub fn has_folds(&self) -> bool {
        !self.folded_headings.is_empty()
    }

    pub fn folded_count(&self) -> usize {
        self.folded_headings.len()
    }

    /// Compute `(hidden_mask, fold_counts)` for the current buffer:
    /// - `hidden_mask[i]` is `true` when line `i` is collapsed under a folded heading.
    /// - `fold_counts[i]` maps each visible heading line `i` that immediately precedes hidden
    ///   lines to the exact count of consecutive hidden lines beneath it (for rendering ` ··· (N)`).
    pub fn fold_layout(&self) -> (Vec<bool>, HashMap<usize, usize>) {
        let len = self.lines.len();
        if self.folded_headings.is_empty() || !self.fold_enabled {
            return (vec![false; len], HashMap::new());
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let mut hidden = vec![false; len];

        for (&h, &state) in &self.folded_headings {
            if h >= len || in_fence[h] {
                continue;
            }
            let Some(lvl) = is_heading_line(&self.lines[h]) else {
                continue;
            };
            let end = heading_subtree_end(&self.lines, &in_fence, h, lvl);
            if end <= h {
                continue;
            }
            match state {
                FoldState::Folded => {
                    for slot in &mut hidden[(h + 1)..=end] {
                        *slot = true;
                    }
                }
                FoldState::Children => {
                    let children = direct_child_headings(&self.lines, &in_fence, h, lvl);
                    let hide_end = if let Some(&first_child) = children.first() {
                        let stop = if first_child > h + 1
                            && !in_fence[first_child - 1]
                            && is_entry_rule_line(&self.lines[first_child - 1])
                        {
                            first_child - 1
                        } else {
                            first_child
                        };
                        stop.saturating_sub(1)
                    } else {
                        end
                    };
                    if hide_end > h {
                        for slot in &mut hidden[(h + 1)..=hide_end] {
                            *slot = true;
                        }
                    }
                }
            }
        }

        let mut counts = HashMap::new();
        let mut i = 0;
        while i < len {
            if !hidden[i] && i + 1 < len && hidden[i + 1] {
                let mut j = i + 1;
                while j < len && hidden[j] {
                    j += 1;
                }
                counts.insert(i, j - (i + 1));
                i = j;
            } else {
                i += 1;
            }
        }
        (hidden, counts)
    }

    fn is_cursor_on_heading(&self) -> bool {
        if !self.fold_enabled || self.cursor.line >= self.lines.len() {
            return false;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        !in_fence[self.cursor.line] && is_heading_line(&self.lines[self.cursor.line]).is_some()
    }

    fn enclosing_heading_for_fold(&self, line: usize) -> Option<(usize, usize)> {
        if self.lines.is_empty() {
            return None;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let cur = line.min(self.lines.len() - 1);
        for i in (0..=cur).rev() {
            if !in_fence[i]
                && let Some(lvl) = is_heading_line(&self.lines[i])
            {
                return Some((i, lvl));
            }
        }
        None
    }

    /// Org-mode local `Tab` cycle on the current (or enclosing) heading:
    /// `Expanded → FOLDED → CHILDREN (if subheadings exist) → SUBTREE (expanded)`.
    pub fn fold_cycle(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let Some((h, lvl)) = self.enclosing_heading_for_fold(self.cursor.line) else {
            self.set_status("No heading to fold");
            return;
        };
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let end = heading_subtree_end(&self.lines, &in_fence, h, lvl);
        if end <= h {
            self.set_status("Nothing to fold under heading");
            return;
        }
        let children = direct_child_headings(&self.lines, &in_fence, h, lvl);
        let cur_state = self.folded_headings.get(&h).copied();

        match cur_state {
            None => {
                self.folded_headings.retain(|&k, _| k <= h || k > end);
                self.folded_headings.insert(h, FoldState::Folded);
                self.set_status(format!("FOLDED ({} lines)", end - h));
            }
            Some(FoldState::Folded) => {
                if !children.is_empty() {
                    self.folded_headings.retain(|&k, _| k <= h || k > end);
                    self.folded_headings.insert(h, FoldState::Children);
                    for &c in &children {
                        if let Some(c_lvl) = is_heading_line(&self.lines[c])
                            && heading_subtree_end(&self.lines, &in_fence, c, c_lvl) > c
                        {
                            self.folded_headings.insert(c, FoldState::Folded);
                        }
                    }
                    self.set_status(format!("CHILDREN ({} subheadings)", children.len()));
                } else {
                    self.folded_headings.remove(&h);
                    self.set_status("SUBTREE (expanded)");
                }
            }
            Some(FoldState::Children) => {
                self.folded_headings.retain(|&k, _| k < h || k > end);
                self.set_status("SUBTREE (expanded)");
            }
        }

        if self.cursor.line != h {
            self.cursor = Cursor { line: h, col: 0 };
            self.clear_selection();
        }
        self.clamp_cursors_to_visible();
        self.global_fold_phase = GlobalFoldPhase::ShowAll;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Fold the current (or enclosing) heading immediately (`Ctrl-Shift-[`).
    pub fn fold_section(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let Some((h, lvl)) = self.enclosing_heading_for_fold(self.cursor.line) else {
            self.set_status("No heading to fold");
            return;
        };
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let end = heading_subtree_end(&self.lines, &in_fence, h, lvl);
        if end <= h {
            self.set_status("Nothing to fold under heading");
            return;
        }
        self.folded_headings.retain(|&k, _| k <= h || k > end);
        self.folded_headings.insert(h, FoldState::Folded);
        if self.cursor.line > h && self.cursor.line <= end {
            self.cursor = Cursor { line: h, col: 0 };
            self.clear_selection();
        }
        self.clamp_cursors_to_visible();
        self.global_fold_phase = GlobalFoldPhase::ShowAll;
        self.revision = self.revision.wrapping_add(1);
        self.set_status(format!("FOLDED ({} lines)", end - h));
    }

    /// Unfold the current (or enclosing) heading subtree immediately (`Ctrl-Shift-]`).
    pub fn unfold_section(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let Some((h, lvl)) = self.enclosing_heading_for_fold(self.cursor.line) else {
            self.set_status("No heading to unfold");
            return;
        };
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let end = heading_subtree_end(&self.lines, &in_fence, h, lvl);
        let before = self.folded_headings.len();
        self.folded_headings.retain(|&k, _| k < h || k > end);
        if self.folded_headings.len() != before {
            self.revision = self.revision.wrapping_add(1);
            self.set_status("Unfolded section");
        } else {
            self.set_status("Section already expanded");
        }
    }

    /// Org-mode global `Shift-Tab` visibility cycle: `OVERVIEW → CONTENTS → SHOW ALL`.
    pub fn fold_cycle_global(&mut self) {
        if !self.fold_enabled {
            return;
        }
        if self.folded_headings.is_empty() || self.global_fold_phase == GlobalFoldPhase::ShowAll {
            self.fold_overview();
        } else if self.global_fold_phase == GlobalFoldPhase::Overview {
            let prev = self.folded_headings.clone();
            self.fold_contents();
            // If all headings are flat leaves so CONTENTS == OVERVIEW, skip straight to SHOW ALL.
            if self.folded_headings == prev {
                self.unfold_all();
            }
        } else {
            self.unfold_all();
        }
    }

    /// Fold all top-level entry headings (date stamps / shallowest non-banner headings).
    pub fn fold_overview(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let mut candidates: Vec<(usize, usize)> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                if in_fence[i] || (i == 0 && is_banner_line(l)) {
                    None
                } else {
                    is_heading_line(l).map(|lvl| (i, lvl))
                }
            })
            .collect();
        if candidates.is_empty()
            && let Some(l) = self.lines.first()
            && !in_fence[0]
            && let Some(lvl) = is_heading_line(l)
        {
            candidates.push((0, lvl));
        }
        let Some(top_lvl) = candidates.iter().map(|&(_, lvl)| lvl).min() else {
            self.set_status("No headings to fold");
            return;
        };

        self.folded_headings.clear();
        for (h, lvl) in candidates {
            if lvl == top_lvl && heading_subtree_end(&self.lines, &in_fence, h, lvl) > h {
                self.folded_headings.insert(h, FoldState::Folded);
            }
        }
        if self.folded_headings.is_empty() {
            self.global_fold_phase = GlobalFoldPhase::ShowAll;
            self.set_status("Nothing to fold");
            return;
        }
        self.global_fold_phase = GlobalFoldPhase::Overview;
        self.clamp_cursors_to_visible();
        self.revision = self.revision.wrapping_add(1);
        self.set_status(format!(
            "OVERVIEW ({} entries folded — Shift-Tab for CONTENTS)",
            self.folded_headings.len()
        ));
    }

    /// Show all headings at every level while folding every body section (`CONTENTS`).
    pub fn fold_contents(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let headings: Vec<(usize, usize)> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                if in_fence[i] || (i == 0 && is_banner_line(l)) {
                    None
                } else {
                    is_heading_line(l).map(|lvl| (i, lvl))
                }
            })
            .collect();
        if headings.is_empty() {
            self.set_status("No headings to fold");
            return;
        }

        self.folded_headings.clear();
        for (h, lvl) in headings {
            let end = heading_subtree_end(&self.lines, &in_fence, h, lvl);
            if end <= h {
                continue;
            }
            let children = direct_child_headings(&self.lines, &in_fence, h, lvl);
            if !children.is_empty() {
                self.folded_headings.insert(h, FoldState::Children);
            } else {
                self.folded_headings.insert(h, FoldState::Folded);
            }
        }
        if self.folded_headings.is_empty() {
            self.global_fold_phase = GlobalFoldPhase::ShowAll;
            self.set_status("Nothing to fold");
            return;
        }
        self.global_fold_phase = GlobalFoldPhase::Contents;
        self.clamp_cursors_to_visible();
        self.revision = self.revision.wrapping_add(1);
        self.set_status("CONTENTS (all headings visible — Shift-Tab for SHOW ALL)");
    }

    /// Expand every folded heading (`SHOW ALL`).
    pub fn unfold_all(&mut self) {
        let had = !self.folded_headings.is_empty();
        self.folded_headings.clear();
        self.global_fold_phase = GlobalFoldPhase::ShowAll;
        if had {
            self.revision = self.revision.wrapping_add(1);
        }
        self.set_status("SHOW ALL (unfolded)");
    }

    /// Snapshot current folded headings & inline-image visibility for cross-session persistence.
    /// Deliberately excludes narrowing (never persisted across sessions).
    pub fn capture_view_state(&self) -> crate::history::NoteViewState {
        let mut folds = Vec::new();
        if self.fold_enabled && !self.folded_headings.is_empty() {
            let in_fence = crate::syntax::fenced_line_mask(&self.lines);
            let mut rev_counts: HashMap<String, usize> = HashMap::new();
            for i in (0..self.lines.len()).rev() {
                if in_fence[i] || is_heading_line(&self.lines[i]).is_none() {
                    continue;
                }
                let heading = self.lines[i].trim().to_string();
                let occ = *rev_counts.entry(heading.clone()).or_insert(0);
                *rev_counts.get_mut(&heading).unwrap() += 1;
                if let Some(&fs) = self.folded_headings.get(&i) {
                    folds.push(crate::history::SavedFoldEntry {
                        heading,
                        rev_occ: occ,
                        state: match fs {
                            FoldState::Folded => "folded".to_string(),
                            FoldState::Children => "children".to_string(),
                        },
                    });
                }
            }
            folds.reverse();
        }

        let mut shown_image_targets = Vec::new();
        if !self.shown_image_lines.is_empty() {
            let in_fence = crate::syntax::fenced_line_mask(&self.lines);
            for &line_idx in &self.shown_image_lines {
                if line_idx < self.lines.len()
                    && !in_fence[line_idx]
                    && let Some((_, target)) = parse_markdown_image(&self.lines[line_idx])
                    && !shown_image_targets.iter().any(|t| t == &target)
                {
                    shown_image_targets.push(target);
                }
            }
        }

        crate::history::NoteViewState {
            folds,
            show_all_images: self.show_all_images,
            shown_image_targets,
        }
    }

    /// Restore previously saved folded headings & inline-image visibility (ignoring narrowing).
    /// Always keeps the active cursor line unfolded and visible.
    pub fn apply_view_state(&mut self, state: &crate::history::NoteViewState) {
        if !self.fold_enabled || state.is_empty() {
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);

        if !state.folds.is_empty() {
            let mut saved_map: HashMap<(&str, usize), FoldState> = HashMap::new();
            for entry in &state.folds {
                let fs = match entry.state.as_str() {
                    "children" => FoldState::Children,
                    _ => FoldState::Folded,
                };
                saved_map.insert((entry.heading.as_str(), entry.rev_occ), fs);
            }

            let mut rev_counts: HashMap<String, usize> = HashMap::new();
            for i in (0..self.lines.len()).rev() {
                if in_fence[i] {
                    continue;
                }
                let Some(lvl) = is_heading_line(&self.lines[i]) else {
                    continue;
                };
                let heading = self.lines[i].trim().to_string();
                let occ = *rev_counts.entry(heading.clone()).or_insert(0);
                *rev_counts.get_mut(&heading).unwrap() += 1;
                if let Some(&fs) = saved_map.get(&(heading.as_str(), occ)) {
                    let end = heading_subtree_end(&self.lines, &in_fence, i, lvl);
                    if end > i {
                        self.folded_headings.insert(i, fs);
                    }
                }
            }
        }

        self.show_all_images = state.show_all_images;
        if !state.shown_image_targets.is_empty() {
            for (i, line) in self.lines.iter().enumerate() {
                if !in_fence[i]
                    && let Some((_, target)) = parse_markdown_image(line)
                    && state.shown_image_targets.iter().any(|t| t == &target)
                {
                    self.shown_image_lines.insert(i);
                }
            }
        }

        // Never leave the initial cursor hidden inside a restored fold (e.g. freshly prepended entry).
        self.reveal_line(self.cursor.line);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Unfold any ancestor heading(s) that currently hide `target_line` (used by Find & Goto).
    pub fn reveal_line(&mut self, target_line: usize) {
        if self.folded_headings.is_empty() {
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let to_remove: Vec<usize> = self
            .folded_headings
            .keys()
            .copied()
            .filter(|&h| {
                h < target_line
                    && h < self.lines.len()
                    && !in_fence[h]
                    && is_heading_line(&self.lines[h]).is_some_and(|lvl| {
                        heading_subtree_end(&self.lines, &in_fence, h, lvl) >= target_line
                    })
            })
            .collect();
        if !to_remove.is_empty() {
            for h in to_remove {
                self.folded_headings.remove(&h);
            }
            self.global_fold_phase = GlobalFoldPhase::ShowAll;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn unfold_at(&mut self, line: usize) {
        if self.folded_headings.remove(&line).is_some() {
            self.global_fold_phase = GlobalFoldPhase::ShowAll;
        }
    }

    fn clamp_cursors_to_visible(&mut self) {
        if self.folded_headings.is_empty() {
            return;
        }
        let (hidden, _) = self.fold_layout();
        if hidden.get(self.cursor.line).copied().unwrap_or(false) {
            let mut l = self.cursor.line;
            while l > 0 && hidden[l] {
                l -= 1;
            }
            self.cursor = Cursor {
                line: l,
                col: self.lines[l].len(),
            };
            self.clear_selection();
        }
        self.extra_cursors
            .retain(|e| !hidden.get(e.cursor.line).copied().unwrap_or(false));
    }

    /// Keep `folded_headings` and `shown_image_lines` in sync after a line-count change at `at_line`.
    fn adjust_folds_after_line_change(&mut self, old_len: usize, at_line: usize) {
        let new_len = self.lines.len();
        let delta = new_len as isize - old_len as isize;
        let shift_line = |line: usize| -> Option<usize> {
            if line <= at_line {
                if line < new_len { Some(line) } else { None }
            } else if delta >= 0 {
                Some(line + delta as usize)
            } else {
                let removed = (-delta) as usize;
                if line <= at_line + removed {
                    None
                } else {
                    Some(line - removed)
                }
            }
        };

        if !self.folded_headings.is_empty() {
            let mut updated = BTreeMap::new();
            for (h, state) in std::mem::take(&mut self.folded_headings) {
                if let Some(nh) = shift_line(h)
                    && nh < new_len
                    && is_heading_line(&self.lines[nh]).is_some()
                {
                    updated.insert(nh, state);
                }
            }
            self.folded_headings = updated;
        }

        if !self.shown_image_lines.is_empty() {
            let mut updated = BTreeSet::new();
            for l in std::mem::take(&mut self.shown_image_lines) {
                if let Some(nl) = shift_line(l)
                    && nl < new_len
                    && parse_markdown_image(&self.lines[nl]).is_some()
                {
                    updated.insert(nl);
                }
            }
            self.shown_image_lines = updated;
        }
    }

    // ---- Inline image preview toggling & cycling ----

    pub fn is_image_shown_on_line(&self, line: usize) -> bool {
        self.fold_enabled && (self.show_all_images || self.shown_image_lines.contains(&line))
    }

    pub fn image_preview_badge(&self) -> Option<String> {
        if !self.fold_enabled {
            return None;
        }
        if self.show_all_images {
            Some("[ALL IMGS]".to_string())
        } else if !self.shown_image_lines.is_empty() {
            let n = self.shown_image_lines.len();
            Some(if n == 1 {
                "[1 IMG]".to_string()
            } else {
                format!("[{n} IMGS]")
            })
        } else {
            None
        }
    }

    fn is_cursor_on_image(&self) -> bool {
        if !self.fold_enabled || self.cursor.line >= self.lines.len() {
            return false;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        !in_fence[self.cursor.line] && parse_markdown_image(&self.lines[self.cursor.line]).is_some()
    }

    fn image_lines(&self) -> Vec<usize> {
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                if !in_fence[i] && parse_markdown_image(l).is_some() {
                    Some(i)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Cycle inline image previews in Org-style order:
    /// - On an image line: **show this one → show all → back to text only** (skips "all" if only 1 image exists).
    /// - Off an image line: **show all → back to text only**.
    pub fn cycle_images(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let imgs = self.image_lines();
        if imgs.is_empty() {
            let changed = self.show_all_images || !self.shown_image_lines.is_empty();
            self.show_all_images = false;
            self.shown_image_lines.clear();
            if changed {
                self.revision = self.revision.wrapping_add(1);
            }
            self.set_status("No Markdown images in buffer");
            return;
        }

        let on_img = imgs.contains(&self.cursor.line);
        if self.show_all_images {
            self.show_all_images = false;
            self.shown_image_lines.clear();
            self.set_status("Images: text only");
        } else if on_img {
            if self.shown_image_lines.contains(&self.cursor.line) {
                if imgs.len() > 1 {
                    self.show_all_images = true;
                    self.shown_image_lines.clear();
                    self.set_status(format!(
                        "Images: showing all ({}) — repeat for text only",
                        imgs.len()
                    ));
                } else {
                    self.shown_image_lines.clear();
                    self.set_status("Images: text only");
                }
            } else {
                self.shown_image_lines.insert(self.cursor.line);
                if imgs.len() > 1 {
                    self.set_status("Image preview: this image — repeat for all");
                } else {
                    self.set_status("Image preview: shown — repeat for text only");
                }
            }
        } else if !self.shown_image_lines.is_empty() && self.shown_image_lines.len() >= imgs.len() {
            self.shown_image_lines.clear();
            self.set_status("Images: text only");
        } else {
            self.show_all_images = true;
            self.shown_image_lines.clear();
            self.set_status(format!(
                "Images: showing all ({}) — repeat for text only",
                imgs.len()
            ));
        }

        self.revision = self.revision.wrapping_add(1);
    }

    pub fn show_all_images(&mut self) {
        if !self.fold_enabled {
            return;
        }
        let imgs = self.image_lines();
        if imgs.is_empty() {
            self.set_status("No Markdown images in buffer");
            return;
        }
        self.show_all_images = true;
        self.shown_image_lines.clear();
        self.revision = self.revision.wrapping_add(1);
        self.set_status(format!("Images: showing all ({})", imgs.len()));
    }

    pub fn hide_all_images(&mut self) {
        let changed = self.show_all_images || !self.shown_image_lines.is_empty();
        self.show_all_images = false;
        self.shown_image_lines.clear();
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        self.set_status("Images: text only");
    }

    /// Prepend a fresh timestamped entry block at the top of the scratchpad (under the
    /// banner if present), widening first if narrowed, and move the cursor into its body.
    pub fn prepend_timestamped_entry(&mut self, entry_rule: &str, timestamp_line: &str) {
        self.extra_cursors.clear();
        if self.is_narrowed() {
            self.widen();
        }
        self.push_undo(EditGroup::None);
        self.clear_selection();

        let has_banner = self
            .lines
            .first()
            .is_some_and(|l| is_banner_line(l));
        let old_len = self.lines.len();
        let insert_idx = if has_banner {
            while self.lines.len() < 3 {
                self.lines.push(String::new());
            }
            3
        } else {
            0
        };

        let block = [
            entry_rule.to_string(),
            timestamp_line.to_string(),
            String::new(),
            String::new(),
        ];
        self.lines.splice(insert_idx..insert_idx, block);
        self.adjust_folds_after_line_change(old_len, insert_idx.saturating_sub(1));
        self.cursor = Cursor {
            line: insert_idx + 3,
            col: 0,
        };
        self.preferred_char_col = None;
        self.mark_dirty();
        self.set_status("Prepended new timestamped entry");
    }

    /// Insert a timestamped block at the current cursor position and place the cursor
    /// on the fresh body line immediately beneath it.
    pub fn insert_timestamped_block(&mut self, entry_rule: &str, timestamp_line: &str) {
        self.extra_cursors.clear();
        self.push_undo(EditGroup::None);
        if self.selection_range().is_some() {
            self.delete_selection_internal();
        } else {
            self.clear_selection();
        }

        let cur = self.cursor.line.min(self.lines.len().saturating_sub(1));
        let mut insert_at = if self.lines[cur].trim().is_empty() {
            cur
        } else {
            cur + 1
        };

        let mut block = Vec::with_capacity(5);
        if insert_at > 0 && !self.lines[insert_at - 1].trim().is_empty() {
            block.push(String::new());
        }
        block.push(entry_rule.to_string());
        block.push(timestamp_line.to_string());
        block.push(String::new());
        let body_offset = block.len();
        block.push(String::new());

        let old_len = self.lines.len();
        insert_at = insert_at.min(self.lines.len());
        self.unfold_at(cur);
        self.lines.splice(insert_at..insert_at, block);
        self.adjust_folds_after_line_change(old_len, cur);
        self.cursor = Cursor {
            line: insert_at + body_offset,
            col: 0,
        };
        self.preferred_char_col = None;
        self.mark_dirty();
        self.set_status("Inserted timestamped block");
    }

    /// Atomically replace `lines[start..end_exclusive]` with `replacement` as a single undoable edit,
    /// adjusting folded headings and keeping cursors safely in bounds.
    pub fn replace_line_range(
        &mut self,
        start: usize,
        end_exclusive: usize,
        replacement: Vec<String>,
    ) {
        self.push_undo(EditGroup::None);
        let old_len = self.lines.len();
        let s = start.min(old_len);
        let e = end_exclusive.clamp(s, old_len);
        let anchor_line = s.saturating_sub(1).min(old_len.saturating_sub(1));
        self.unfold_at(anchor_line);
        self.lines.splice(s..e, replacement);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.adjust_folds_after_line_change(old_len, anchor_line);
        self.cursor.line = self.cursor.line.min(self.lines.len().saturating_sub(1));
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        self.clear_selection();
        self.extra_cursors.clear();
        self.preferred_char_col = None;
        self.mark_dirty();
    }

    /// Align the Markdown table under the cursor (or any tables overlapping the current selection).
    pub fn format_md_table(&mut self) {
        if !self.fold_enabled {
            self.set_status("Markdown table formatting disabled in non-Markdown file");
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        if let Some(tbl) = crate::table::find_table_at_line(&self.lines, &in_fence, self.cursor.line)
        {
            let row_idx = self.cursor.line - tbl.start_line;
            let col_idx = crate::table::cell_index_at_col(
                &self.lines[self.cursor.line],
                self.cursor.col,
            )
            .min(tbl.num_cols.saturating_sub(1));
            let formatted = crate::table::format_table(&tbl);
            let rows_n = tbl.rows.len();
            let cols_n = tbl.num_cols;
            if formatted != self.lines[tbl.start_line..=tbl.end_line] {
                self.replace_line_range(tbl.start_line, tbl.end_line + 1, formatted);
                let target_line = (tbl.start_line + row_idx).min(self.lines.len().saturating_sub(1));
                let target_col = crate::table::cell_start_byte_col(&self.lines[target_line], col_idx);
                self.cursor = Cursor {
                    line: target_line,
                    col: target_col,
                };
                self.set_status(format!("Formatted table ({rows_n}×{cols_n})"));
            } else {
                self.set_status("Table already aligned");
            }
            return;
        }

        // If a selection spans one or more tables, format them all cleanly.
        if let Some((start, end)) = self.selection_range() {
            let tables: Vec<_> = crate::table::find_all_tables(&self.lines, &in_fence)
                .into_iter()
                .filter(|t| t.end_line >= start.line && t.start_line <= end.line)
                .collect();
            if !tables.is_empty() {
                self.apply_table_batch(&tables);
                return;
            }
        }

        self.set_status("Not inside a Markdown table (try M-x format-all-tables)");
    }

    /// Align every Markdown table in the active note (skipping fenced code blocks) in one undo step.
    pub fn format_all_tables(&mut self) {
        if !self.fold_enabled {
            self.set_status("Markdown table formatting disabled in non-Markdown file");
            return;
        }
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let tables = crate::table::find_all_tables(&self.lines, &in_fence);
        if tables.is_empty() {
            self.set_status("No Markdown tables found");
            return;
        }
        self.apply_table_batch(&tables);
    }

    fn apply_table_batch(&mut self, tables: &[crate::table::TableBlock]) {
        let mut updates: Vec<(usize, usize, Vec<String>)> = Vec::new();
        for tbl in tables {
            let formatted = crate::table::format_table(tbl);
            if formatted != self.lines[tbl.start_line..=tbl.end_line] {
                updates.push((tbl.start_line, tbl.end_line, formatted));
            }
        }
        if updates.is_empty() {
            let n = tables.len();
            let noun = if n == 1 { "table" } else { "tables" };
            self.set_status(format!("All {n} {noun} already aligned"));
            return;
        }

        self.push_undo(EditGroup::None);
        for (start, end, formatted) in updates.iter().rev() {
            self.lines.splice(*start..=*end, formatted.clone());
        }
        self.cursor.line = self.cursor.line.min(self.lines.len().saturating_sub(1));
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        self.clear_selection();
        self.extra_cursors.clear();
        self.preferred_char_col = None;
        self.mark_dirty();
        let n = updates.len();
        let noun = if n == 1 { "table" } else { "tables" };
        self.set_status(format!("Formatted {n} {noun}"));
    }

    /// Org-mode `Tab` / `Shift-Tab` inside a Markdown table: align the table and move to the
    /// next (or previous) cell, appending a fresh empty row when pressing `Tab` on the final cell.
    fn table_tab(&mut self, backward: bool) -> bool {
        let in_fence = crate::syntax::fenced_line_mask(&self.lines);
        let Some(tbl) = crate::table::find_table_at_line(&self.lines, &in_fence, self.cursor.line)
        else {
            return false;
        };

        let row_idx = self.cursor.line - tbl.start_line;
        let col_idx = crate::table::cell_index_at_col(
            &self.lines[self.cursor.line],
            self.cursor.col,
        )
        .min(tbl.num_cols.saturating_sub(1));

        let mut formatted = crate::table::format_table(&tbl);
        let is_sep = |r: usize| matches!(tbl.rows.get(r), Some(crate::table::TableRow::Separator(_)));

        let (target_row, target_col) = if !backward {
            if !is_sep(row_idx) && col_idx + 1 < tbl.num_cols {
                (row_idx, col_idx + 1)
            } else {
                // Advance to next non-separator row
                let mut next_r = row_idx + 1;
                while next_r < tbl.rows.len() && is_sep(next_r) {
                    next_r += 1;
                }
                if next_r < tbl.rows.len() {
                    (next_r, 0)
                } else {
                    // Org-mode: Tab past last cell appends a fresh empty aligned row
                    formatted.push(crate::table::format_empty_row(&tbl));
                    (formatted.len() - 1, 0)
                }
            }
        } else if !is_sep(row_idx) && col_idx > 0 {
            (row_idx, col_idx - 1)
        } else {
            let mut prev_r = row_idx;
            let mut found = None;
            while prev_r > 0 {
                prev_r -= 1;
                if !is_sep(prev_r) {
                    found = Some((prev_r, tbl.num_cols.saturating_sub(1)));
                    break;
                }
            }
            found.unwrap_or((0, 0))
        };

        if formatted != self.lines[tbl.start_line..=tbl.end_line] {
            self.replace_line_range(tbl.start_line, tbl.end_line + 1, formatted);
        }

        let dest_line = (tbl.start_line + target_row).min(self.lines.len().saturating_sub(1));
        let dest_col = crate::table::cell_start_byte_col(&self.lines[dest_line], target_col);
        self.set_cursor(dest_line, dest_col, false);
        true
    }

    pub fn last_kill(&self) -> Option<&str> {
        self.kill_ring.last().map(String::as_str)
    }

    /// Execute a sequence of composable actions (e.g. `SelectToEndOfLine,Cut` or `Save,Quit`).
    pub fn perform_chain(&mut self, actions: &[Action], page_rows: usize) -> Vec<ActionEffect> {
        let mut effects = Vec::new();
        for action in actions {
            let eff = self.perform_action(action, page_rows);
            if eff != ActionEffect::None {
                effects.push(eff);
            }
        }
        effects
    }

    pub fn perform_action(&mut self, action: &Action, page_rows: usize) -> ActionEffect {
        let is_kill_op = matches!(action, Action::KillLine);
        if !is_kill_op {
            self.last_was_kill = false;
        }

        match action {
            // Navigation (extends selection automatically when Emacs mark_mode is active)
            Action::CursorUp => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_vertical(-1, ext));
            }
            Action::CursorDown => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_vertical(1, ext));
            }
            Action::CursorLeft => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_left(ext));
            }
            Action::CursorRight => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_right(ext));
            }
            Action::WordLeft => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_word_left(ext));
            }
            Action::WordRight => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_word_right(ext));
            }
            Action::StartOfLine => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_line_start(ext));
            }
            Action::EndOfLine => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_line_end(ext));
            }
            Action::StartOfBuffer => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_buffer_start(ext));
            }
            Action::EndOfBuffer => {
                let ext = self.mark_mode;
                self.move_all_cursors(|ed| ed.move_buffer_end(ext));
            }
            Action::PageUp => {
                let ext = self.mark_mode;
                let step = -(page_rows.max(1) as isize);
                self.move_all_cursors(|ed| ed.move_vertical(step, ext));
            }
            Action::PageDown => {
                let ext = self.mark_mode;
                let step = page_rows.max(1) as isize;
                self.move_all_cursors(|ed| ed.move_vertical(step, ext));
            }
            Action::NextHeading => {
                self.extra_cursors.clear();
                self.jump_heading(1);
            }
            Action::PrevHeading => {
                self.extra_cursors.clear();
                self.jump_heading(-1);
            }

            // Explicit selection
            Action::SelectUp => self.move_all_cursors(|ed| ed.move_vertical(-1, true)),
            Action::SelectDown => self.move_all_cursors(|ed| ed.move_vertical(1, true)),
            Action::SelectLeft => self.move_all_cursors(|ed| ed.move_left(true)),
            Action::SelectRight => self.move_all_cursors(|ed| ed.move_right(true)),
            Action::SelectWordLeft => self.move_all_cursors(|ed| ed.move_word_left(true)),
            Action::SelectWordRight => self.move_all_cursors(|ed| ed.move_word_right(true)),
            Action::SelectToStartOfLine => self.move_all_cursors(|ed| ed.move_line_start(true)),
            Action::SelectToEndOfLine => self.move_all_cursors(|ed| ed.move_line_end(true)),
            Action::SelectToStart => self.move_all_cursors(|ed| ed.move_buffer_start(true)),
            Action::SelectToEnd => self.move_all_cursors(|ed| ed.move_buffer_end(true)),
            Action::SelectAll => {
                self.extra_cursors.clear();
                self.mark_mode = false;
                self.anchor = Some(Cursor { line: 0, col: 0 });
                let last_line = self.lines.len().saturating_sub(1);
                let last_col = self.lines[last_line].len();
                self.cursor = Cursor {
                    line: last_line,
                    col: last_col,
                };
                self.preferred_char_col = None;
            }
            Action::ToggleMark => {
                if self.mark_mode {
                    self.mark_mode = false;
                    self.anchor = None;
                    for extra in &mut self.extra_cursors {
                        extra.anchor = None;
                    }
                    self.set_status("Mark cleared");
                } else {
                    self.mark_mode = true;
                    self.anchor = Some(self.cursor);
                    for extra in &mut self.extra_cursors {
                        extra.anchor = Some(extra.cursor);
                    }
                    self.set_status("Mark set — move cursor, Enter to copy");
                }
            }

            // Editing
            Action::InsertNewline => {
                // Emacs mark-and-copy workflow: C-Space -> move -> Enter copies to kill-ring + clipboard!
                if self.mark_mode && !self.has_extra_cursors() {
                    if let Some(text) = self.selected_text() {
                        self.push_kill(text.clone(), false);
                        let chars = text.chars().count();
                        self.clear_selection();
                        self.set_status(format!("Copied {chars} chars"));
                        return ActionEffect::CopyToClipboard(text);
                    } else {
                        self.clear_selection();
                        self.set_status("Mark cleared (empty)");
                        return ActionEffect::None;
                    }
                }
                self.insert_str("\n");
            }
            Action::Backspace => self.backspace(),
            Action::Delete => self.delete_forward(),
            Action::DeleteWordLeft => self.delete_word_left(false),
            Action::DeleteWordRight => self.delete_word_right(),
            Action::DeleteLine => {
                let killed = self.delete_current_lines();
                if !killed.is_empty() {
                    self.push_kill(killed.clone(), false);
                    return ActionEffect::CopyToClipboard(killed);
                }
            }
            Action::DuplicateLine => self.duplicate_lines(),
            Action::MoveLinesUp => self.move_lines(-1),
            Action::MoveLinesDown => self.move_lines(1),
            Action::Indent => self.indent(),
            Action::Outdent => self.outdent(),
            Action::ToggleComment => self.toggle_comment(),

            // Clipboard & kill-ring
            Action::Copy => {
                if self.has_extra_cursors() {
                    let copied = self.copy_all_cursors();
                    if !copied.is_empty() {
                        let count = self.cursor_count();
                        self.push_kill(copied.clone(), false);
                        self.clear_selection();
                        self.set_status(format!("Copied from {count} cursors"));
                        return ActionEffect::CopyToClipboard(copied);
                    }
                } else if let Some(text) = self.selected_text() {
                    self.push_kill(text.clone(), false);
                    let chars = text.chars().count();
                    self.clear_selection();
                    self.set_status(format!("Copied {chars} chars"));
                    return ActionEffect::CopyToClipboard(text);
                } else {
                    // Micro-style convenience: copying with no selection copies the current line.
                    let line_text = format!("{}\n", self.lines[self.cursor.line]);
                    self.push_kill(line_text.clone(), false);
                    self.set_status("Copied line");
                    return ActionEffect::CopyToClipboard(line_text);
                }
            }
            Action::Cut => {
                if self.has_extra_cursors() {
                    let cut = self.cut_all_cursors();
                    if !cut.is_empty() {
                        self.push_kill(cut.clone(), false);
                        self.set_status(format!("Cut from {} cursors", self.cursor_count()));
                        return ActionEffect::CopyToClipboard(cut);
                    }
                } else if let Some(text) = self.selected_text() {
                    self.push_undo(EditGroup::None);
                    self.delete_selection_internal();
                    self.push_kill(text.clone(), false);
                    self.set_status("Cut selection");
                    return ActionEffect::CopyToClipboard(text);
                } else {
                    let killed = self.delete_current_lines();
                    if !killed.is_empty() {
                        self.push_kill(killed.clone(), false);
                        self.set_status("Cut line");
                        return ActionEffect::CopyToClipboard(killed);
                    }
                }
            }
            Action::CutOrDeleteWordLeft => {
                if self.has_extra_cursors() {
                    let any_sel = self.selection_range().is_some()
                        || self
                            .extra_cursors
                            .iter()
                            .any(|e| e.selection_range().is_some());
                    let killed = if any_sel {
                        self.cut_all_cursors()
                    } else {
                        self.delete_word_left_return()
                    };
                    if !killed.is_empty() {
                        self.push_kill(killed.clone(), false);
                        return ActionEffect::CopyToClipboard(killed);
                    }
                } else if let Some(text) = self.selected_text() {
                    self.push_undo(EditGroup::None);
                    self.delete_selection_internal();
                    self.push_kill(text.clone(), false);
                    self.set_status("Killed region");
                    return ActionEffect::CopyToClipboard(text);
                } else {
                    let killed = self.delete_word_left_return();
                    if !killed.is_empty() {
                        self.push_kill(killed.clone(), false);
                        return ActionEffect::CopyToClipboard(killed);
                    }
                }
            }
            Action::Paste => {
                return ActionEffect::RequestPaste;
            }
            Action::Yank => {
                if let Some(text) = self.kill_ring.last().cloned() {
                    self.paste_str(&text);
                    self.set_status("Yanked");
                } else {
                    return ActionEffect::RequestPaste;
                }
            }
            Action::KillLine => {
                let killed = self.kill_to_end_of_line();
                if !killed.is_empty() {
                    let append = self.last_was_kill;
                    self.push_kill(killed, append);
                    self.last_was_kill = true;
                    if let Some(top) = self.kill_ring.last().cloned() {
                        return ActionEffect::CopyToClipboard(top);
                    }
                }
            }

            // History
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),

            // App / UI
            Action::Save => return ActionEffect::RequestSave,
            Action::Quit => return ActionEffect::RequestQuit,
            Action::Find => {
                self.mode = EditorMode::Find;
                self.replace_active = false;
                self.replace_focus_replace = false;
                if let Some(sel) = self.selected_text()
                    && !sel.contains('\n')
                    && sel.len() <= 80
                {
                    self.find_query = sel;
                }
                self.recompute_find_matches(true);
            }
            Action::Replace => self.open_replace(),
            Action::FindNext => self.jump_find(1),
            Action::FindPrevious => self.jump_find(-1),
            Action::GotoLine => {
                self.mode = EditorMode::Command;
                self.command_input = "goto ".to_string();
            }
            Action::CommandMode => {
                self.mode = EditorMode::Command;
                self.command_input.clear();
            }
            Action::Help => {
                self.mode = if self.mode == EditorMode::Help {
                    EditorMode::Normal
                } else {
                    EditorMode::Help
                };
            }
            Action::Escape => {
                if self.mode != EditorMode::Normal {
                    self.mode = EditorMode::Normal;
                } else if self.has_extra_cursors() {
                    self.clear_extra_cursors();
                    self.set_status("Single cursor");
                } else if self.mark_mode || self.anchor.is_some() {
                    self.clear_selection();
                    self.set_status("Cancelled");
                } else {
                    self.clear_status();
                    return ActionEffect::EscapeClean;
                }
            }
            Action::ToggleLineNumbers => return ActionEffect::ToggleLineNumbers,
            Action::ToggleWordWrap => return ActionEffect::ToggleWordWrap,
            Action::ToggleTheme => return ActionEffect::ToggleTheme,
            Action::ReloadConfig => return ActionEffect::ReloadConfig,
            Action::OpenConfig => return ActionEffect::OpenConfig,
            Action::Menu => return ActionEffect::OpenMenu,
            Action::Narrow => self.narrow(),
            Action::Widen => self.widen(),
            Action::ToggleNarrow => self.toggle_narrow(),
            Action::NewEntry => return ActionEffect::NewEntry,
            Action::InsertTimestamp => return ActionEffect::InsertTimestamp,
            Action::AddCursorNextMatch => self.add_cursor_next_match(),
            Action::AddCursorPrevMatch => self.add_cursor_prev_match(),
            Action::AddCursorAllMatches => self.add_cursor_all_matches(),
            Action::AddCursorAbove => self.add_cursor_above(),
            Action::AddCursorBelow => self.add_cursor_below(),
            Action::AddCursorsToLines => self.add_cursors_to_lines(),
            Action::FoldCycle => self.fold_cycle(),
            Action::FoldCycleGlobal => self.fold_cycle_global(),
            Action::FoldSection => self.fold_section(),
            Action::UnfoldSection => self.unfold_section(),
            Action::UnfoldAll => self.unfold_all(),
            Action::ToggleImages => self.cycle_images(),
            Action::ShowAllImages => self.show_all_images(),
            Action::HideAllImages => self.hide_all_images(),
            Action::FuzzyFileFinder => return ActionEffect::OpenFileFinder,
            Action::ExecuteCodeBlock => return ActionEffect::BabelRun,
            Action::ClearCodeResults => return ActionEffect::BabelClear,
            Action::FormatTable => self.format_md_table(),
        }

        ActionEffect::None
    }

    pub fn insert_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let is_simple_char = normalized.chars().count() == 1
            && !normalized.contains('\n')
            && !normalized.chars().all(char::is_whitespace);

        if self.has_extra_cursors() {
            let any_sel = self.selection_range().is_some()
                || self
                    .extra_cursors
                    .iter()
                    .any(|e| e.selection_range().is_some());
            let group = if is_simple_char && !any_sel {
                EditGroup::InsertText
            } else {
                EditGroup::None
            };
            self.apply_multi_cursor_edit(group, |_, c, _| {
                let (s, e) = c.bounds();
                Some((s, e, normalized.clone()))
            });
            return;
        }

        let group = if is_simple_char && self.anchor.is_none() {
            EditGroup::InsertText
        } else {
            EditGroup::None
        };
        self.push_undo(group);

        if self.selection_range().is_some() {
            self.delete_selection_internal();
        } else {
            self.clear_selection();
        }

        let parts: Vec<&str> = normalized.split('\n').collect();
        if parts.len() == 1 {
            self.lines[self.cursor.line].insert_str(self.cursor.col, parts[0]);
            self.cursor.col += parts[0].len();
        } else {
            let cur_line = self.cursor.line;
            let old_len = self.lines.len();
            self.unfold_at(cur_line);
            let tail = self.lines[cur_line].split_off(self.cursor.col);
            self.lines[cur_line].push_str(parts[0]);
            let mut insert_idx = cur_line + 1;
            for mid in &parts[1..parts.len() - 1] {
                self.lines.insert(insert_idx, (*mid).to_string());
                insert_idx += 1;
            }
            let last_part = parts[parts.len() - 1];
            let mut last_line = String::with_capacity(last_part.len() + tail.len());
            last_line.push_str(last_part);
            last_line.push_str(&tail);
            self.lines.insert(insert_idx, last_line);
            self.cursor.line = insert_idx;
            self.cursor.col = last_part.len();
            self.adjust_folds_after_line_change(old_len, cur_line);
        }

        self.preferred_char_col = None;
        self.mark_dirty();
    }

    pub fn select_word_at(&mut self, line: usize, col: usize) {
        let line = line.min(self.lines.len().saturating_sub(1));
        let text = &self.lines[line];
        let col = clamp_char_boundary(text, col);
        let (start, end) = word_bounds_at(text, col);
        self.mark_mode = false;
        self.anchor = Some(Cursor { line, col: start });
        self.cursor = Cursor { line, col: end };
        self.preferred_char_col = None;
    }

    pub fn select_line_at(&mut self, line: usize) {
        let line = line.min(self.lines.len().saturating_sub(1));
        self.mark_mode = false;
        self.anchor = Some(Cursor { line, col: 0 });
        self.cursor = Cursor {
            line,
            col: self.lines[line].len(),
        };
        self.preferred_char_col = None;
    }

    pub fn open_replace(&mut self) {
        self.mode = EditorMode::Find;
        self.replace_active = true;
        if let Some(sel) = self.selected_text()
            && !sel.contains('\n')
            && sel.len() <= 80
        {
            self.find_query = sel;
            self.replace_focus_replace = true;
        } else {
            self.replace_focus_replace = !self.find_query.is_empty();
        }
        self.recompute_find_matches(true);
    }

    pub fn goto_line_spec(&mut self, spec: &str) -> bool {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return false;
        }
        let (line_part, col_part) = match trimmed.split_once(':') {
            Some((l, c)) => (l.trim(), Some(c.trim())),
            None => (trimmed, None),
        };
        let Ok(raw_line) = line_part.parse::<usize>() else {
            return false;
        };
        let col_1based = match col_part {
            Some(c) if !c.is_empty() => match c.parse::<usize>() {
                Ok(n) => Some(n),
                Err(_) => return false,
            },
            _ => None,
        };
        let offset = self.narrow_line_offset();
        let target = raw_line
            .saturating_sub(1)
            .saturating_sub(offset)
            .min(self.lines.len().saturating_sub(1));
        self.reveal_line(target);
        let col_byte = match col_1based {
            Some(c) => {
                let char_idx = c.saturating_sub(1);
                self.lines[target]
                    .char_indices()
                    .nth(char_idx)
                    .map(|(b, _)| b)
                    .unwrap_or_else(|| self.lines[target].len())
            }
            None => 0,
        };
        self.set_cursor(target, col_byte, false);
        let display_line = offset + target + 1;
        if let Some(c) = col_1based {
            self.set_status(format!("Line {display_line}, Col {}", c.max(1)));
        } else {
            self.set_status(format!("Line {display_line}"));
        }
        true
    }

    fn compile_find_regex(&self) -> Result<Option<fancy_regex::Regex>, String> {
        if self.find_query.is_empty() {
            return Ok(None);
        }
        let pattern = if self.find_regex {
            self.find_query.clone()
        } else {
            fancy_regex::escape(&self.find_query).into_owned()
        };
        // Smart-case when `find_case_sensitive` is off: case-insensitive unless pattern contains uppercase.
        let case_sensitive =
            self.find_case_sensitive || self.find_query.chars().any(|c| c.is_uppercase());
        let effective = if case_sensitive {
            pattern
        } else {
            format!("(?i){pattern}")
        };
        fancy_regex::Regex::new(&effective)
            .map(Some)
            .map_err(|e| short_regex_error(&e.to_string()))
    }

    pub fn recompute_find_matches(&mut self, jump_to_nearest: bool) {
        self.find_matches.clear();
        self.find_current = None;
        self.find_error = None;

        let re = match self.compile_find_regex() {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(err) => {
                self.find_error = Some(err);
                return;
            }
        };

        for (line_idx, line) in self.lines.iter().enumerate() {
            let mut pos = 0usize;
            let mut per_line = 0usize;
            while pos <= line.len() && per_line < 5000 {
                match re.find_from_pos(line, pos) {
                    Ok(Some(m)) => {
                        let s = m.start();
                        let e = m.end();
                        if line.is_char_boundary(s) && line.is_char_boundary(e) {
                            self.find_matches.push((line_idx, s, e));
                            per_line += 1;
                        }
                        if e > s {
                            pos = e;
                        } else if s < line.len() {
                            let step = line[s..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                            pos = s + step;
                        } else {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }

        if jump_to_nearest && !self.find_matches.is_empty() {
            let idx = self
                .find_matches
                .iter()
                .position(|&(l, s, _)| (l, s) >= (self.cursor.line, self.cursor.col))
                .unwrap_or(0);
            self.focus_find_match(idx);
        }
    }

    /// Replace the currently highlighted match (expanding `$1`, `$2`, `$0`, `$$`, `\n`, `\t` in regex mode)
    /// and advance to the next match. Returns `true` if a replacement was made.
    pub fn replace_current_match(&mut self) -> bool {
        let re = match self.compile_find_regex() {
            Ok(Some(r)) => r,
            Ok(None) => {
                self.set_status("Enter a search pattern first");
                return false;
            }
            Err(err) => {
                self.find_error = Some(err);
                return false;
            }
        };

        if self.find_matches.is_empty() {
            self.recompute_find_matches(true);
        }
        let Some(cur_idx) = self.find_current else {
            self.set_status("No match to replace");
            return false;
        };
        let Some(&(line_idx, start, end)) = self.find_matches.get(cur_idx) else {
            return false;
        };
        if line_idx >= self.lines.len() || end > self.lines[line_idx].len() {
            self.recompute_find_matches(true);
            return false;
        }

        let replacement = if self.find_regex {
            match re.captures_from_pos(&self.lines[line_idx], start) {
                Ok(Some(caps)) => expand_regex_replacement(&self.replace_query, &caps),
                _ => self.replace_query.clone(),
            }
        } else {
            self.replace_query.clone()
        };

        self.push_undo(EditGroup::None);
        self.reveal_line(line_idx);
        let old_len = self.lines.len();
        let after_pos: Cursor;

        if replacement.contains('\n') {
            let normalized = replacement.replace("\r\n", "\n").replace('\r', "\n");
            let parts: Vec<&str> = normalized.split('\n').collect();
            let prefix = self.lines[line_idx][..start].to_string();
            let suffix = self.lines[line_idx][end..].to_string();
            let mut new_lines = Vec::with_capacity(parts.len());
            new_lines.push(format!("{prefix}{}", parts[0]));
            for mid in &parts[1..parts.len() - 1] {
                new_lines.push((*mid).to_string());
            }
            let last_part = parts[parts.len() - 1];
            new_lines.push(format!("{last_part}{suffix}"));
            let final_line = line_idx + new_lines.len() - 1;
            let final_col = last_part.len();
            self.lines.splice(line_idx..=line_idx, new_lines);
            self.adjust_folds_after_line_change(old_len, line_idx);
            after_pos = Cursor {
                line: final_line,
                col: final_col,
            };
        } else {
            self.lines[line_idx].replace_range(start..end, &replacement);
            after_pos = Cursor {
                line: line_idx,
                col: start + replacement.len(),
            };
        }

        self.cursor = after_pos;
        self.clear_selection();
        self.extra_cursors.clear();
        self.preferred_char_col = None;
        self.mark_dirty();

        self.recompute_find_matches(true);
        true
    }

    /// Replace every match across the active buffer in a single atomic undoable edit.
    pub fn replace_all_matches(&mut self) -> usize {
        let re = match self.compile_find_regex() {
            Ok(Some(r)) => r,
            Ok(None) => {
                self.set_status("Enter a search pattern first");
                return 0;
            }
            Err(err) => {
                self.find_error = Some(err);
                return 0;
            }
        };

        let mut total_replaced = 0usize;
        let mut new_lines: Vec<String> = Vec::with_capacity(self.lines.len());

        for line in &self.lines {
            let mut out = String::with_capacity(line.len());
            let mut last_end = 0usize;
            let mut pos = 0usize;
            let mut per_line = 0usize;

            while pos <= line.len() && per_line < 5000 {
                match re.captures_from_pos(line, pos) {
                    Ok(Some(caps)) => {
                        let Some(m) = caps.get(0) else {
                            break;
                        };
                        let s = m.start();
                        let e = m.end();
                        if !line.is_char_boundary(s) || !line.is_char_boundary(e) {
                            break;
                        }
                        out.push_str(&line[last_end..s]);
                        if self.find_regex {
                            out.push_str(&expand_regex_replacement(&self.replace_query, &caps));
                        } else {
                            out.push_str(&self.replace_query);
                        }
                        total_replaced += 1;
                        per_line += 1;
                        last_end = e;
                        if e > s {
                            pos = e;
                        } else if s < line.len() {
                            let step = line[s..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                            out.push_str(&line[s..s + step]);
                            last_end = s + step;
                            pos = s + step;
                        } else {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => break,
                }
            }
            out.push_str(&line[last_end..]);
            for seg in out.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
                new_lines.push(seg.to_string());
            }
        }

        if total_replaced == 0 {
            self.set_status("No matches to replace");
            return 0;
        }

        self.push_undo(EditGroup::None);
        let old_len = self.lines.len();
        self.lines = if new_lines.is_empty() {
            vec![String::new()]
        } else {
            new_lines
        };
        if self.lines.len() != old_len {
            self.folded_headings.clear();
        }
        self.cursor.line = self.cursor.line.min(self.lines.len().saturating_sub(1));
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        self.clear_selection();
        self.extra_cursors.clear();
        self.preferred_char_col = None;
        self.mark_dirty();

        self.recompute_find_matches(false);
        let noun = if total_replaced == 1 {
            "match"
        } else {
            "matches"
        };
        self.set_status(format!("Replaced {total_replaced} {noun}"));
        total_replaced
    }

    pub fn jump_find(&mut self, delta: isize) {
        if self.find_query.is_empty() {
            return;
        }
        if self.find_matches.is_empty() {
            self.recompute_find_matches(false);
        }
        if self.find_matches.is_empty() {
            self.set_status("No matches");
            return;
        }
        let len = self.find_matches.len() as isize;
        let current = self.find_current.unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        self.focus_find_match(next);
    }

    fn focus_find_match(&mut self, idx: usize) {
        if let Some(&(line, start, end)) = self.find_matches.get(idx) {
            self.reveal_line(line);
            self.find_current = Some(idx);
            self.mark_mode = false;
            self.anchor = Some(Cursor { line, col: start });
            self.cursor = Cursor { line, col: end };
            self.preferred_char_col = None;
        }
    }

    pub fn execute_command(&mut self) -> ActionEffect {
        let raw = self.command_input.trim().to_string();
        self.command_input.clear();
        self.mode = EditorMode::Normal;
        if raw.is_empty() {
            return ActionEffect::None;
        }

        let mut parts = raw.split_whitespace();
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().map(|s| s.to_ascii_lowercase());

        match cmd.as_str() {
            "save" | "w" => ActionEffect::RequestSave,
            "quit" | "q" | "wq" | "x" => ActionEffect::RequestQuit,
            "wrap" | "wordwrap" => ActionEffect::ToggleWordWrap,
            "linenums" | "ln" | "numbers" => ActionEffect::ToggleLineNumbers,
            "help" | "?" => {
                self.mode = EditorMode::Help;
                ActionEffect::None
            }
            "reload" | "reload-config" => ActionEffect::ReloadConfig,
            "init-config" => ActionEffect::InitConfig,
            "config" | "edit-config" => ActionEffect::OpenConfig,
            "menu" => ActionEffect::OpenMenu,
            "find-file" | "fzf" | "open-file" | "files" => ActionEffect::OpenFileFinder,
            "note" | "open" => {
                let name = raw
                    .split_once(char::is_whitespace)
                    .map(|(_, rest)| rest.trim())
                    .unwrap_or("");
                if name.is_empty() {
                    ActionEffect::OpenMenu
                } else {
                    ActionEffect::OpenNote(name.to_string())
                }
            }
            "new-secret" | "secret" | "secret-note" => {
                let name = raw
                    .split_once(char::is_whitespace)
                    .map(|(_, rest)| rest.trim())
                    .unwrap_or("");
                if name.is_empty() {
                    self.set_status("Usage: new-secret <name>");
                    ActionEffect::None
                } else {
                    ActionEffect::NewSecretNote(name.to_string())
                }
            }
            "change-passphrase" | "rekey" => ActionEffect::ChangePassphrase,
            "lock-note" | "lock" => ActionEffect::LockNote,
            "keymaps" => {
                self.set_status(format!(
                    "Keymaps: {}",
                    crate::config::KeybindPreset::list_summary()
                ));
                ActionEffect::None
            }
            "keymap" | "keybinds" | "keys" => match arg.as_deref() {
                None | Some("list") => {
                    self.set_status(format!(
                        "Keymaps: {}",
                        crate::config::KeybindPreset::list_summary()
                    ));
                    ActionEffect::None
                }
                Some("next") => ActionEffect::CycleKeybindPreset(1),
                Some("prev" | "previous") => ActionEffect::CycleKeybindPreset(-1),
                Some(name) => match crate::config::KeybindPreset::parse(name) {
                    Some(preset) => ActionEffect::SetKeybindPreset(preset),
                    None => {
                        self.set_status(format!(
                            "Unknown keymap '{name}' — try: {}",
                            crate::config::KeybindPreset::list_summary()
                        ));
                        ActionEffect::None
                    }
                },
            },
            "themes" => {
                self.set_status(format!(
                    "Themes: {}",
                    crate::config::ThemePreset::list_summary()
                ));
                ActionEffect::None
            }
            "theme" => match arg.as_deref() {
                None => ActionEffect::ToggleTheme,
                Some("next") => ActionEffect::CycleTheme(1),
                Some("prev" | "previous") => ActionEffect::CycleTheme(-1),
                Some("list") => {
                    self.set_status(format!(
                        "Themes: {}",
                        crate::config::ThemePreset::list_summary()
                    ));
                    ActionEffect::None
                }
                Some(name) => match crate::config::ThemePreset::parse(name) {
                    Some(preset) => ActionEffect::SetThemePreset(preset),
                    None => {
                        self.set_status(format!(
                            "Unknown theme '{name}' — try: {}",
                            crate::config::ThemePreset::list_summary()
                        ));
                        ActionEffect::None
                    }
                },
            },
            "narrow" => {
                self.narrow();
                ActionEffect::None
            }
            "widen" => {
                self.widen();
                ActionEffect::None
            }
            "fold" | "fold-cycle" | "org-cycle" => {
                self.fold_cycle();
                ActionEffect::None
            }
            "fold-global" | "org-shifttab" => {
                self.fold_cycle_global();
                ActionEffect::None
            }
            "fold-overview" | "overview" => {
                self.fold_overview();
                ActionEffect::None
            }
            "fold-contents" | "contents" => {
                self.fold_contents();
                ActionEffect::None
            }
            "unfold" | "unfold-section" => {
                self.unfold_section();
                ActionEffect::None
            }
            "unfold-all" | "show-all" => {
                self.unfold_all();
                ActionEffect::None
            }
            "images" | "image-cycle" | "toggle-images" | "org-toggle-inline-images" => {
                self.cycle_images();
                ActionEffect::None
            }
            "images-all" | "show-images" => {
                self.show_all_images();
                ActionEffect::None
            }
            "images-off" | "hide-images" => {
                self.hide_all_images();
                ActionEffect::None
            }
            "git-init" => ActionEffect::GitInit,
            "git-commit" => ActionEffect::GitCommit,
            "git-status" => ActionEffect::GitStatus,
            "git-log" => ActionEffect::GitLog,
            "babel-run" | "babel" | "run-block" | "eval-block" => ActionEffect::BabelRun,
            "babel-clear" | "clear-results" => ActionEffect::BabelClear,
            "format-md-table" | "format-table" | "align-table" | "table-align"
            | "org-table-align" => {
                self.format_md_table();
                ActionEffect::None
            }
            "format-all-tables" | "format-md-tables" | "align-all-tables" => {
                self.format_all_tables();
                ActionEffect::None
            }
            "next-heading" | "next-entry" => {
                self.jump_heading(1);
                ActionEffect::None
            }
            "prev-heading" | "prev-entry" => {
                self.jump_heading(-1);
                ActionEffect::None
            }
            "new-entry" | "new" => ActionEffect::NewEntry,
            "timestamp" | "stamp" => ActionEffect::InsertTimestamp,
            "mc-next" | "mc/mark-next-like-this" => {
                self.add_cursor_next_match();
                ActionEffect::None
            }
            "mc-prev" | "mc/mark-previous-like-this" => {
                self.add_cursor_prev_match();
                ActionEffect::None
            }
            "mc-all" | "mc/mark-all-like-this" => {
                self.add_cursor_all_matches();
                ActionEffect::None
            }
            "mc-lines" | "mc/edit-lines" => {
                self.add_cursors_to_lines();
                ActionEffect::None
            }
            "mc-above" => {
                self.add_cursor_above();
                ActionEffect::None
            }
            "mc-below" => {
                self.add_cursor_below();
                ActionEffect::None
            }
            "mc-clear" => {
                self.clear_extra_cursors();
                self.set_status("Single cursor");
                ActionEffect::None
            }
            "goto" | "line" => {
                if let Some(spec) = arg.as_deref()
                    && self.goto_line_spec(spec)
                {
                    // status set by goto_line_spec
                } else {
                    self.set_status("Usage: goto <line>[:<col>]");
                }
                ActionEffect::None
            }
            "replace" | "s" | "substitute" | "query-replace" => {
                self.open_replace();
                ActionEffect::None
            }
            _ => {
                if self.goto_line_spec(&cmd) {
                    // bare `42` or `42:10` jumps straight there
                } else {
                    self.set_status(format!("Unknown command: {cmd}"));
                }
                ActionEffect::None
            }
        }
    }

    // ---- Internal editing helpers ----

    fn push_undo(&mut self, group: EditGroup) {
        if group != EditGroup::None && group == self.last_edit_group && !self.undo_stack.is_empty()
        {
            return;
        }
        self.undo_stack.push(UndoState {
            lines: self.lines.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
            extra_cursors: self.extra_cursors.clone(),
            folded_headings: self.folded_headings.clone(),
        });
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.last_edit_group = group;
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(UndoState {
                lines: self.lines.clone(),
                cursor: self.cursor,
                anchor: self.anchor,
                extra_cursors: self.extra_cursors.clone(),
                folded_headings: self.folded_headings.clone(),
            });
            self.lines = prev.lines;
            self.cursor = prev.cursor;
            self.anchor = prev.anchor;
            self.extra_cursors = prev.extra_cursors;
            self.folded_headings = prev.folded_headings;
            self.mark_mode = false;
            self.preferred_char_col = None;
            self.last_edit_group = EditGroup::None;
            self.mark_dirty();
            self.set_status("Undo");
        } else {
            self.set_status("Nothing to undo");
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(UndoState {
                lines: self.lines.clone(),
                cursor: self.cursor,
                anchor: self.anchor,
                extra_cursors: self.extra_cursors.clone(),
                folded_headings: self.folded_headings.clone(),
            });
            self.lines = next.lines;
            self.cursor = next.cursor;
            self.anchor = next.anchor;
            self.extra_cursors = next.extra_cursors;
            self.folded_headings = next.folded_headings;
            self.mark_mode = false;
            self.preferred_char_col = None;
            self.last_edit_group = EditGroup::None;
            self.mark_dirty();
            self.set_status("Redo");
        } else {
            self.set_status("Nothing to redo");
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    fn push_kill(&mut self, text: String, append: bool) {
        if append && let Some(last) = self.kill_ring.last_mut() {
            last.push_str(&text);
            return;
        }
        self.kill_ring.push(text);
        if self.kill_ring.len() > 32 {
            self.kill_ring.remove(0);
        }
    }

    fn extract_range(&self, start: Cursor, end: Cursor) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_string();
        }
        let mut out = String::new();
        out.push_str(&self.lines[start.line][start.col..]);
        out.push('\n');
        for l in (start.line + 1)..end.line {
            out.push_str(&self.lines[l]);
            out.push('\n');
        }
        out.push_str(&self.lines[end.line][..end.col]);
        out
    }

    fn delete_selection_internal(&mut self) {
        let Some((start, end)) = self.selection_range() else {
            self.clear_selection();
            return;
        };

        if start.line == end.line {
            self.lines[start.line].replace_range(start.col..end.col, "");
        } else {
            let old_len = self.lines.len();
            self.unfold_at(start.line);
            let suffix = self.lines[end.line][end.col..].to_string();
            self.lines[start.line].truncate(start.col);
            self.lines[start.line].push_str(&suffix);
            self.lines.drain((start.line + 1)..=end.line);
            self.adjust_folds_after_line_change(old_len, start.line);
        }

        self.cursor = start;
        self.clear_selection();
        self.preferred_char_col = None;
        self.mark_dirty();
    }

    fn backspace(&mut self) {
        if self.has_extra_cursors() {
            let any_sel = self.selection_range().is_some()
                || self
                    .extra_cursors
                    .iter()
                    .any(|e| e.selection_range().is_some());
            let group = if any_sel {
                EditGroup::None
            } else {
                EditGroup::Backspace
            };
            self.apply_multi_cursor_edit(group, |ed, c, _| {
                if let Some((s, e)) = c.selection_range() {
                    return Some((s, e, String::new()));
                }
                if c.cursor.col > 0 {
                    let prev = prev_grapheme_boundary(&ed.lines[c.cursor.line], c.cursor.col);
                    Some((
                        Cursor {
                            line: c.cursor.line,
                            col: prev,
                        },
                        c.cursor,
                        String::new(),
                    ))
                } else if c.cursor.line > 0 {
                    let prev_line = c.cursor.line - 1;
                    Some((
                        Cursor {
                            line: prev_line,
                            col: ed.lines[prev_line].len(),
                        },
                        c.cursor,
                        String::new(),
                    ))
                } else {
                    None
                }
            });
            return;
        }
        if self.selection_range().is_some() {
            self.push_undo(EditGroup::None);
            self.delete_selection_internal();
            return;
        }
        self.clear_selection();
        if self.cursor.col > 0 {
            self.push_undo(EditGroup::Backspace);
            let prev = prev_grapheme_boundary(&self.lines[self.cursor.line], self.cursor.col);
            self.lines[self.cursor.line].replace_range(prev..self.cursor.col, "");
            self.cursor.col = prev;
            self.preferred_char_col = None;
            self.mark_dirty();
        } else if self.cursor.line > 0 {
            self.push_undo(EditGroup::None);
            let old_len = self.lines.len();
            self.reveal_line(self.cursor.line - 1);
            let current = self.lines.remove(self.cursor.line);
            self.cursor.line -= 1;
            self.cursor.col = self.lines[self.cursor.line].len();
            self.lines[self.cursor.line].push_str(&current);
            self.adjust_folds_after_line_change(old_len, self.cursor.line);
            self.preferred_char_col = None;
            self.mark_dirty();
        }
    }

    fn delete_forward(&mut self) {
        if self.has_extra_cursors() {
            let any_sel = self.selection_range().is_some()
                || self
                    .extra_cursors
                    .iter()
                    .any(|e| e.selection_range().is_some());
            let group = if any_sel {
                EditGroup::None
            } else {
                EditGroup::Delete
            };
            self.apply_multi_cursor_edit(group, |ed, c, _| {
                if let Some((s, e)) = c.selection_range() {
                    return Some((s, e, String::new()));
                }
                let line_len = ed.lines[c.cursor.line].len();
                if c.cursor.col < line_len {
                    let next = next_grapheme_boundary(&ed.lines[c.cursor.line], c.cursor.col);
                    Some((
                        c.cursor,
                        Cursor {
                            line: c.cursor.line,
                            col: next,
                        },
                        String::new(),
                    ))
                } else if c.cursor.line + 1 < ed.lines.len() {
                    Some((
                        c.cursor,
                        Cursor {
                            line: c.cursor.line + 1,
                            col: 0,
                        },
                        String::new(),
                    ))
                } else {
                    None
                }
            });
            return;
        }
        if self.selection_range().is_some() {
            self.push_undo(EditGroup::None);
            self.delete_selection_internal();
            return;
        }
        self.clear_selection();
        let line_len = self.lines[self.cursor.line].len();
        if self.cursor.col < line_len {
            self.push_undo(EditGroup::Delete);
            let next = next_grapheme_boundary(&self.lines[self.cursor.line], self.cursor.col);
            self.lines[self.cursor.line].replace_range(self.cursor.col..next, "");
            self.preferred_char_col = None;
            self.mark_dirty();
        } else if self.cursor.line + 1 < self.lines.len() {
            self.push_undo(EditGroup::None);
            let old_len = self.lines.len();
            self.unfold_at(self.cursor.line);
            let next_line = self.lines.remove(self.cursor.line + 1);
            self.lines[self.cursor.line].push_str(&next_line);
            self.adjust_folds_after_line_change(old_len, self.cursor.line);
            self.preferred_char_col = None;
            self.mark_dirty();
        }
    }

    fn delete_word_left(&mut self, _kill: bool) {
        let _ = self.delete_word_left_return();
    }

    fn delete_word_left_return(&mut self) -> String {
        if self.has_extra_cursors() {
            let mut killed_parts: Vec<String> = Vec::new();
            self.apply_multi_cursor_edit(EditGroup::None, |ed, c, _| {
                if let Some((s, e)) = c.selection_range() {
                    killed_parts.push(ed.extract_range(s, e));
                    return Some((s, e, String::new()));
                }
                let start = word_left_from(&ed.lines, c.cursor);
                if start == c.cursor {
                    return None;
                }
                killed_parts.push(ed.extract_range(start, c.cursor));
                Some((start, c.cursor, String::new()))
            });
            killed_parts.reverse();
            return killed_parts.join("\n");
        }
        if self.selection_range().is_some() {
            let text = self.selected_text().unwrap_or_default();
            self.push_undo(EditGroup::None);
            self.delete_selection_internal();
            return text;
        }
        self.clear_selection();
        let start = self.word_left_cursor();
        if start == self.cursor {
            return String::new();
        }
        self.push_undo(EditGroup::None);
        let killed = self.extract_range(start, self.cursor);
        self.anchor = Some(start);
        self.delete_selection_internal();
        killed
    }

    fn delete_word_right(&mut self) {
        if self.has_extra_cursors() {
            self.apply_multi_cursor_edit(EditGroup::None, |ed, c, _| {
                if let Some((s, e)) = c.selection_range() {
                    return Some((s, e, String::new()));
                }
                let end = word_right_from(&ed.lines, c.cursor);
                if end == c.cursor {
                    return None;
                }
                Some((c.cursor, end, String::new()))
            });
            return;
        }
        if self.selection_range().is_some() {
            self.push_undo(EditGroup::None);
            self.delete_selection_internal();
            return;
        }
        self.clear_selection();
        let end = self.word_right_cursor();
        if end == self.cursor {
            return;
        }
        self.push_undo(EditGroup::None);
        self.anchor = Some(end);
        self.delete_selection_internal();
    }

    fn kill_to_end_of_line(&mut self) -> String {
        if self.has_extra_cursors() {
            let mut killed_parts: Vec<String> = Vec::new();
            self.apply_multi_cursor_edit(EditGroup::None, |ed, c, _| {
                let line_len = ed.lines[c.cursor.line].len();
                if c.cursor.col < line_len {
                    let end = Cursor {
                        line: c.cursor.line,
                        col: line_len,
                    };
                    killed_parts.push(ed.extract_range(c.cursor, end));
                    Some((c.cursor, end, String::new()))
                } else if c.cursor.line + 1 < ed.lines.len() {
                    killed_parts.push("\n".to_string());
                    Some((
                        c.cursor,
                        Cursor {
                            line: c.cursor.line + 1,
                            col: 0,
                        },
                        String::new(),
                    ))
                } else {
                    None
                }
            });
            killed_parts.reverse();
            return killed_parts.join("\n");
        }
        self.clear_selection();
        let line_len = self.lines[self.cursor.line].len();
        if self.cursor.col < line_len {
            self.push_undo(EditGroup::None);
            let killed = self.lines[self.cursor.line].split_off(self.cursor.col);
            self.preferred_char_col = None;
            self.mark_dirty();
            killed
        } else if self.cursor.line + 1 < self.lines.len() {
            self.push_undo(EditGroup::None);
            let old_len = self.lines.len();
            self.unfold_at(self.cursor.line);
            let next_line = self.lines.remove(self.cursor.line + 1);
            self.lines[self.cursor.line].push_str(&next_line);
            self.adjust_folds_after_line_change(old_len, self.cursor.line);
            self.preferred_char_col = None;
            self.mark_dirty();
            "\n".to_string()
        } else {
            String::new()
        }
    }

    fn selected_line_span(&self) -> (usize, usize) {
        if let Some((start, end)) = self.selection_range() {
            let last = if end.col == 0 && end.line > start.line {
                end.line - 1
            } else {
                end.line
            };
            (start.line, last)
        } else {
            (self.cursor.line, self.cursor.line)
        }
    }

    fn delete_current_lines(&mut self) -> String {
        let (first, last) = self.selected_line_span();
        self.push_undo(EditGroup::None);
        let old_len = self.lines.len();
        for l in first..=last {
            self.unfold_at(l);
        }
        let mut killed = String::new();
        for l in first..=last {
            killed.push_str(&self.lines[l]);
            killed.push('\n');
        }
        self.lines.drain(first..=last);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.adjust_folds_after_line_change(old_len, first.saturating_sub(1));
        self.cursor.line = first.min(self.lines.len() - 1);
        self.cursor.col = self.cursor.col.min(self.lines[self.cursor.line].len());
        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        self.clear_selection();
        self.preferred_char_col = None;
        self.mark_dirty();
        killed
    }

    fn duplicate_lines(&mut self) {
        let (first, last) = self.selected_line_span();
        self.push_undo(EditGroup::None);
        let old_len = self.lines.len();
        let dup: Vec<String> = self.lines[first..=last].to_vec();
        let count = dup.len();
        let insert_at = last + 1;
        for (i, line) in dup.into_iter().enumerate() {
            self.lines.insert(insert_at + i, line);
        }
        self.adjust_folds_after_line_change(old_len, last);
        self.cursor.line += count;
        if let Some(a) = &mut self.anchor {
            a.line += count;
        }
        self.mark_dirty();
    }

    fn move_lines(&mut self, delta: isize) {
        let (first, last) = self.selected_line_span();
        if delta < 0 && first == 0 {
            return;
        }
        if delta > 0 && last + 1 >= self.lines.len() {
            return;
        }
        self.push_undo(EditGroup::None);
        if delta < 0 {
            let above = self.lines.remove(first - 1);
            self.lines.insert(last, above);
            self.cursor.line -= 1;
            if let Some(a) = &mut self.anchor {
                a.line -= 1;
            }
        } else {
            let below = self.lines.remove(last + 1);
            self.lines.insert(first, below);
            self.cursor.line += 1;
            if let Some(a) = &mut self.anchor {
                a.line += 1;
            }
        }
        self.mark_dirty();
    }

    fn all_selected_lines(&self) -> Vec<usize> {
        let mut set = std::collections::BTreeSet::new();
        let (first, last) = self.selected_line_span();
        for l in first..=last {
            set.insert(l);
        }
        for extra in &self.extra_cursors {
            let (s, e) = extra.bounds();
            let last_line = if e.line > s.line && e.col == 0 {
                e.line - 1
            } else {
                e.line
            };
            for l in s.line..=last_line {
                set.insert(l);
            }
        }
        set.into_iter().collect()
    }

    fn indent(&mut self) {
        if self.fold_enabled
            && !self.has_extra_cursors()
            && self.selection_range().is_none()
        {
            if self.is_cursor_on_heading() {
                self.fold_cycle();
                return;
            }
            if self.is_cursor_on_image() {
                self.cycle_images();
                return;
            }
            if self.table_tab(false) {
                return;
            }
        }
        let spaces = " ".repeat(self.tab_width);
        if !self.has_extra_cursors()
            && let Some((start, end)) = self.selection_range()
            && start.line != end.line
        {
            let (first, last) = self.selected_line_span();
            self.push_undo(EditGroup::None);
            for l in first..=last {
                self.lines[l].insert_str(0, &spaces);
            }
            self.cursor.col += spaces.len();
            if let Some(a) = &mut self.anchor {
                a.col += spaces.len();
            }
            self.mark_dirty();
            return;
        }
        self.insert_str(&spaces);
    }

    fn outdent(&mut self) {
        if self.fold_enabled
            && !self.has_extra_cursors()
            && self.selection_range().is_none()
        {
            if self.table_tab(true) {
                return;
            }
            if self.is_cursor_on_heading()
                || !self.lines[self.cursor.line].starts_with([' ', '\t'])
            {
                self.fold_cycle_global();
                return;
            }
        }
        let target_lines = self.all_selected_lines();
        let mut changed = false;
        let mut removals = Vec::with_capacity(target_lines.len());
        for l in target_lines {
            let line = &self.lines[l];
            let remove = if line.starts_with('\t') {
                1
            } else {
                line.bytes()
                    .take(self.tab_width)
                    .take_while(|&b| b == b' ')
                    .count()
            };
            if remove > 0 {
                changed = true;
            }
            removals.push((l, remove));
        }
        if !changed {
            return;
        }
        self.push_undo(EditGroup::None);
        for (l, remove) in removals {
            if remove > 0 {
                self.lines[l].drain(..remove);
                if self.cursor.line == l {
                    self.cursor.col = self.cursor.col.saturating_sub(remove);
                }
                if let Some(a) = &mut self.anchor
                    && a.line == l
                {
                    a.col = a.col.saturating_sub(remove);
                }
                for extra in &mut self.extra_cursors {
                    if extra.cursor.line == l {
                        extra.cursor.col = extra.cursor.col.saturating_sub(remove);
                    }
                    if let Some(a) = &mut extra.anchor
                        && a.line == l
                    {
                        a.col = a.col.saturating_sub(remove);
                    }
                }
            }
        }
        self.merge_overlapping_cursors();
        self.mark_dirty();
    }

    fn toggle_comment(&mut self) {
        let target_lines = self.all_selected_lines();
        self.push_undo(EditGroup::None);

        let (prefix, suffix) = if let Some((p, s)) = self.comment_format.split_once("%s") {
            (p.to_string(), s.to_string())
        } else {
            (self.comment_format.clone(), String::new())
        };
        let p_trim = prefix.trim();
        let s_trim = suffix.trim();

        let all_commented = target_lines
            .iter()
            .copied()
            .filter(|&l| !self.lines[l].trim().is_empty())
            .all(|l| {
                let t = self.lines[l].trim();
                t.starts_with(p_trim) && (s_trim.is_empty() || t.ends_with(s_trim))
            });

        for l in target_lines {
            if self.lines[l].trim().is_empty() {
                continue;
            }
            if all_commented {
                let indent_len = self.lines[l].len() - self.lines[l].trim_start().len();
                let mut body = self.lines[l][indent_len..].to_string();
                if let Some(rest) = body.strip_prefix(&prefix) {
                    body = rest.to_string();
                } else if let Some(rest) = body.strip_prefix(p_trim) {
                    body = rest.trim_start_matches(' ').to_string();
                }
                if !suffix.is_empty() {
                    let trimmed_end = body.trim_end();
                    if let Some(rest) = trimmed_end.strip_suffix(&suffix) {
                        body = rest.to_string();
                    } else if let Some(rest) = trimmed_end.strip_suffix(s_trim) {
                        body = rest.trim_end_matches(' ').to_string();
                    }
                }
                let indent = self.lines[l][..indent_len].to_string();
                self.lines[l] = format!("{indent}{body}");
            } else {
                let indent_len = self.lines[l].len() - self.lines[l].trim_start().len();
                let indent = self.lines[l][..indent_len].to_string();
                let body = self.lines[l][indent_len..].to_string();
                self.lines[l] = format!("{indent}{prefix}{body}{suffix}");
            }
        }

        self.cursor.col = clamp_char_boundary(&self.lines[self.cursor.line], self.cursor.col);
        if let Some(a) = &mut self.anchor {
            a.col = clamp_char_boundary(&self.lines[a.line], a.col);
        }
        for extra in &mut self.extra_cursors {
            extra.cursor.col =
                clamp_char_boundary(&self.lines[extra.cursor.line], extra.cursor.col);
            if let Some(a) = &mut extra.anchor {
                a.col = clamp_char_boundary(&self.lines[a.line], a.col);
            }
        }
        self.merge_overlapping_cursors();
        self.mark_dirty();
    }

    // ---- Movement helpers ----

    fn update_selection_before_move(&mut self, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
    }

    fn move_vertical(&mut self, delta: isize, extend: bool) {
        let char_col = self
            .preferred_char_col
            .unwrap_or_else(|| self.lines[self.cursor.line][..self.cursor.col].chars().count());
        self.update_selection_before_move(extend);

        let target_line = if self.folded_headings.is_empty() {
            (self.cursor.line as isize + delta)
                .clamp(0, self.lines.len().saturating_sub(1) as isize) as usize
        } else {
            let (hidden, _) = self.fold_layout();
            let step = delta.signum();
            let mut remaining = delta.unsigned_abs();
            let mut cur = self.cursor.line;
            while remaining > 0 {
                let mut candidate = cur as isize + step;
                let mut found = None;
                while candidate >= 0 && (candidate as usize) < self.lines.len() {
                    if !hidden[candidate as usize] {
                        found = Some(candidate as usize);
                        break;
                    }
                    candidate += step;
                }
                if let Some(next_vis) = found {
                    cur = next_vis;
                    remaining -= 1;
                } else {
                    break;
                }
            }
            cur
        };
        self.cursor.line = target_line;
        self.cursor.col = byte_offset_for_char_col(&self.lines[target_line], char_col);
        self.preferred_char_col = Some(char_col);
        self.last_edit_group = EditGroup::None;
    }

    fn move_left(&mut self, extend: bool) {
        if !extend && let Some((start, _)) = self.selection_range() {
            self.cursor = start;
            self.anchor = None;
            self.preferred_char_col = None;
            return;
        }
        self.update_selection_before_move(extend);
        if self.cursor.col > 0 {
            self.cursor.col = prev_grapheme_boundary(&self.lines[self.cursor.line], self.cursor.col);
        } else if self.cursor.line > 0 {
            let mut target = self.cursor.line - 1;
            if !self.folded_headings.is_empty() {
                let (hidden, _) = self.fold_layout();
                while target > 0 && hidden[target] {
                    target -= 1;
                }
                if hidden[target] {
                    self.preferred_char_col = None;
                    self.last_edit_group = EditGroup::None;
                    return;
                }
            }
            self.cursor.line = target;
            self.cursor.col = self.lines[self.cursor.line].len();
        }
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_right(&mut self, extend: bool) {
        if !extend && let Some((_, end)) = self.selection_range() {
            self.cursor = end;
            self.anchor = None;
            self.preferred_char_col = None;
            return;
        }
        self.update_selection_before_move(extend);
        let line_len = self.lines[self.cursor.line].len();
        if self.cursor.col < line_len {
            self.cursor.col = next_grapheme_boundary(&self.lines[self.cursor.line], self.cursor.col);
        } else if self.cursor.line + 1 < self.lines.len() {
            let mut target = self.cursor.line + 1;
            if !self.folded_headings.is_empty() {
                let (hidden, _) = self.fold_layout();
                while target < self.lines.len() && hidden[target] {
                    target += 1;
                }
                if target >= self.lines.len() {
                    self.preferred_char_col = None;
                    self.last_edit_group = EditGroup::None;
                    return;
                }
            }
            self.cursor.line = target;
            self.cursor.col = 0;
        }
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_word_left(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        self.cursor = self.word_left_cursor();
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_word_right(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        self.cursor = self.word_right_cursor();
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_line_start(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        self.cursor.col = 0;
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_line_end(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        self.cursor.col = self.lines[self.cursor.line].len();
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_buffer_start(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        self.cursor = Cursor { line: 0, col: 0 };
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn move_buffer_end(&mut self, extend: bool) {
        self.update_selection_before_move(extend);
        let last = self.lines.len().saturating_sub(1);
        self.cursor = Cursor {
            line: last,
            col: self.lines[last].len(),
        };
        self.preferred_char_col = None;
        self.last_edit_group = EditGroup::None;
    }

    fn word_left_cursor(&self) -> Cursor {
        word_left_from(&self.lines, self.cursor)
    }

    fn word_right_cursor(&self) -> Cursor {
        word_right_from(&self.lines, self.cursor)
    }
}

fn adjust_cursor_after_edit(p: Cursor, old_end: Cursor, new_end: Cursor) -> Cursor {
    if p <= old_end {
        new_end
    } else if p.line == old_end.line {
        Cursor {
            line: new_end.line,
            col: new_end.col + (p.col - old_end.col),
        }
    } else {
        Cursor {
            line: (p.line as isize + (new_end.line as isize - old_end.line as isize)).max(0)
                as usize,
            col: p.col,
        }
    }
}

fn word_left_from(lines: &[String], pos: Cursor) -> Cursor {
    if pos.col == 0 {
        if pos.line > 0 {
            let prev = pos.line - 1;
            return Cursor {
                line: prev,
                col: lines[prev].len(),
            };
        }
        return pos;
    }
    let prefix = &lines[pos.line][..pos.col];
    let chars: Vec<(usize, char)> = prefix.char_indices().collect();
    let mut i = chars.len();
    while i > 0 && chars[i - 1].1.is_whitespace() {
        i -= 1;
    }
    if i > 0 {
        let is_word = is_word_char(chars[i - 1].1);
        while i > 0 && !chars[i - 1].1.is_whitespace() && is_word_char(chars[i - 1].1) == is_word {
            i -= 1;
        }
    }
    let col = if i < chars.len() { chars[i].0 } else { 0 };
    Cursor {
        line: pos.line,
        col,
    }
}

fn word_right_from(lines: &[String], pos: Cursor) -> Cursor {
    let line = &lines[pos.line];
    if pos.col >= line.len() {
        if pos.line + 1 < lines.len() {
            return Cursor {
                line: pos.line + 1,
                col: 0,
            };
        }
        return pos;
    }
    let suffix = &line[pos.col..];
    let chars: Vec<(usize, char)> = suffix.char_indices().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].1.is_whitespace() {
        i += 1;
    }
    if i < chars.len() {
        let is_word = is_word_char(chars[i].1);
        while i < chars.len()
            && !chars[i].1.is_whitespace()
            && is_word_char(chars[i].1) == is_word
        {
            i += 1;
        }
    }
    let col = if i < chars.len() {
        pos.col + chars[i].0
    } else {
        line.len()
    };
    Cursor {
        line: pos.line,
        col,
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_bounds_at(line: &str, byte_col: usize) -> (usize, usize) {
    if line.is_empty() {
        return (0, 0);
    }
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let idx = chars
        .iter()
        .position(|&(b, _)| b >= byte_col)
        .unwrap_or(chars.len().saturating_sub(1));
    let target_word = is_word_char(chars[idx].1);
    let mut start = idx;
    while start > 0 && is_word_char(chars[start - 1].1) == target_word {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < chars.len() && is_word_char(chars[end].1) == target_word {
        end += 1;
    }
    let start_b = chars[start].0;
    let end_b = if end < chars.len() {
        chars[end].0
    } else {
        line.len()
    };
    (start_b, end_b)
}

pub fn clamp_char_boundary(s: &str, mut byte_idx: usize) -> usize {
    if byte_idx >= s.len() {
        return s.len();
    }
    while byte_idx > 0 && !s.is_char_boundary(byte_idx) {
        byte_idx -= 1;
    }
    byte_idx
}

pub fn byte_offset_for_char_col(s: &str, char_col: usize) -> usize {
    s.char_indices()
        .nth(char_col)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn prev_grapheme_boundary(s: &str, byte_idx: usize) -> usize {
    let prefix = &s[..clamp_char_boundary(s, byte_idx)];
    prefix
        .grapheme_indices(true)
        .next_back()
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

fn next_grapheme_boundary(s: &str, byte_idx: usize) -> usize {
    let start = clamp_char_boundary(s, byte_idx);
    let suffix = &s[start..];
    suffix
        .graphemes(true)
        .next()
        .map(|g| start + g.len())
        .unwrap_or(s.len())
}

/// Detect a Markdown ATX heading (`# `, `##  ...`, etc.), returning heading level 1..=6.
pub fn is_heading_line(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some(hashes);
        }
    }
    None
}

fn is_entry_rule_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("────")
}

fn is_banner_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("────") {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("# ") {
        return rest.trim_start().starts_with("────");
    }
    false
}

/// Inclusive end line of the subtree belonging to `heading_line` (level `level`),
/// stopping before the next non-fenced heading of level `<= level` (and its preceding `────` rule).
fn heading_subtree_end(
    lines: &[String],
    in_fence: &[bool],
    heading_line: usize,
    level: usize,
) -> usize {
    let mut end = lines.len().saturating_sub(1);
    for (i, line) in lines.iter().enumerate().skip(heading_line + 1) {
        if in_fence[i] {
            continue;
        }
        if let Some(next_lvl) = is_heading_line(line)
            && next_lvl <= level
        {
            let stop = if i > heading_line + 1
                && !in_fence[i - 1]
                && is_entry_rule_line(&lines[i - 1])
            {
                i - 1
            } else {
                i
            };
            end = stop.saturating_sub(1);
            break;
        }
    }
    end.max(heading_line)
}

/// Return line indices of the direct child headings under `heading_line` (shallowest level > `level`).
fn direct_child_headings(
    lines: &[String],
    in_fence: &[bool],
    heading_line: usize,
    level: usize,
) -> Vec<usize> {
    let end = heading_subtree_end(lines, in_fence, heading_line, level);
    let mut subheadings: Vec<(usize, usize)> = Vec::new();
    for i in (heading_line + 1)..=end {
        if !in_fence[i]
            && let Some(lvl) = is_heading_line(&lines[i])
            && lvl > level
        {
            subheadings.push((i, lvl));
        }
    }
    let Some(min_lvl) = subheadings.iter().map(|&(_, lvl)| lvl).min() else {
        return Vec::new();
    };
    subheadings
        .into_iter()
        .filter_map(|(i, lvl)| if lvl == min_lvl { Some(i) } else { None })
        .collect()
}

/// Extract the first Markdown image `![alt](target)` on `line` outside inline backticks,
/// returning `(alt, path)`. Supports `<path with spaces>` and optional `"title"`.
pub fn parse_markdown_image(line: &str) -> Option<(String, String)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Skip inline code spans `` `...` ``
        if bytes[i] == b'`' {
            if let Some(rel) = line[i + 1..].find('`') {
                i = i + 1 + rel + 1;
                continue;
            } else {
                break;
            }
        }
        if bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            if let Some(close_br) = line[i + 2..].find(']') {
                let alt = &line[i + 2..i + 2 + close_br];
                let after_br = i + 2 + close_br + 1;
                if after_br < bytes.len()
                    && bytes[after_br] == b'('
                    && let Some(close_paren) = line[after_br + 1..].find(')')
                {
                    let inner = line[after_br + 1..after_br + 1 + close_paren].trim();
                    let target = if let Some(rest) = inner.strip_prefix('<') {
                        rest.split('>').next().unwrap_or("").trim()
                    } else {
                        inner.split_whitespace().next().unwrap_or("")
                    };
                    if !target.is_empty() {
                        return Some((alt.to_string(), target.to_string()));
                    }
                }
            }
        }
        i += line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

/// Find the inclusive `(start, end)` line range of the entry / heading block containing `cur_line`.
fn enclosing_block_range(lines: &[String], cur_line: usize) -> (usize, usize) {
    if lines.is_empty() {
        return (0, 0);
    }
    let in_fence = crate::syntax::fenced_line_mask(lines);
    let cur = cur_line.min(lines.len() - 1);

    // Search upward from `cur` for a heading or entry rule (ignoring fenced code lines).
    let mut heading_idx: Option<(usize, usize)> = None;
    for i in (0..=cur).rev() {
        if in_fence[i] {
            continue;
        }
        if let Some(lvl) = is_heading_line(&lines[i]) {
            heading_idx = Some((i, lvl));
            break;
        }
        if i < cur && is_entry_rule_line(&lines[i]) {
            // Cursor is directly on or right below a rule with a heading below it?
            break;
        }
    }

    // If cursor is on an entry rule line (`────`) immediately above a heading, treat that heading as ours.
    if heading_idx.is_none()
        && !in_fence[cur]
        && is_entry_rule_line(&lines[cur])
        && cur + 1 < lines.len()
        && !in_fence[cur + 1]
        && let Some(lvl) = is_heading_line(&lines[cur + 1])
    {
        heading_idx = Some((cur + 1, lvl));
    }

    let (start, level) = if let Some((h_idx, lvl)) = heading_idx {
        // Include an immediately preceding entry rule (`────`) as part of this entry block.
        let s = if h_idx > 0 && !in_fence[h_idx - 1] && is_entry_rule_line(&lines[h_idx - 1]) {
            h_idx - 1
        } else {
            h_idx
        };
        (s, Some(lvl))
    } else {
        // Above the first heading: narrow up to the first entry rule or heading below.
        let mut end = lines.len() - 1;
        for (i, line) in lines.iter().enumerate().skip(cur + 1) {
            if !in_fence[i] && (is_entry_rule_line(line) || is_heading_line(line).is_some()) {
                end = i.saturating_sub(1);
                break;
            }
        }
        return (0, end.max(cur));
    };

    // Search downward for the next entry rule or next heading of same/higher level.
    let scan_from = heading_idx.map(|(h, _)| h + 1).unwrap_or(cur + 1);
    let mut end = lines.len() - 1;
    for (i, line) in lines.iter().enumerate().skip(scan_from) {
        if in_fence[i] {
            continue;
        }
        if is_entry_rule_line(line) {
            end = i.saturating_sub(1);
            break;
        }
        if let Some(next_lvl) = is_heading_line(line)
            && level.is_none_or(|cur_lvl| next_lvl <= cur_lvl)
        {
            end = i.saturating_sub(1);
            break;
        }
    }

    (start, end.max(start))
}

fn short_regex_error(raw: &str) -> String {
    let first = raw
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("invalid regex")
        .trim();
    if first.chars().count() > 42 {
        let mut s: String = first.chars().take(41).collect();
        s.push('…');
        s
    } else {
        first.to_string()
    }
}

fn expand_regex_replacement(template: &str, caps: &fancy_regex::Captures<'_>) -> String {
    let bytes = template.as_bytes();
    let mut out = String::with_capacity(template.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                    continue;
                }
                b'\\' => {
                    out.push('\\');
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'$' {
                out.push('$');
                i += 2;
                continue;
            }
            if next == b'&' {
                if let Some(m) = caps.get(0) {
                    out.push_str(m.as_str());
                }
                i += 2;
                continue;
            }
            if next == b'{'
                && let Some(rel_close) = template[i + 2..].find('}')
            {
                let key = &template[i + 2..i + 2 + rel_close];
                if let Ok(idx) = key.parse::<usize>() {
                    if let Some(m) = caps.get(idx) {
                        out.push_str(m.as_str());
                    }
                    i = i + 2 + rel_close + 1;
                    continue;
                } else if !key.is_empty()
                    && key
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    if let Some(m) = caps.name(key) {
                        out.push_str(m.as_str());
                    }
                    i = i + 2 + rel_close + 1;
                    continue;
                }
            }
            if next.is_ascii_digit() {
                let mut end_d = i + 1;
                while end_d < bytes.len() && bytes[end_d].is_ascii_digit() {
                    end_d += 1;
                }
                if let Ok(idx) = template[i + 1..end_d].parse::<usize>() {
                    if let Some(m) = caps.get(idx) {
                        out.push_str(m.as_str());
                    }
                    i = end_d;
                    continue;
                }
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_editor(lines: &[&str]) -> Editor {
        Editor::new(
            lines.iter().map(|s| (*s).to_string()).collect(),
            0,
            4,
            "<!-- %s -->".to_string(),
        )
    }

    #[test]
    fn emacs_mark_move_and_enter_copies_to_kill_ring_and_clipboard() {
        let mut ed = mk_editor(&["hello world", "second line"]);
        ed.perform_action(&Action::ToggleMark, 20);
        assert!(ed.mark_mode);

        ed.perform_action(&Action::WordRight, 20);
        assert_eq!(ed.selected_text().as_deref(), Some("hello"));

        let eff = ed.perform_action(&Action::InsertNewline, 20);
        assert_eq!(eff, ActionEffect::CopyToClipboard("hello".to_string()));
        assert!(!ed.mark_mode);
        assert_eq!(ed.last_kill(), Some("hello"));
        // Buffer itself should not have had a newline inserted!
        assert_eq!(ed.lines, vec!["hello world", "second line"]);
    }

    #[test]
    fn consecutive_ctrl_k_appends_to_kill_ring_and_yanks() {
        let mut ed = mk_editor(&["alpha", "beta", "gamma"]);
        ed.perform_action(&Action::KillLine, 20); // kills "alpha"
        ed.perform_action(&Action::KillLine, 20); // kills "\n"
        ed.perform_action(&Action::KillLine, 20); // kills "beta"
        assert_eq!(ed.last_kill(), Some("alpha\nbeta"));

        ed.perform_action(&Action::EndOfBuffer, 20);
        ed.insert_str("\n");
        ed.perform_action(&Action::Yank, 20);
        assert!(ed.lines.join("\n").ends_with("alpha\nbeta"));
    }

    #[test]
    fn move_lines_duplicate_comment_and_undo_redo() {
        let mut ed = mk_editor(&["one", "two", "three"]);
        ed.set_cursor(1, 0, false);

        ed.perform_action(&Action::MoveLinesUp, 20);
        assert_eq!(ed.lines, vec!["two", "one", "three"]);
        assert_eq!(ed.cursor.line, 0);

        ed.perform_action(&Action::DuplicateLine, 20);
        assert_eq!(ed.lines, vec!["two", "two", "one", "three"]);
        assert_eq!(ed.cursor.line, 1);

        ed.perform_action(&Action::ToggleComment, 20);
        assert_eq!(ed.lines[1], "<!-- two -->");

        ed.perform_action(&Action::ToggleComment, 20);
        assert_eq!(ed.lines[1], "two");

        ed.perform_action(&Action::Undo, 20);
        assert_eq!(ed.lines[1], "<!-- two -->");

        ed.perform_action(&Action::Redo, 20);
        assert_eq!(ed.lines[1], "two");
    }

    #[test]
    fn composable_select_to_end_and_cut_chain() {
        let mut ed = mk_editor(&["abcdef"]);
        ed.set_cursor(0, 2, false);
        let effs = ed.perform_chain(&[Action::SelectToEndOfLine, Action::Cut], 20);
        assert_eq!(ed.lines, vec!["ab"]);
        assert_eq!(effs, vec![ActionEffect::CopyToClipboard("cdef".to_string())]);
    }

    #[test]
    fn heading_navigation_cycles_forward_and_backward_with_wrap() {
        let mut ed = mk_editor(&[
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Mon 2026-12-07 20:00",
            "",
            "Latest thought",
            "────────────────────────",
            "##  Sun 2026-12-06 18:00",
            "",
            "Older thought",
            "────────────────────────",
            "##  Sat 2026-12-05 09:00",
            "",
            "Oldest thought",
        ]);
        // Start in body of latest entry (line 6)
        ed.set_cursor(6, 0, false);

        // Next -> second heading (line 8)
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 8);

        // Next -> third heading (line 12)
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 12);

        // Next at end -> wraps cleanly to first heading (line 4)
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 4);

        // Prev from first heading -> wraps to last heading (line 12)
        ed.perform_action(&Action::PrevHeading, 20);
        assert_eq!(ed.cursor.line, 12);

        // Prev -> second heading (line 8)
        ed.perform_action(&Action::PrevHeading, 20);
        assert_eq!(ed.cursor.line, 8);
    }

    #[test]
    fn narrow_to_entry_and_region_preserves_full_lines_on_edit_and_widen() {
        let mut ed = mk_editor(&[
            "banner",
            "",
            "",
            "────────────────────────",
            "##  Mon 2026-12-07 20:00",
            "",
            "Latest thought",
            "────────────────────────",
            "##  Sun 2026-12-06 18:00",
            "",
            "Older thought",
        ]);
        ed.set_cursor(6, 0, false);

        // Narrow without selection isolates just the first entry (lines 3..=6)
        ed.perform_action(&Action::ToggleNarrow, 20);
        assert!(ed.is_narrowed());
        assert_eq!(ed.narrow_line_offset(), 3);
        assert_eq!(
            ed.lines,
            vec![
                "────────────────────────",
                "##  Mon 2026-12-07 20:00",
                "",
                "Latest thought"
            ]
        );
        assert_eq!(ed.cursor.line, 3);

        // Edit inside narrowed view
        ed.insert_str("Edited: ");
        assert_eq!(ed.lines[3], "Edited: Latest thought");

        // full_lines() must contain hidden banner AND older entry intact!
        let full = ed.full_lines();
        assert_eq!(full[0], "banner");
        assert_eq!(full[6], "Edited: Latest thought");
        assert_eq!(full[10], "Older thought");

        // Widen restores full buffer and preserves edited line & cursor
        ed.perform_action(&Action::ToggleNarrow, 20);
        assert!(!ed.is_narrowed());
        assert_eq!(ed.lines.len(), 11);
        assert_eq!(ed.cursor.line, 6);
        assert_eq!(ed.lines[6], "Edited: Latest thought");
        assert_eq!(ed.lines[10], "Older thought");

        // Narrow to explicit selection (lines 8..=10)
        ed.set_cursor(8, 0, false);
        ed.set_cursor(10, 5, true);
        ed.perform_action(&Action::Narrow, 20);
        assert!(ed.is_narrowed());
        assert_eq!(ed.narrow_line_offset(), 8);
        assert_eq!(ed.lines, vec!["##  Sun 2026-12-06 18:00", "", "Older thought"]);
        ed.perform_action(&Action::Widen, 20);
        assert!(!ed.is_narrowed());
        assert_eq!(ed.lines.len(), 11);
    }

    #[test]
    fn prepend_entry_and_insert_timestamp_block_work_and_undo_cleanly() {
        let mut ed = mk_editor(&[
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Mon 2026-12-07 20:00",
            "",
            "First note",
        ]);
        ed.set_cursor(6, 5, false);

        // Prepend fresh entry under banner (line 3..=6, cursor lands on line 6)
        ed.prepend_timestamped_entry("────────────────────────", "##  Mon 2026-12-07 22:10");
        assert_eq!(ed.lines[3], "────────────────────────");
        assert_eq!(ed.lines[4], "##  Mon 2026-12-07 22:10");
        assert_eq!(ed.cursor, Cursor { line: 6, col: 0 });
        assert_eq!(ed.lines[7], "────────────────────────");
        assert_eq!(ed.lines[10], "First note");

        // Undo removes the prepended entry cleanly
        ed.perform_action(&Action::Undo, 20);
        assert_eq!(ed.lines.len(), 7);
        assert_eq!(ed.lines[6], "First note");

        // Insert timestamped block at cursor (line 6 is non-empty -> inserts below)
        ed.set_cursor(6, 10, false);
        ed.insert_timestamped_block("────────────────────────", "##  Mon 2026-12-07 22:15");
        assert!(ed.lines.iter().any(|l| l == "##  Mon 2026-12-07 22:15"));
        assert_eq!(ed.lines[ed.cursor.line], "");
        assert_eq!(ed.cursor.col, 0);
    }

    #[test]
    fn multi_cursor_mark_next_prev_all_typing_and_undo() {
        let mut ed = mk_editor(&[
            "foo and foo",
            "bar foo baz",
            "qux foo",
        ]);
        ed.set_cursor(0, 1, false); // inside first "foo"

        // 1st press selects word under cursor
        ed.perform_action(&Action::AddCursorNextMatch, 20);
        assert_eq!(ed.cursor_count(), 1);
        assert_eq!(ed.selected_text().as_deref(), Some("foo"));

        // 2nd & 3rd presses add next two occurrences (same line, then next line)
        ed.perform_action(&Action::AddCursorNextMatch, 20);
        assert_eq!(ed.cursor_count(), 2);
        ed.perform_action(&Action::AddCursorNextMatch, 20);
        assert_eq!(ed.cursor_count(), 3);

        // Replace all 3 selected occurrences simultaneously (including 2 on line 0!)
        ed.insert_str("FOOBAR");
        assert_eq!(ed.lines[0], "FOOBAR and FOOBAR");
        assert_eq!(ed.lines[1], "bar FOOBAR baz");
        assert_eq!(ed.lines[2], "qux foo");
        assert_eq!(ed.cursor_count(), 3);

        // Undo restores text AND all 3 cursors
        ed.perform_action(&Action::Undo, 20);
        assert_eq!(ed.lines[0], "foo and foo");
        assert_eq!(ed.lines[1], "bar foo baz");
        assert_eq!(ed.cursor_count(), 3);

        // Escape collapses back to single cursor
        ed.perform_action(&Action::Escape, 20);
        assert_eq!(ed.cursor_count(), 1);
        assert!(!ed.has_extra_cursors());

        // Mark all occurrences across the buffer
        ed.set_cursor(0, 0, false);
        ed.perform_action(&Action::AddCursorAllMatches, 20);
        assert_eq!(ed.cursor_count(), 4);
        ed.insert_str("x");
        assert_eq!(ed.lines, vec!["x and x", "bar x baz", "qux x"]);

        // AddCursorPrevMatch works backwards and wraps around
        let mut ed2 = mk_editor(&["aa", "bb", "aa", "cc", "aa"]);
        ed2.set_cursor(2, 1, false);
        ed2.perform_action(&Action::AddCursorPrevMatch, 20); // selects line 2 "aa"
        ed2.perform_action(&Action::AddCursorPrevMatch, 20); // adds line 0 "aa"
        ed2.perform_action(&Action::AddCursorPrevMatch, 20); // wraps to line 4 "aa"
        assert_eq!(ed2.cursor_count(), 3);
        ed2.insert_str("ZZ");
        assert_eq!(ed2.lines, vec!["ZZ", "bb", "ZZ", "cc", "ZZ"]);
    }

    #[test]
    fn multi_cursor_edit_lines_above_below_and_alt_click() {
        let mut ed = mk_editor(&["alpha", "", "gamma", "delta"]);

        // Add cursor below across an empty line preserves preferred column
        ed.set_cursor(0, 5, false);
        ed.perform_action(&Action::AddCursorBelow, 20);
        ed.perform_action(&Action::AddCursorBelow, 20);
        assert_eq!(ed.cursor_count(), 3);
        ed.insert_str("!");
        assert_eq!(ed.lines, vec!["alpha!", "!", "gamma!", "delta"]);

        // Add cursor above from bottom line (col 5 lands between "gamma" and "!")
        ed.clear_extra_cursors();
        ed.set_cursor(3, 5, false);
        ed.perform_action(&Action::AddCursorAbove, 20);
        assert_eq!(ed.cursor_count(), 2);
        ed.insert_str("?");
        assert_eq!(ed.lines[2], "gamma?!");
        assert_eq!(ed.lines[3], "delta?");

        // mc/edit-lines: select lines 0..=3, place cursor at end of each
        ed.clear_extra_cursors();
        ed.set_cursor(0, 0, false);
        ed.set_cursor(3, 2, true);
        ed.perform_action(&Action::AddCursorsToLines, 20);
        assert_eq!(ed.cursor_count(), 4);
        ed.insert_str(";");
        assert_eq!(ed.lines, vec!["alpha!;", "!;", "gamma?!;", "delta?;"]);

        // Alt+Click toggle adds and removes cursors cleanly
        ed.clear_extra_cursors();
        ed.set_cursor(0, 0, false);
        ed.toggle_cursor_at(2, 0);
        assert_eq!(ed.cursor_count(), 2);
        ed.toggle_cursor_at(2, 0);
        assert_eq!(ed.cursor_count(), 1);
        // Toggling off primary promotes an extra cursor
        ed.toggle_cursor_at(3, 0);
        ed.toggle_cursor_at(0, 0);
        assert_eq!(ed.cursor_count(), 1);
        assert_eq!(ed.cursor, Cursor { line: 3, col: 0 });
    }

    #[test]
    fn multi_cursor_newlines_copy_paste_deletes_and_mx_commands() {
        let mut ed = mk_editor(&["one", "two", "three"]);
        ed.set_cursor(0, 0, false);
        ed.add_cursor_below();
        ed.add_cursor_below();
        assert_eq!(ed.cursor_count(), 3);

        // Select words across all 3 cursors and copy -> joins with '\n'
        ed.perform_action(&Action::SelectWordRight, 20);
        let eff = ed.perform_action(&Action::Copy, 20);
        assert_eq!(
            eff,
            ActionEffect::CopyToClipboard("one\ntwo\nthree".to_string())
        );

        // Move to end of each line and paste 3 lines -> 1-to-1 per cursor!
        ed.perform_action(&Action::EndOfLine, 20);
        ed.insert_str("=");
        ed.paste_str("1\n2\n3");
        assert_eq!(ed.lines, vec!["one=1", "two=2", "three=3"]);

        // Backspace & InsertNewline at every cursor (newline must NOT split across cursors!)
        ed.perform_action(&Action::Backspace, 20);
        assert_eq!(ed.lines, vec!["one=", "two=", "three="]);
        ed.perform_action(&Action::InsertNewline, 20);
        assert_eq!(ed.lines, vec!["one=", "", "two=", "", "three=", ""]);

        // Moving all cursors to buffer start coalesces them into 1 cursor
        ed.perform_action(&Action::StartOfBuffer, 20);
        assert_eq!(ed.cursor_count(), 1);

        // M-x commands work cleanly
        let mut ed2 = mk_editor(&["cat", "dog", "cat"]);
        ed2.set_cursor(0, 1, false);
        ed2.command_input = "mc-all".to_string();
        ed2.execute_command();
        assert_eq!(ed2.cursor_count(), 2);
        ed2.command_input = "mc-clear".to_string();
        ed2.execute_command();
        assert_eq!(ed2.cursor_count(), 1);
    }

    #[test]
    fn heading_nav_and_narrowing_ignore_hash_comments_inside_code_fences() {
        let mut ed = mk_editor(&[
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Tue 2026-12-08 12:53",
            "",
            "```bash",
            "# not a markdown heading!",
            "echo hi",
            "```",
            "after code",
            "────────────────────────",
            "##  Mon 2026-12-07 20:00",
            "",
            "Older note",
        ]);

        // Start in entry 1 body: NextHeading must skip `# not a markdown heading!` inside ```bash
        ed.set_cursor(6, 0, false);
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 12);
        // Wrapping around skips line 0 banner and lands on entry 1 heading (line 4)
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 4);

        // Narrowing inside entry 1 (even on line 10 below the bash `# comment`) keeps the whole entry (3..=10)
        ed.set_cursor(10, 0, false);
        ed.perform_action(&Action::ToggleNarrow, 20);
        assert!(ed.is_narrowed());
        assert_eq!(ed.narrow_line_offset(), 3);
        assert_eq!(ed.lines.len(), 8); // lines 3..=10 intact
        assert_eq!(ed.lines[0], "────────────────────────");
        assert_eq!(ed.lines[7], "after code");
    }

    #[test]
    fn org_style_local_and_global_folding_cycles_and_navigation() {
        let mut ed = mk_editor(&[
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Tue 2026-12-08 13:00",
            "",
            "Top body",
            "### Subtopic A",
            "Sub A body",
            "### Subtopic B",
            "Sub B body",
            "────────────────────────",
            "##  Mon 2026-12-07 20:00",
            "",
            "Older leaf body",
        ]);

        // 1. Local Org-cycle via Tab on heading with subheadings (line 4):
        //    Expanded -> FOLDED -> CHILDREN -> SUBTREE (expanded)
        ed.set_cursor(4, 0, false);
        ed.perform_action(&Action::Indent, 20); // Tab on heading -> FOLDED
        let (hidden, counts) = ed.fold_layout();
        assert!(!hidden[4]);
        assert!(hidden[5..=10].iter().all(|&h| h));
        assert!(!hidden[11]); // rule above next date stamp stays visible!
        assert!(!hidden[12]); // next date stamp stays visible!
        assert_eq!(counts.get(&4), Some(&6));

        // Pressing Down from folded line 4 skips hidden lines 5..=10 and lands on line 11
        ed.perform_action(&Action::CursorDown, 20);
        assert_eq!(ed.cursor.line, 11);
        ed.perform_action(&Action::CursorUp, 20);
        assert_eq!(ed.cursor.line, 4);

        // 2nd Tab on line 4 -> CHILDREN (body hidden, ### Subtopic A & B visible and folded!)
        ed.perform_action(&Action::Indent, 20);
        let (hidden, counts) = ed.fold_layout();
        assert!(!hidden[4]);
        assert!(hidden[5] && hidden[6]); // direct body under ## hidden
        assert!(!hidden[7]); // ### Subtopic A visible
        assert!(hidden[8]); // Sub A body hidden
        assert!(!hidden[9]); // ### Subtopic B visible
        assert!(hidden[10]); // Sub B body hidden
        assert_eq!(counts.get(&7), Some(&1));
        assert_eq!(counts.get(&9), Some(&1));

        // 3rd Tab on line 4 -> SUBTREE (everything under line 4 expanded!)
        ed.perform_action(&Action::Indent, 20);
        assert!(!ed.has_folds());
        let (hidden, _) = ed.fold_layout();
        assert!(hidden.iter().all(|&h| !h));

        // 2. Global Org-cycle via Shift-Tab: OVERVIEW -> CONTENTS -> SHOW ALL
        ed.set_cursor(6, 0, false); // unindented body line -> Shift-Tab triggers global cycle
        ed.perform_action(&Action::Outdent, 20); // OVERVIEW
        let (hidden, _) = ed.fold_layout();
        assert!(!hidden[4]);
        assert!(hidden[5..=10].iter().all(|&h| h));
        assert!(!hidden[12]);
        assert!(hidden[13] && hidden[14]);
        // Cursor was clamped out of hidden line 6 to visible heading line 4
        assert_eq!(ed.cursor.line, 4);

        // Alt-n in OVERVIEW cycles visible date stamps without unfolding them!
        ed.perform_action(&Action::NextHeading, 20);
        assert_eq!(ed.cursor.line, 12);
        assert!(ed.has_folds());

        // 2nd Shift-Tab -> CONTENTS (all ## and ### headings visible, all bodies folded)
        ed.perform_action(&Action::Outdent, 20);
        let (hidden, _) = ed.fold_layout();
        assert!(!hidden[4] && !hidden[7] && !hidden[9] && !hidden[12]);
        assert!(hidden[6] && hidden[8] && hidden[10] && hidden[14]);

        // Find matching inside hidden body auto-unfolds it!
        ed.find_query = "Sub B body".to_string();
        ed.recompute_find_matches(true);
        assert_eq!(ed.cursor.line, 10);
        let (hidden, _) = ed.fold_layout();
        assert!(!hidden[10]);

        // 3. Prepending a new entry shifts existing folds down cleanly
        ed.fold_overview();
        ed.prepend_timestamped_entry("────────────────────────", "##  Tue 2026-12-08 14:00");
        assert_eq!(ed.cursor.line, 6);
        let (hidden, _) = ed.fold_layout();
        assert!(!hidden[6]); // new entry body is open
        assert!(!hidden[8]); // shifted Tue 13:00 heading visible
        assert!(hidden[9]); // shifted Tue 13:00 body still folded!

        // 4. Unfold all + raw mode (fold_enabled = false) preserves normal Tab indent
        ed.unfold_all();
        assert!(!ed.has_folds());
        ed.fold_enabled = false;
        ed.set_cursor(8, 0, false);
        ed.perform_action(&Action::Indent, 20);
        assert!(!ed.has_folds());
        assert!(ed.lines[8].starts_with("    "));
    }

    #[test]
    fn inline_image_parsing_and_three_step_cycle_work_cleanly() {
        assert_eq!(
            parse_markdown_image("![](assets/2026-12-08-132900.png)"),
            Some(("".to_string(), "assets/2026-12-08-132900.png".to_string()))
        );
        assert_eq!(
            parse_markdown_image("![arch](<assets/my diagram.png>)"),
            Some(("arch".to_string(), "assets/my diagram.png".to_string()))
        );
        // Must ignore images inside inline backticks
        assert_eq!(parse_markdown_image("Use `![](assets/x.png)` syntax"), None);

        let mut ed = mk_editor(&[
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Tue 2026-12-08 13:30",
            "",
            "![](assets/one.png)",
            "Some text",
            "![two](assets/two.png)",
        ]);

        // Start on image 1 (line 6): Tab cycles this -> all -> text only!
        ed.set_cursor(6, 0, false);
        assert_eq!(ed.image_preview_badge(), None);

        // 1st Tab: show THIS image only
        ed.perform_action(&Action::Indent, 20);
        assert!(ed.is_image_shown_on_line(6));
        assert!(!ed.is_image_shown_on_line(8));
        assert_eq!(ed.image_preview_badge().as_deref(), Some("[1 IMG]"));

        // 2nd Tab: show ALL images
        ed.perform_action(&Action::Indent, 20);
        assert!(ed.is_image_shown_on_line(6));
        assert!(ed.is_image_shown_on_line(8));
        assert_eq!(ed.image_preview_badge().as_deref(), Some("[ALL IMGS]"));

        // 3rd Tab: back to text only
        ed.perform_action(&Action::Indent, 20);
        assert!(!ed.is_image_shown_on_line(6));
        assert!(!ed.is_image_shown_on_line(8));
        assert_eq!(ed.image_preview_badge(), None);

        // ToggleImages (Alt-i) from a non-image line toggles ALL <-> OFF
        ed.set_cursor(7, 0, false);
        ed.perform_action(&Action::ToggleImages, 20);
        assert_eq!(ed.image_preview_badge().as_deref(), Some("[ALL IMGS]"));
        ed.perform_action(&Action::ToggleImages, 20);
        assert_eq!(ed.image_preview_badge(), None);

        // Prepending a new entry shifts shown image line indices cleanly
        ed.set_cursor(6, 0, false);
        ed.perform_action(&Action::ToggleImages, 20);
        assert!(ed.is_image_shown_on_line(6));
        ed.prepend_timestamped_entry("────────────────────────", "##  Tue 2026-12-08 14:00");
        assert!(!ed.is_image_shown_on_line(6));
        assert!(ed.is_image_shown_on_line(10));
    }

    #[test]
    fn regex_first_search_replace_capture_groups_undo_and_goto_line_col() {
        let mut ed = mk_editor(&[
            "item-12: apple",
            "item-34: banana",
            "item-56: cherry",
        ]);

        // Regex-first search by default
        assert!(ed.find_regex);
        ed.find_query = r"item-(\d+): (\w+)".to_string();
        ed.recompute_find_matches(true);
        assert_eq!(ed.find_matches.len(), 3);
        assert_eq!(ed.find_error, None);

        // Single replace with capture group swap (`$2 (#$1)`)
        ed.replace_query = "$2 (#$1)".to_string();
        assert!(ed.replace_current_match());
        assert_eq!(ed.lines[0], "apple (#12)");
        assert_eq!(ed.find_matches.len(), 2);

        // Replace remaining matches in one atomic undoable step
        let n = ed.replace_all_matches();
        assert_eq!(n, 2);
        assert_eq!(ed.lines[1], "banana (#34)");
        assert_eq!(ed.lines[2], "cherry (#56)");

        // Single undo restores both lines replaced by replace_all
        ed.undo();
        assert_eq!(ed.lines[1], "item-34: banana");
        assert_eq!(ed.lines[2], "item-56: cherry");

        // Invalid partial regex reports inline error cleanly without panicking
        ed.find_query = "(unclosed".to_string();
        ed.recompute_find_matches(false);
        assert!(ed.find_error.is_some());
        assert!(ed.find_matches.is_empty());

        // Switching to literal mode matches `(unclosed` safely
        ed.lines[0] = "literal (unclosed here".to_string();
        ed.find_regex = false;
        ed.recompute_find_matches(true);
        assert!(ed.find_error.is_none());
        assert_eq!(ed.find_matches.len(), 1);

        // Go-to line and optional line:col
        assert!(ed.goto_line_spec("2:6"));
        assert_eq!(ed.cursor, Cursor { line: 1, col: 5 });
        assert!(ed.goto_line_spec("3"));
        assert_eq!(ed.cursor, Cursor { line: 2, col: 0 });
    }

    #[test]
    fn view_state_persists_folds_and_images_across_prepended_entry_and_skips_narrow_and_secrets() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let store_path = std::env::temp_dir().join(format!("agdelt_vs_{nanos}.toml"));
        let note_path = std::env::temp_dir().join(format!("agdelt_vs_note_{nanos}.md"));
        let secret_path = std::env::temp_dir().join(format!("agdelt_vs_sec_{nanos}.md.enc"));

        let mut ed = mk_editor(&[
            "# Banner",
            "",
            "##  Tue 2026-12-08 10:00",
            "entry one body",
            "![shot](assets/shot1.png)",
            "",
            "##  Mon 2026-12-07 09:00",
            "entry two body",
            "![other](assets/shot2.png)",
        ]);

        // Fold the second heading and show only shot1.png
        ed.set_cursor(6, 0, false);
        ed.fold_cycle();
        assert_eq!(ed.folded_count(), 1);
        ed.set_cursor(4, 0, false);
        ed.cycle_images();
        assert!(ed.is_image_shown_on_line(4));
        assert!(!ed.is_image_shown_on_line(8));

        let saved = ed.capture_view_state();
        let mut store = crate::history::ViewStateStore::load(store_path.clone());
        store.update(&note_path, saved.clone());
        // Secret notes must never be persisted into plaintext view_state.toml
        store.update(&secret_path, saved);

        let reloaded = crate::history::ViewStateStore::load(store_path.clone());
        assert!(reloaded.get(&secret_path).is_none());
        let restored = reloaded.get(&note_path).expect("restored view state");

        // Simulate next session where a brand-new 4-line timestamped entry was prepended at top
        let mut ed2 = mk_editor(&[
            "# Banner",
            "",
            "────────────────────────",
            "##  Wed 2026-12-09 07:00",
            "",
            "",
            "##  Tue 2026-12-08 10:00",
            "entry one body",
            "![shot](assets/shot1.png)",
            "",
            "##  Mon 2026-12-07 09:00",
            "entry two body",
            "![other](assets/shot2.png)",
        ]);
        ed2.set_cursor(5, 0, false);
        ed2.apply_view_state(restored);

        // Old heading shifted from line 6 -> line 10, still folded!
        assert_eq!(ed2.folded_count(), 1);
        let (hidden, _) = ed2.fold_layout();
        assert!(!hidden[5], "new entry cursor line must remain visible");
        assert!(!hidden[10], "folded heading itself stays visible");
        assert!(hidden[11], "folded body line is hidden after shift");
        // Image shifted from line 4 -> line 8, still shown!
        assert!(ed2.is_image_shown_on_line(8));
        assert!(!ed2.is_image_shown_on_line(12));
        // Narrowing is never persisted
        assert!(!ed2.is_narrowed());

        let _ = std::fs::remove_file(&store_path);
    }

    #[test]
    fn format_md_table_and_org_tab_navigation_work_with_undo() {
        let mut ed = mk_editor(&[
            "# Notes",
            "| Name | Qty |",
            "|---|---:|",
            "| Apple | 3 |",
            "| Banana | 120 |",
        ]);
        ed.set_cursor(1, 2, false);
        ed.command_input = "format-md-table".to_string();
        ed.execute_command();

        assert_eq!(ed.lines[1], "| Name   | Qty |");
        assert_eq!(ed.lines[2], "| ------ | --: |");
        assert_eq!(ed.lines[3], "| Apple  |   3 |");
        assert_eq!(ed.lines[4], "| Banana | 120 |");

        // Tab from col 0 of header jumps to col 1 ("Qty")
        ed.set_cursor(1, 2, false);
        ed.perform_action(&Action::Indent, 20);
        assert_eq!(ed.cursor.line, 1);
        assert_eq!(&ed.lines[1][ed.cursor.col..ed.cursor.col + 3], "Qty");

        // Tab from last cell of header skips separator row and lands on "Apple"
        ed.perform_action(&Action::Indent, 20);
        assert_eq!(ed.cursor.line, 3);
        assert_eq!(&ed.lines[3][ed.cursor.col..ed.cursor.col + 5], "Apple");

        // Shift-Tab from "Apple" skips separator row back to "Qty"
        ed.perform_action(&Action::Outdent, 20);
        assert_eq!(ed.cursor.line, 1);
        assert_eq!(&ed.lines[1][ed.cursor.col..ed.cursor.col + 3], "Qty");

        // Tab from very last cell of last row appends a new aligned row!
        ed.set_cursor(4, 11, false);
        ed.perform_action(&Action::Indent, 20);
        assert_eq!(ed.lines.len(), 6);
        assert_eq!(ed.lines[5], "|        |     |");
        assert_eq!(ed.cursor.line, 5);
        assert_eq!(ed.cursor.col, 2);

        // Single undo removes the appended row cleanly
        ed.undo();
        assert_eq!(ed.lines.len(), 5);
    }
}
