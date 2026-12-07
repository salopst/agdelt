use crate::keymap::Action;
use std::borrow::Cow;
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
    OpenNote(String),
    NewEntry,
    InsertTimestamp,
}

#[derive(Debug, Clone)]
struct UndoState {
    lines: Vec<String>,
    cursor: Cursor,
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
    pub mark_mode: bool,
    pub preferred_char_col: Option<usize>,
    pub dirty: bool,
    pub revision: u64,

    pub mode: EditorMode,
    pub find_query: String,
    pub find_matches: Vec<(usize, usize, usize)>,
    pub find_current: Option<usize>,
    pub command_input: String,
    pub status_message: Option<String>,

    pub tab_width: usize,
    pub comment_format: String,

    narrow: Option<NarrowRange>,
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
            mark_mode: false,
            preferred_char_col: None,
            dirty: false,
            revision: 0,
            mode: EditorMode::Normal,
            find_query: String::new(),
            find_matches: Vec::new(),
            find_current: None,
            command_input: String::new(),
            status_message: None,
            tab_width: tab_width.max(1),
            comment_format,
            narrow: None,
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

    /// Jump forward (`dir > 0`) or backward (`dir < 0`) to the next/previous Markdown heading
    /// (including timestamped `##  ...` entries), wrapping around at buffer ends.
    pub fn jump_heading(&mut self, dir: isize) {
        let headings: Vec<usize> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| is_heading_line(l).map(|_| i))
            .collect();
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

    /// Prepend a fresh timestamped entry block at the top of the scratchpad (under the
    /// banner if present), widening first if narrowed, and move the cursor into its body.
    pub fn prepend_timestamped_entry(&mut self, entry_rule: &str, timestamp_line: &str) {
        if self.is_narrowed() {
            self.widen();
        }
        self.push_undo(EditGroup::None);
        self.clear_selection();

        let has_banner = self
            .lines
            .first()
            .is_some_and(|l| is_entry_rule_line(l));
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

        insert_at = insert_at.min(self.lines.len());
        self.lines.splice(insert_at..insert_at, block);
        self.cursor = Cursor {
            line: insert_at + body_offset,
            col: 0,
        };
        self.preferred_char_col = None;
        self.mark_dirty();
        self.set_status("Inserted timestamped block");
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
            Action::CursorUp => self.move_vertical(-1, self.mark_mode),
            Action::CursorDown => self.move_vertical(1, self.mark_mode),
            Action::CursorLeft => self.move_left(self.mark_mode),
            Action::CursorRight => self.move_right(self.mark_mode),
            Action::WordLeft => self.move_word_left(self.mark_mode),
            Action::WordRight => self.move_word_right(self.mark_mode),
            Action::StartOfLine => self.move_line_start(self.mark_mode),
            Action::EndOfLine => self.move_line_end(self.mark_mode),
            Action::StartOfBuffer => self.move_buffer_start(self.mark_mode),
            Action::EndOfBuffer => self.move_buffer_end(self.mark_mode),
            Action::PageUp => self.move_vertical(-(page_rows.max(1) as isize), self.mark_mode),
            Action::PageDown => self.move_vertical(page_rows.max(1) as isize, self.mark_mode),
            Action::NextHeading => self.jump_heading(1),
            Action::PrevHeading => self.jump_heading(-1),

            // Explicit selection
            Action::SelectUp => self.move_vertical(-1, true),
            Action::SelectDown => self.move_vertical(1, true),
            Action::SelectLeft => self.move_left(true),
            Action::SelectRight => self.move_right(true),
            Action::SelectWordLeft => self.move_word_left(true),
            Action::SelectWordRight => self.move_word_right(true),
            Action::SelectToStartOfLine => self.move_line_start(true),
            Action::SelectToEndOfLine => self.move_line_end(true),
            Action::SelectToStart => self.move_buffer_start(true),
            Action::SelectToEnd => self.move_buffer_end(true),
            Action::SelectAll => {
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
                    self.set_status("Mark cleared");
                } else {
                    self.mark_mode = true;
                    self.anchor = Some(self.cursor);
                    self.set_status("Mark set — move cursor, Enter to copy");
                }
            }

            // Editing
            Action::InsertNewline => {
                // Emacs mark-and-copy workflow: C-Space -> move -> Enter copies to kill-ring + clipboard!
                if self.mark_mode {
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
                if let Some(text) = self.selected_text() {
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
                if let Some(text) = self.selected_text() {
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
                if let Some(text) = self.selected_text() {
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
                    self.insert_str(&text);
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
                if let Some(sel) = self.selected_text()
                    && !sel.contains('\n')
                    && sel.len() <= 80
                {
                    self.find_query = sel;
                }
                self.recompute_find_matches(true);
            }
            Action::FindNext => self.jump_find(1),
            Action::FindPrevious => self.jump_find(-1),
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
                } else if self.mark_mode || self.anchor.is_some() {
                    self.clear_selection();
                    self.set_status("Cancelled");
                } else {
                    self.clear_status();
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
            let tail = self.lines[self.cursor.line].split_off(self.cursor.col);
            self.lines[self.cursor.line].push_str(parts[0]);
            let mut insert_idx = self.cursor.line + 1;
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

    pub fn recompute_find_matches(&mut self, jump_to_nearest: bool) {
        self.find_matches.clear();
        self.find_current = None;

        if self.find_query.is_empty() {
            return;
        }

        let needle = self.find_query.to_lowercase();
        for (line_idx, line) in self.lines.iter().enumerate() {
            let lower = line.to_lowercase();
            // Only map byte ranges directly when case-folding preserves byte length;
            // otherwise fall back to safe char-index scanning.
            if lower.len() == line.len() {
                let mut start = 0;
                while let Some(pos) = lower[start..].find(&needle) {
                    let match_start = start + pos;
                    let match_end = match_start + needle.len();
                    if line.is_char_boundary(match_start) && line.is_char_boundary(match_end) {
                        self.find_matches.push((line_idx, match_start, match_end));
                    }
                    start = match_start + needle.len().max(1);
                }
            } else {
                let line_chars: Vec<(usize, char)> = line.char_indices().collect();
                let needle_chars: Vec<char> = needle.chars().collect();
                if needle_chars.len() <= line_chars.len() {
                    let mut i = 0;
                    while i + needle_chars.len() <= line_chars.len() {
                        let matched = (0..needle_chars.len()).all(|j| {
                            line_chars[i + j]
                                .1
                                .to_lowercase()
                                .eq(needle_chars[j].to_lowercase())
                        });
                        if matched {
                            let b_start = line_chars[i].0;
                            let b_end = if i + needle_chars.len() < line_chars.len() {
                                line_chars[i + needle_chars.len()].0
                            } else {
                                line.len()
                            };
                            self.find_matches.push((line_idx, b_start, b_end));
                            i += needle_chars.len();
                        } else {
                            i += 1;
                        }
                    }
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
            "goto" | "line" => {
                if let Some(n) = arg.and_then(|s| s.parse::<usize>().ok()) {
                    let target = n.saturating_sub(1).min(self.lines.len().saturating_sub(1));
                    self.set_cursor(target, 0, false);
                    self.set_status(format!("Line {}", target + 1));
                } else {
                    self.set_status("Usage: goto <line>");
                }
                ActionEffect::None
            }
            _ => {
                if let Ok(n) = cmd.parse::<usize>() {
                    let target = n.saturating_sub(1).min(self.lines.len().saturating_sub(1));
                    self.set_cursor(target, 0, false);
                    self.set_status(format!("Line {}", target + 1));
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
            });
            self.lines = prev.lines;
            self.cursor = prev.cursor;
            self.clear_selection();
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
            });
            self.lines = next.lines;
            self.cursor = next.cursor;
            self.clear_selection();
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
            let suffix = self.lines[end.line][end.col..].to_string();
            self.lines[start.line].truncate(start.col);
            self.lines[start.line].push_str(&suffix);
            self.lines.drain((start.line + 1)..=end.line);
        }

        self.cursor = start;
        self.clear_selection();
        self.preferred_char_col = None;
        self.mark_dirty();
    }

    fn backspace(&mut self) {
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
            let current = self.lines.remove(self.cursor.line);
            self.cursor.line -= 1;
            self.cursor.col = self.lines[self.cursor.line].len();
            self.lines[self.cursor.line].push_str(&current);
            self.preferred_char_col = None;
            self.mark_dirty();
        }
    }

    fn delete_forward(&mut self) {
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
            let next_line = self.lines.remove(self.cursor.line + 1);
            self.lines[self.cursor.line].push_str(&next_line);
            self.preferred_char_col = None;
            self.mark_dirty();
        }
    }

    fn delete_word_left(&mut self, _kill: bool) {
        let _ = self.delete_word_left_return();
    }

    fn delete_word_left_return(&mut self) -> String {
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
            let next_line = self.lines.remove(self.cursor.line + 1);
            self.lines[self.cursor.line].push_str(&next_line);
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
        let mut killed = String::new();
        for l in first..=last {
            killed.push_str(&self.lines[l]);
            killed.push('\n');
        }
        self.lines.drain(first..=last);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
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
        let dup: Vec<String> = self.lines[first..=last].to_vec();
        let count = dup.len();
        let insert_at = last + 1;
        for (i, line) in dup.into_iter().enumerate() {
            self.lines.insert(insert_at + i, line);
        }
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

    fn indent(&mut self) {
        let spaces = " ".repeat(self.tab_width);
        if let Some((start, end)) = self.selection_range()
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
        let (first, last) = self.selected_line_span();
        let mut changed = false;
        let mut removals = Vec::with_capacity(last - first + 1);
        for l in first..=last {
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
            }
        }
        self.mark_dirty();
    }

    fn toggle_comment(&mut self) {
        let (first, last) = self.selected_line_span();
        self.push_undo(EditGroup::None);

        let (prefix, suffix) = if let Some((p, s)) = self.comment_format.split_once("%s") {
            (p.to_string(), s.to_string())
        } else {
            (self.comment_format.clone(), String::new())
        };
        let p_trim = prefix.trim();
        let s_trim = suffix.trim();

        let all_commented = (first..=last)
            .filter(|&l| !self.lines[l].trim().is_empty())
            .all(|l| {
                let t = self.lines[l].trim();
                t.starts_with(p_trim) && (s_trim.is_empty() || t.ends_with(s_trim))
            });

        for l in first..=last {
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

        let target_line = (self.cursor.line as isize + delta)
            .clamp(0, self.lines.len().saturating_sub(1) as isize)
            as usize;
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
            self.cursor.line -= 1;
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
            self.cursor.line += 1;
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
        if self.cursor.col == 0 {
            if self.cursor.line > 0 {
                let prev = self.cursor.line - 1;
                return Cursor {
                    line: prev,
                    col: self.lines[prev].len(),
                };
            }
            return self.cursor;
        }
        let prefix = &self.lines[self.cursor.line][..self.cursor.col];
        let chars: Vec<(usize, char)> = prefix.char_indices().collect();
        let mut i = chars.len();
        while i > 0 && chars[i - 1].1.is_whitespace() {
            i -= 1;
        }
        if i > 0 {
            let is_word = is_word_char(chars[i - 1].1);
            while i > 0 && !chars[i - 1].1.is_whitespace() && is_word_char(chars[i - 1].1) == is_word
            {
                i -= 1;
            }
        }
        let col = if i < chars.len() { chars[i].0 } else { 0 };
        Cursor {
            line: self.cursor.line,
            col,
        }
    }

    fn word_right_cursor(&self) -> Cursor {
        let line = &self.lines[self.cursor.line];
        if self.cursor.col >= line.len() {
            if self.cursor.line + 1 < self.lines.len() {
                return Cursor {
                    line: self.cursor.line + 1,
                    col: 0,
                };
            }
            return self.cursor;
        }
        let suffix = &line[self.cursor.col..];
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
            self.cursor.col + chars[i].0
        } else {
            line.len()
        };
        Cursor {
            line: self.cursor.line,
            col,
        }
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

/// Find the inclusive `(start, end)` line range of the entry / heading block containing `cur_line`.
fn enclosing_block_range(lines: &[String], cur_line: usize) -> (usize, usize) {
    if lines.is_empty() {
        return (0, 0);
    }
    let cur = cur_line.min(lines.len() - 1);

    // Search upward from `cur` for a heading or entry rule.
    let mut heading_idx: Option<(usize, usize)> = None;
    for i in (0..=cur).rev() {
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
        && is_entry_rule_line(&lines[cur])
        && cur + 1 < lines.len()
        && let Some(lvl) = is_heading_line(&lines[cur + 1])
    {
        heading_idx = Some((cur + 1, lvl));
    }

    let (start, level) = if let Some((h_idx, lvl)) = heading_idx {
        // Include an immediately preceding entry rule (`────`) as part of this entry block.
        let s = if h_idx > 0 && is_entry_rule_line(&lines[h_idx - 1]) {
            h_idx - 1
        } else {
            h_idx
        };
        (s, Some(lvl))
    } else {
        // Above the first heading: narrow up to the first entry rule or heading below.
        let mut end = lines.len() - 1;
        for (i, line) in lines.iter().enumerate().skip(cur + 1) {
            if is_entry_rule_line(line) || is_heading_line(line).is_some() {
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
            "───────────────────────── agdelt scratch ───────────────────────────",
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
            "───────────────────────── agdelt scratch ───────────────────────────",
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
}
