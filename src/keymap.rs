use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        super_key: false,
    };
    pub const ALT: Self = Self {
        ctrl: false,
        alt: true,
        shift: false,
        super_key: false,
    };
    #[allow(dead_code)]
    pub const CTRL_SHIFT: Self = Self {
        ctrl: true,
        alt: false,
        shift: true,
        super_key: false,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Tab,
    Escape,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyStroke {
    pub mods: Modifiers,
    pub key: Key,
}

impl KeyStroke {
    pub fn new(mods: Modifiers, key: Key) -> Self {
        // Normalize alphabetic keys to lowercase so Shift is tracked solely in `mods.shift`.
        let key = match key {
            Key::Char(c) if c.is_ascii_uppercase() => Key::Char(c.to_ascii_lowercase()),
            other => other,
        };
        Self { mods, key }
    }

    /// Parse micro-style or standard key strings:
    /// `"Ctrl-a"`, `"CtrlQ"`, `"Ctrl-Shift-z"`, `"Ctrl-Space"`, `"CtrlUnderscore"`,
    /// `"Alt-Up"`, `"Alt-/"`, `"Shift-Tab"`, `"Escape"`, `"F1"`, etc.
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }

        // Micro shorthand compatibility: "CtrlQ", "CtrlUnderscore", "CtrlSpace"
        if let Some(rest) = s
            .strip_prefix("Ctrl")
            .or_else(|| s.strip_prefix("ctrl"))
            && !rest.starts_with('-')
            && !rest.starts_with('+')
            && !rest.is_empty()
        {
            let key = parse_key_token(rest)?;
            return Some(Self::new(Modifiers::CTRL, key));
        }
        if let Some(rest) = s
            .strip_prefix("Alt")
            .or_else(|| s.strip_prefix("alt"))
            && !rest.starts_with('-')
            && !rest.starts_with('+')
            && !rest.is_empty()
        {
            let key = parse_key_token(rest)?;
            return Some(Self::new(Modifiers::ALT, key));
        }

        let mut mods = Modifiers::NONE;
        // Split on '-' or '+' while preserving a literal '-' or '+' as the final key token.
        let mut parts: Vec<&str> = Vec::new();
        let mut rest = s;
        loop {
            if rest == "-" || rest == "+" {
                parts.push(rest);
                break;
            }
            if let Some(idx) = rest.find(['-', '+']) {
                let (head, tail) = rest.split_at(idx);
                if !head.is_empty() {
                    parts.push(head);
                }
                rest = &tail[1..];
                if rest.is_empty() {
                    // Trailing '-' or '+', e.g. "Ctrl--" -> key is '-'
                    parts.push(&tail[..1]);
                    break;
                }
            } else {
                parts.push(rest);
                break;
            }
        }

        if parts.is_empty() {
            return None;
        }
        let key_token = parts.pop()?;
        for m in parts {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "c" => mods.ctrl = true,
                "alt" | "meta" | "m" | "opt" => mods.alt = true,
                "shift" | "s" => mods.shift = true,
                "super" | "cmd" | "win" => mods.super_key = true,
                _ => return None,
            }
        }
        let key = parse_key_token(key_token)?;
        Some(Self::new(mods, key))
    }
}

fn parse_key_token(tok: &str) -> Option<Key> {
    let lower = tok.to_ascii_lowercase();
    match lower.as_str() {
        "enter" | "return" | "ret" => Some(Key::Enter),
        "backspace" | "bs" => Some(Key::Backspace),
        "delete" | "del" => Some(Key::Delete),
        "tab" => Some(Key::Tab),
        "esc" | "escape" => Some(Key::Escape),
        "space" | "spc" | " " => Some(Key::Space),
        "up" => Some(Key::Up),
        "down" => Some(Key::Down),
        "left" => Some(Key::Left),
        "right" => Some(Key::Right),
        "home" => Some(Key::Home),
        "end" => Some(Key::End),
        "pageup" | "pgup" => Some(Key::PageUp),
        "pagedown" | "pgdn" | "pgdown" => Some(Key::PageDown),
        "underscore" => Some(Key::Char('_')),
        "slash" => Some(Key::Char('/')),
        "minus" => Some(Key::Char('-')),
        "plus" => Some(Key::Char('+')),
        "comma" => Some(Key::Char(',')),
        _ => {
            if let Some(num) = lower.strip_prefix('f')
                && let Ok(n) = num.parse::<u8>()
                && (1..=12).contains(&n)
            {
                return Some(Key::F(n));
            }
            let mut chars = tok.chars();
            let c = chars.next()?;
            if chars.next().is_none() {
                Some(Key::Char(c.to_ascii_lowercase()))
            } else {
                None
            }
        }
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods.ctrl {
            write!(f, "Ctrl-")?;
        }
        if self.mods.alt {
            write!(f, "Alt-")?;
        }
        if self.mods.shift {
            write!(f, "Shift-")?;
        }
        if self.mods.super_key {
            write!(f, "Super-")?;
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::Enter => write!(f, "Enter"),
            Key::Backspace => write!(f, "Backspace"),
            Key::Delete => write!(f, "Delete"),
            Key::Tab => write!(f, "Tab"),
            Key::Escape => write!(f, "Esc"),
            Key::Space => write!(f, "Space"),
            Key::Up => write!(f, "Up"),
            Key::Down => write!(f, "Down"),
            Key::Left => write!(f, "Left"),
            Key::Right => write!(f, "Right"),
            Key::Home => write!(f, "Home"),
            Key::End => write!(f, "End"),
            Key::PageUp => write!(f, "PageUp"),
            Key::PageDown => write!(f, "PageDown"),
            Key::F(n) => write!(f, "F{n}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    // Cursor movement
    CursorUp,
    CursorDown,
    CursorLeft,
    CursorRight,
    WordLeft,
    WordRight,
    StartOfLine,
    EndOfLine,
    StartOfBuffer,
    EndOfBuffer,
    PageUp,
    PageDown,
    NextHeading,
    PrevHeading,

    // Selection & Emacs mark
    SelectUp,
    SelectDown,
    SelectLeft,
    SelectRight,
    SelectWordLeft,
    SelectWordRight,
    SelectToStartOfLine,
    SelectToEndOfLine,
    SelectToStart,
    SelectToEnd,
    SelectAll,
    ToggleMark,

    // Text editing
    InsertNewline,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    DeleteLine,
    DuplicateLine,
    MoveLinesUp,
    MoveLinesDown,
    Indent,
    Outdent,
    ToggleComment,

    // Clipboard & kill-ring
    Copy,
    Cut,
    CutOrDeleteWordLeft,
    Paste,
    Yank,
    KillLine,

    // History
    Undo,
    Redo,

    // Document & UI
    Save,
    Quit,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    GotoLine,
    CommandMode,
    Help,
    Escape,
    ToggleLineNumbers,
    ToggleWordWrap,
    ToggleTheme,
    ReloadConfig,
    OpenConfig,
    Menu,
    Narrow,
    Widen,
    ToggleNarrow,
    NewEntry,
    InsertTimestamp,
    AddCursorNextMatch,
    AddCursorPrevMatch,
    AddCursorAllMatches,
    AddCursorAbove,
    AddCursorBelow,
    AddCursorsToLines,
    FoldCycle,
    FoldCycleGlobal,
    FoldSection,
    UnfoldSection,
    UnfoldAll,
    ToggleImages,
    ShowAllImages,
    HideAllImages,
    FuzzyFileFinder,
    ExecuteCodeBlock,
    ClearCodeResults,
    FormatTable,
}

impl Action {
    pub fn parse(raw: &str) -> Option<Self> {
        let token = raw.trim();
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "cursorup" | "up" => Some(Self::CursorUp),
            "cursordown" | "down" => Some(Self::CursorDown),
            "cursorleft" | "left" => Some(Self::CursorLeft),
            "cursorright" | "right" => Some(Self::CursorRight),
            "wordleft" => Some(Self::WordLeft),
            "wordright" => Some(Self::WordRight),
            "startofline" | "home" => Some(Self::StartOfLine),
            "endofline" | "end" => Some(Self::EndOfLine),
            "start" | "startofbuffer" => Some(Self::StartOfBuffer),
            "endofbuffer" => Some(Self::EndOfBuffer),
            "cursorpageup" | "pageup" => Some(Self::PageUp),
            "cursorpagedown" | "pagedown" => Some(Self::PageDown),
            "nextheading" | "nextentry" => Some(Self::NextHeading),
            "prevheading" | "previousheading" | "preventry" => Some(Self::PrevHeading),

            "selectup" => Some(Self::SelectUp),
            "selectdown" => Some(Self::SelectDown),
            "selectleft" => Some(Self::SelectLeft),
            "selectright" => Some(Self::SelectRight),
            "selectwordleft" => Some(Self::SelectWordLeft),
            "selectwordright" => Some(Self::SelectWordRight),
            "selecttostartofline" => Some(Self::SelectToStartOfLine),
            "selecttoendofline" => Some(Self::SelectToEndOfLine),
            "selecttostart" => Some(Self::SelectToStart),
            "selecttoend" => Some(Self::SelectToEnd),
            "selectall" => Some(Self::SelectAll),
            "togglemark" | "setmark" => Some(Self::ToggleMark),

            "insertnewline" | "newline" => Some(Self::InsertNewline),
            "backspace" => Some(Self::Backspace),
            "delete" => Some(Self::Delete),
            "deletewordleft" => Some(Self::DeleteWordLeft),
            "deletewordright" => Some(Self::DeleteWordRight),
            "deleteline" => Some(Self::DeleteLine),
            "duplicateline" => Some(Self::DuplicateLine),
            "movelinesup" => Some(Self::MoveLinesUp),
            "movelinesdown" => Some(Self::MoveLinesDown),
            "indent" | "indentselection" | "inserttab" => Some(Self::Indent),
            "outdent" | "outdentline" | "outdentselection" => Some(Self::Outdent),
            "togglecomment" | "comment" | "lua:comment.comment" => Some(Self::ToggleComment),

            "copy" | "copyline" => Some(Self::Copy),
            "cut" | "cutline" => Some(Self::Cut),
            "cutordeletewordleft" => Some(Self::CutOrDeleteWordLeft),
            "paste" => Some(Self::Paste),
            "yank" => Some(Self::Yank),
            "killline" => Some(Self::KillLine),

            "undo" => Some(Self::Undo),
            "redo" => Some(Self::Redo),

            "save" => Some(Self::Save),
            "quit" | "quitall" => Some(Self::Quit),
            "find" => Some(Self::Find),
            "replace" | "findreplace" | "queryreplace" | "query-replace-regexp" => {
                Some(Self::Replace)
            }
            "findnext" => Some(Self::FindNext),
            "findprevious" => Some(Self::FindPrevious),
            "gotoline" | "goto" => Some(Self::GotoLine),
            "commandmode" => Some(Self::CommandMode),
            "help" | "command:help" => Some(Self::Help),
            "escape" | "cancel" => Some(Self::Escape),
            "togglelinenumbers" => Some(Self::ToggleLineNumbers),
            "togglewordwrap" => Some(Self::ToggleWordWrap),
            "toggletheme" => Some(Self::ToggleTheme),
            "reloadconfig" => Some(Self::ReloadConfig),
            "openconfig" | "config" | "editconfig" => Some(Self::OpenConfig),
            "menu" | "togglemenu" | "openmenu" => Some(Self::Menu),
            "narrow" | "narrowtoregion" | "narrowtoentry" => Some(Self::Narrow),
            "widen" => Some(Self::Widen),
            "togglenarrow" => Some(Self::ToggleNarrow),
            "newentry" | "prependtimestamp" => Some(Self::NewEntry),
            "inserttimestamp" | "timestamp" => Some(Self::InsertTimestamp),
            "addcursornextmatch" | "mcnext" | "mc/mark-next-like-this" => {
                Some(Self::AddCursorNextMatch)
            }
            "addcursorprevmatch" | "mcprev" | "mc/mark-previous-like-this" => {
                Some(Self::AddCursorPrevMatch)
            }
            "addcursorallmatches" | "mcall" | "mc/mark-all-like-this" => {
                Some(Self::AddCursorAllMatches)
            }
            "addcursorabove" | "mcup" | "mc/mark-previous-lines" => Some(Self::AddCursorAbove),
            "addcursorbelow" | "mcdown" | "mc/mark-next-lines" => Some(Self::AddCursorBelow),
            "addcursorstolines" | "mclines" | "mc/edit-lines" => Some(Self::AddCursorsToLines),
            "foldcycle" | "org-cycle" | "fold" => Some(Self::FoldCycle),
            "foldcycleglobal" | "org-shifttab" | "fold-global" | "foldall" => {
                Some(Self::FoldCycleGlobal)
            }
            "foldsection" | "foldclose" => Some(Self::FoldSection),
            "unfoldsection" | "foldopen" => Some(Self::UnfoldSection),
            "unfoldall" | "foldopenall" => Some(Self::UnfoldAll),
            "toggleimages" | "cycleimages" | "imagecycle" | "org-toggle-inline-images" => {
                Some(Self::ToggleImages)
            }
            "showallimages" | "imagesall" => Some(Self::ShowAllImages),
            "hideallimages" | "imagesoff" => Some(Self::HideAllImages),
            "fuzzyfilefinder" | "findfile" | "fzf" | "quickopen" | "openfile" => {
                Some(Self::FuzzyFileFinder)
            }
            "executecodeblock" | "babelrun" | "runcodeblock" | "evalcodeblock" | "babel" => {
                Some(Self::ExecuteCodeBlock)
            }
            "clearcoderesults" | "babelclear" | "clearresults" => Some(Self::ClearCodeResults),
            "formattable" | "format-md-table" | "aligntable" | "org-table-align" => {
                Some(Self::FormatTable)
            }
            _ => None,
        }
    }
}

/// Parse a comma-separated action chain such as `"SelectToEndOfLine,Cut"` or `"Save,Quit"`.
/// Returns `Ok(vec![])` for `"None"` or empty string (unbind).
pub fn parse_action_chain(raw: &str) -> Result<Vec<Action>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    let mut actions = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        match Action::parse(p) {
            Some(act) => actions.push(act),
            None => return Err(format!("Unknown action '{p}'")),
        }
    }
    Ok(actions)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeybindPreset {
    #[default]
    AgdeltDefault,
    Cua,
    Vscode,
    Emacs,
    Nano,
    Micro,
}

impl KeybindPreset {
    pub const ALL: &'static [KeybindPreset] = &[
        Self::AgdeltDefault,
        Self::Cua,
        Self::Vscode,
        Self::Emacs,
        Self::Nano,
        Self::Micro,
    ];

    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::AgdeltDefault => "agdelt-default",
            Self::Cua => "cua",
            Self::Vscode => "vscode",
            Self::Emacs => "emacs",
            Self::Nano => "nano",
            Self::Micro => "micro",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::AgdeltDefault => "agdelt",
            Self::Cua => "cua",
            Self::Vscode => "vscode",
            Self::Emacs => "emacs",
            Self::Nano => "nano",
            Self::Micro => "micro",
        }
    }

    #[allow(dead_code)]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AgdeltDefault => "agdelt-default",
            Self::Cua => "CUA (standard desktop)",
            Self::Vscode => "VS Code (Ctrl-Shift-P, Ctrl-D)",
            Self::Emacs => "Emacs / Readline",
            Self::Nano => "Nano",
            Self::Micro => "Micro",
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let idx = Self::ALL
            .iter()
            .position(|&p| p == self)
            .unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        if norm.is_empty() {
            return None;
        }
        match norm.as_str() {
            "agdelt-default" | "agdelt" | "default" => Some(Self::AgdeltDefault),
            "cua" | "standard" | "desktop" => Some(Self::Cua),
            "vscode" | "vs-code" | "code" => Some(Self::Vscode),
            "emacs" | "readline" => Some(Self::Emacs),
            "nano" => Some(Self::Nano),
            "micro" => Some(Self::Micro),
            other => {
                let mut matches = Self::ALL
                    .iter()
                    .copied()
                    .filter(|p| p.canonical_name().starts_with(other));
                let first = matches.next()?;
                if matches.next().is_none() {
                    Some(first)
                } else {
                    None
                }
            }
        }
    }

    pub fn list_summary() -> String {
        Self::ALL
            .iter()
            .map(|p| p.canonical_name())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl fmt::Display for KeybindPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

impl<'de> Deserialize<'de> for KeybindPreset {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        KeybindPreset::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unknown keybind preset '{s}' (expected one of: {})",
                KeybindPreset::list_summary()
            ))
        })
    }
}

#[derive(Debug, Clone)]
pub struct KeyMap {
    preset: KeybindPreset,
    has_custom_overrides: bool,
    bindings: HashMap<KeyStroke, Vec<Action>>,
    labels: Vec<(String, String)>,
}

/// Shared base bindings common across every preset (arrows, Shift-select, Enter/Backspace/Delete/Tab).
const COMMON_BASE: &[(&str, &str)] = &[
    ("Up", "CursorUp"),
    ("Down", "CursorDown"),
    ("Left", "CursorLeft"),
    ("Right", "CursorRight"),
    ("Home", "StartOfLine"),
    ("End", "EndOfLine"),
    ("PageUp", "PageUp"),
    ("PageDown", "PageDown"),
    ("Ctrl-Left", "WordLeft"),
    ("Ctrl-Right", "WordRight"),
    ("Ctrl-Home", "StartOfBuffer"),
    ("Ctrl-End", "EndOfBuffer"),
    ("Alt-n", "NextHeading"),
    ("Alt-p", "PrevHeading"),
    ("Ctrl-Down", "NextHeading"),
    ("Ctrl-Up", "PrevHeading"),
    ("Ctrl-Shift-n", "ToggleNarrow"),
    ("Ctrl-Shift-[", "FoldSection"),
    ("Ctrl-Shift-]", "UnfoldSection"),
    ("Alt-i", "ToggleImages"),
    ("Ctrl-Shift-i", "ToggleImages"),
    ("Alt-t", "NewEntry"),
    ("Ctrl-Shift-t", "InsertTimestamp"),
    ("Ctrl-Shift-d", "AddCursorNextMatch"),
    ("Alt-.", "AddCursorNextMatch"),
    ("Alt-,", "AddCursorPrevMatch"),
    ("Ctrl-Shift-l", "AddCursorAllMatches"),
    ("Ctrl-Alt-Up", "AddCursorAbove"),
    ("Ctrl-Alt-Down", "AddCursorBelow"),
    ("Alt-Shift-Up", "AddCursorAbove"),
    ("Alt-Shift-Down", "AddCursorBelow"),
    ("Alt-Shift-i", "AddCursorsToLines"),
    ("Shift-Up", "SelectUp"),
    ("Shift-Down", "SelectDown"),
    ("Shift-Left", "SelectLeft"),
    ("Shift-Right", "SelectRight"),
    ("Shift-Home", "SelectToStartOfLine"),
    ("Shift-End", "SelectToEndOfLine"),
    ("Ctrl-Shift-Left", "SelectWordLeft"),
    ("Ctrl-Shift-Right", "SelectWordRight"),
    ("Ctrl-Shift-Home", "SelectToStart"),
    ("Ctrl-Shift-End", "SelectToEnd"),
    ("Enter", "InsertNewline"),
    ("Backspace", "Backspace"),
    ("Delete", "Delete"),
    ("Ctrl-Backspace", "DeleteWordLeft"),
    ("Ctrl-Delete", "DeleteWordRight"),
    ("Tab", "Indent"),
    ("Shift-Tab", "Outdent"),
    ("Escape", "Escape"),
    ("F1", "Help"),
    ("F2", "Menu"),
    ("Alt-m", "Menu"),
    ("Alt-o", "FuzzyFileFinder"),
    ("Alt-g", "GotoLine"),
    ("Alt-%", "Replace"),
    ("Ctrl-Shift-r", "Replace"),
    ("Ctrl-Shift-h", "Replace"),
    ("Ctrl-Enter", "ExecuteCodeBlock"),
    ("Ctrl-,", "OpenConfig"),
];

fn preset_bindings(preset: KeybindPreset) -> &'static [(&'static str, &'static str)] {
    match preset {
        KeybindPreset::AgdeltDefault => &[
            // Emacs/readline navigation
            ("Ctrl-a", "StartOfLine"),
            ("Ctrl-e", "EndOfLine"),
            ("Ctrl-p", "CursorUp"),
            ("Ctrl-n", "CursorDown"),
            ("Ctrl-b", "CursorLeft"),
            ("Alt-b", "WordLeft"),
            ("Alt-f", "WordRight"),
            ("Alt-Left", "WordLeft"),
            ("Alt-Right", "WordRight"),
            // Selection & mark
            ("Alt-a", "SelectAll"),
            ("Ctrl-Space", "ToggleMark"),
            // Editing
            ("Alt-Backspace", "DeleteWordLeft"),
            ("Alt-d", "DeleteWordRight"),
            ("Ctrl-d", "DuplicateLine"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Ctrl-/", "ToggleComment"),
            ("Alt-/", "ToggleComment"),
            ("Ctrl-_", "ToggleComment"),
            ("Ctrl-Shift-_", "ToggleComment"),
            // Clipboard & kill-ring
            ("Ctrl-c", "Copy"),
            ("Alt-w", "Copy"),
            ("Ctrl-x", "Cut"),
            ("Ctrl-v", "Paste"),
            ("Ctrl-y", "Yank"),
            ("Ctrl-k", "KillLine"),
            ("Ctrl-u", "SelectToStartOfLine,Cut"),
            ("Ctrl-w", "CutOrDeleteWordLeft"),
            // History
            ("Ctrl-z", "Undo"),
            ("Ctrl-Shift-z", "Redo"),
            // Document & UI
            ("Ctrl-s", "Save"),
            ("Ctrl-q", "Save,Quit"),
            ("Ctrl-f", "Find"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Alt-x", "CommandMode"),
            ("Ctrl-h", "Help"),
            ("Ctrl-g", "Escape"),
        ],
        KeybindPreset::Cua => &[
            // Standard desktop editing
            ("Ctrl-a", "SelectAll"),
            ("Ctrl-c", "Copy"),
            ("Ctrl-x", "Cut"),
            ("Ctrl-v", "Paste"),
            ("Ctrl-z", "Undo"),
            ("Ctrl-y", "Redo"),
            ("Ctrl-Shift-z", "Redo"),
            ("Ctrl-d", "DuplicateLine"),
            ("Ctrl-Shift-k", "DeleteLine"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Ctrl-/", "ToggleComment"),
            ("Ctrl-s", "Save"),
            ("Ctrl-q", "Save,Quit"),
            ("Ctrl-f", "Find"),
            ("Ctrl-h", "Replace"),
            ("Ctrl-g", "GotoLine"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Alt-x", "CommandMode"),
            ("Ctrl-Shift-p", "CommandMode"),
            ("Ctrl-p", "FuzzyFileFinder"),
        ],
        KeybindPreset::Vscode => &[
            // VS Code editing & Command Palette (Ctrl-Shift-p == M-x)
            ("Ctrl-a", "SelectAll"),
            ("Ctrl-c", "Copy"),
            ("Ctrl-x", "Cut"),
            ("Ctrl-v", "Paste"),
            ("Ctrl-z", "Undo"),
            ("Ctrl-Shift-z", "Redo"),
            ("Ctrl-y", "Redo"),
            ("Ctrl-d", "AddCursorNextMatch"),
            ("Ctrl-Shift-d", "DuplicateLine"),
            ("Ctrl-Shift-k", "DeleteLine"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Ctrl-/", "ToggleComment"),
            ("Ctrl-s", "Save"),
            ("Ctrl-q", "Save,Quit"),
            ("Ctrl-f", "Find"),
            ("Ctrl-h", "Replace"),
            ("Ctrl-g", "GotoLine"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Ctrl-Shift-p", "CommandMode"),
            ("Ctrl-p", "FuzzyFileFinder"),
            ("Alt-x", "CommandMode"),
        ],
        KeybindPreset::Emacs => &[
            // Emacs / Readline navigation
            ("Ctrl-a", "StartOfLine"),
            ("Ctrl-e", "EndOfLine"),
            ("Ctrl-p", "CursorUp"),
            ("Ctrl-n", "CursorDown"),
            ("Ctrl-b", "CursorLeft"),
            ("Ctrl-f", "CursorRight"),
            ("Alt-b", "WordLeft"),
            ("Alt-f", "WordRight"),
            ("Alt-Left", "WordLeft"),
            ("Alt-Right", "WordRight"),
            ("Ctrl-v", "PageDown"),
            ("Alt-v", "PageUp"),
            ("Alt-<", "StartOfBuffer"),
            ("Alt->", "EndOfBuffer"),
            // Mark, kill-ring & clipboard
            ("Ctrl-Space", "ToggleMark"),
            ("Alt-w", "Copy"),
            ("Ctrl-w", "CutOrDeleteWordLeft"),
            ("Ctrl-y", "Yank"),
            ("Ctrl-Shift-v", "Paste"),
            ("Ctrl-k", "KillLine"),
            ("Ctrl-u", "SelectToStartOfLine,Cut"),
            ("Ctrl-d", "Delete"),
            ("Alt-d", "DeleteWordRight"),
            ("Alt-Backspace", "DeleteWordLeft"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Alt-;", "ToggleComment"),
            ("Alt-a", "SelectAll"),
            // History
            ("Ctrl-_", "Undo"),
            ("Ctrl-/", "Undo"),
            ("Ctrl-Shift-_", "Undo"),
            ("Alt-_", "Redo"),
            ("Ctrl-Shift-z", "Redo"),
            // Search, save & UI
            ("Ctrl-s", "Find"),
            ("Ctrl-r", "FindPrevious"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Alt-s", "Save"),
            ("Ctrl-Shift-s", "Save"),
            ("Ctrl-q", "Save,Quit"),
            ("Alt-x", "CommandMode"),
            ("Ctrl-h", "Help"),
            ("Ctrl-g", "Escape"),
        ],
        KeybindPreset::Nano => &[
            // Nano-familiar navigation
            ("Ctrl-a", "StartOfLine"),
            ("Ctrl-e", "EndOfLine"),
            ("Ctrl-p", "CursorUp"),
            ("Ctrl-n", "CursorDown"),
            ("Ctrl-b", "CursorLeft"),
            ("Ctrl-f", "CursorRight"),
            ("Ctrl-y", "PageUp"),
            ("Ctrl-v", "PageDown"),
            ("Alt-\\", "StartOfBuffer"),
            ("Alt-/", "EndOfBuffer"),
            // Nano editing & clipboard
            ("Ctrl-o", "Save"),
            ("Ctrl-x", "Save,Quit"),
            ("Ctrl-k", "Cut"),
            ("Ctrl-u", "Yank"),
            ("Alt-6", "Copy"),
            ("Ctrl-Shift-v", "Paste"),
            ("Alt-a", "ToggleMark"),
            ("Alt-u", "Undo"),
            ("Alt-e", "Redo"),
            ("Alt-3", "ToggleComment"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            // Search & UI
            ("Ctrl-w", "Find"),
            ("Alt-w", "FindNext"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Alt-x", "CommandMode"),
            ("Ctrl-g", "Help"),
            ("Ctrl-c", "Escape"),
        ],
        KeybindPreset::Micro => &[
            // Stock micro editor defaults
            ("Ctrl-a", "SelectAll"),
            ("Ctrl-c", "Copy"),
            ("Ctrl-x", "Cut"),
            ("Ctrl-v", "Paste"),
            ("Ctrl-z", "Undo"),
            ("Ctrl-y", "Redo"),
            ("Ctrl-d", "DuplicateLine"),
            ("Ctrl-k", "Cut"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Alt-/", "ToggleComment"),
            ("Ctrl-/", "ToggleComment"),
            ("Alt-Backspace", "DeleteWordLeft"),
            ("Ctrl-s", "Save"),
            ("Ctrl-q", "Save,Quit"),
            ("Ctrl-f", "Find"),
            ("Ctrl-n", "FindNext"),
            ("Ctrl-p", "FindPrevious"),
            ("F3", "FindNext"),
            ("Shift-F3", "FindPrevious"),
            ("Ctrl-e", "CommandMode"),
            ("Alt-x", "CommandMode"),
            ("Ctrl-g", "Help"),
        ],
    }
}

impl KeyMap {
    /// Build a keymap from a named preset overlaid with any user `[keybindings]` overrides.
    /// If `overrides` contains a `"preset"` key, it is accepted as an alias for `[editor] keybind_preset`.
    pub fn from_preset_and_overrides(
        base_preset: KeybindPreset,
        overrides: &BTreeMap<String, String>,
    ) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut active_preset = base_preset;

        if let Some(raw_preset) = overrides.get("preset") {
            match KeybindPreset::parse(raw_preset) {
                Some(p) => active_preset = p,
                None => warnings.push(format!(
                    "Unknown keybind preset '{raw_preset}' (expected: {})",
                    KeybindPreset::list_summary()
                )),
            }
        }

        let mut bindings = HashMap::new();
        for (k, v) in COMMON_BASE.iter().chain(preset_bindings(active_preset)) {
            if let (Some(ks), Ok(acts)) = (KeyStroke::parse(k), parse_action_chain(v)) {
                bindings.insert(ks, acts);
            }
        }

        // Apply user overrides
        let mut has_custom_overrides = false;
        for (k, v) in overrides {
            if k.eq_ignore_ascii_case("preset") {
                continue;
            }
            match KeyStroke::parse(k) {
                Some(ks) => match parse_action_chain(v) {
                    Ok(acts) if acts.is_empty() => {
                        bindings.remove(&ks);
                        has_custom_overrides = true;
                    }
                    Ok(acts) => {
                        bindings.insert(ks, acts);
                        has_custom_overrides = true;
                    }
                    Err(e) => warnings.push(format!("Keybind '{k}': {e}")),
                },
                None => warnings.push(format!("Invalid keybind '{k}'")),
            }
        }

        let labels = build_help_summary(active_preset, &bindings);
        (
            Self {
                preset: active_preset,
                has_custom_overrides,
                bindings,
                labels,
            },
            warnings,
        )
    }

    /// Build the default `agdelt-default` keymap overlaid with any user bindings.
    #[allow(dead_code)]
    pub fn from_overrides(overrides: &BTreeMap<String, String>) -> (Self, Vec<String>) {
        Self::from_preset_and_overrides(KeybindPreset::AgdeltDefault, overrides)
    }

    pub fn preset(&self) -> KeybindPreset {
        self.preset
    }

    /// Compact modeline badge showing active keymap preset (with `*` when customized).
    pub fn status_badge(&self) -> String {
        if self.has_custom_overrides {
            format!("[{}*]", self.preset.short_label())
        } else {
            format!("[{}]", self.preset.short_label())
        }
    }

    pub fn lookup(&self, stroke: &KeyStroke) -> Option<&[Action]> {
        self.bindings.get(stroke).map(Vec::as_slice)
    }

    pub fn help_entries(&self) -> &[(String, String)] {
        &self.labels
    }

    pub fn help_key_hint(&self) -> String {
        let hint = find_keys_for_chain(&self.bindings, &[Action::Help], 1);
        if hint.is_empty() {
            "F1".to_string()
        } else {
            hint
        }
    }

    pub fn menu_key_hint(&self) -> Option<String> {
        let hint = find_keys_for_chain(&self.bindings, &[Action::Menu], 1);
        if hint.is_empty() {
            None
        } else {
            Some(hint)
        }
    }
}

/// Rank keys so primary shortcuts (e.g., `Ctrl-q`, `Alt-x`) display before fallback aliases.
fn stroke_display_rank(ks: &KeyStroke) -> (u8, String) {
    let tier = match (&ks.mods, &ks.key) {
        (m, Key::Char(_)) if m.ctrl && !m.alt && !m.shift && !m.super_key => 0,
        (m, Key::Space) if m.ctrl && !m.alt && !m.shift => 0,
        (m, Key::Char(_)) if m.alt && !m.ctrl && !m.shift => 1,
        (m, Key::Up | Key::Down | Key::Left | Key::Right) if m.alt && !m.ctrl => 1,
        (m, Key::Escape | Key::F(_)) if !m.ctrl && !m.alt && !m.shift => 2,
        (m, Key::Char(_)) if m.ctrl && m.shift => 3,
        _ => 4,
    };
    (tier, ks.to_string())
}

fn find_keys_for_chain(
    bindings: &HashMap<KeyStroke, Vec<Action>>,
    target: &[Action],
    max_keys: usize,
) -> String {
    let mut matched: Vec<&KeyStroke> = bindings
        .iter()
        .filter(|(_, acts)| acts.as_slice() == target)
        .map(|(ks, _)| ks)
        .collect();
    matched.sort_by_key(|ks| stroke_display_rank(ks));
    matched
        .into_iter()
        .take(max_keys)
        .map(|ks| ks.to_string())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn build_help_summary(
    preset: KeybindPreset,
    bindings: &HashMap<KeyStroke, Vec<Action>>,
) -> Vec<(String, String)> {
    // Dynamically derive help rows from the active preset + user overrides.
    let rows: &[(&[Action], &str, usize)] = &[
        (&[Action::Save, Action::Quit], "Save & Quit", 2),
        (&[Action::Save], "Save now", 2),
        (&[Action::ToggleMark], "Toggle mark (Enter copies)", 1),
        (&[Action::Escape], "Cancel mark / find / overlay", 2),
        (&[Action::StartOfLine], "Start of line", 2),
        (&[Action::EndOfLine], "End of line", 2),
        (&[Action::KillLine], "Kill to end of line", 1),
        (&[Action::SelectToStartOfLine, Action::Cut], "Kill to start of line", 1),
        (&[Action::CutOrDeleteWordLeft], "Cut region or kill word", 1),
        (&[Action::Copy], "Copy selection / line", 2),
        (&[Action::Cut], "Cut selection / line", 2),
        (&[Action::Paste], "Paste text or clipboard PNG", 2),
        (&[Action::Yank], "Yank from kill-ring", 1),
        (&[Action::SelectAll], "Select all", 1),
        (&[Action::Undo], "Undo", 2),
        (&[Action::Redo], "Redo", 2),
        (&[Action::DuplicateLine], "Duplicate line", 1),
        (&[Action::MoveLinesUp], "Move line(s) up", 1),
        (&[Action::MoveLinesDown], "Move line(s) down", 1),
        (&[Action::ToggleComment], "Toggle comment", 2),
        (&[Action::Find], "Incremental Regex Find (Alt-r literal, Tab replace)", 1),
        (&[Action::Replace], "Regex Search & Replace ($1/$2 groups, Alt-a all)", 2),
        (&[Action::FindNext], "Next find match", 2),
        (&[Action::GotoLine], "Go to line[:col]", 2),
        (&[Action::NextHeading], "Next heading / entry (wraps)", 2),
        (&[Action::PrevHeading], "Prev heading / entry (wraps)", 2),
        (&[Action::ToggleNarrow], "Narrow to region/entry / Widen", 1),
        (&[Action::FoldSection], "Fold section (Tab on heading / Shift-Tab all)", 1),
        (&[Action::UnfoldSection], "Unfold section", 1),
        (&[Action::ToggleImages], "Cycle inline images (this / all / off; Tab on image)", 2),
        (&[Action::NewEntry], "Prepend fresh timestamped entry", 1),
        (&[Action::InsertTimestamp], "Insert timestamped block at cursor", 1),
        (&[Action::AddCursorNextMatch], "Add cursor at next match (mc-next)", 2),
        (&[Action::AddCursorAllMatches], "Cursors at all matches (mc-all)", 1),
        (&[Action::AddCursorAbove], "Column cursor above", 2),
        (&[Action::AddCursorBelow], "Column cursor below (Alt+Click toggles)", 2),
        (&[Action::AddCursorsToLines], "Cursors on selected lines (mc-lines)", 1),
        (&[Action::CommandMode], "Command bar (theme, keymap, wrap, reload)", 2),
        (&[Action::FuzzyFileFinder], "Fuzzy file finder (notes & search_dirs)", 2),
        (&[Action::ExecuteCodeBlock], "Run code fence at cursor (Org Babel, opt-in)", 1),
        (&[Action::Menu], "Open menu (notes, theme, keybinds)", 2),
        (&[Action::OpenConfig], "Open / return from config.toml", 1),
        (&[Action::Help], "Toggle this Help overlay", 2),
    ];

    let mut out = Vec::with_capacity(rows.len() + 1);
    for (chain, desc, max_k) in rows {
        let keys = find_keys_for_chain(bindings, chain, *max_k);
        if !keys.is_empty() {
            out.push((keys, (*desc).to_string()));
        }
    }

    out.push((
        format!("[{}] ({} keys)", preset.canonical_name(), bindings.len()),
        "Alt-x keymap <name>  |  Ctrl-, config.toml".to_string(),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_micro_style_keys_and_chains() {
        assert_eq!(
            KeyStroke::parse("CtrlQ"),
            Some(KeyStroke::new(Modifiers::CTRL, Key::Char('q')))
        );
        assert_eq!(
            KeyStroke::parse("CtrlUnderscore"),
            Some(KeyStroke::new(Modifiers::CTRL, Key::Char('_')))
        );
        assert_eq!(
            KeyStroke::parse("Ctrl-Space"),
            Some(KeyStroke::new(Modifiers::CTRL, Key::Space))
        );
        assert_eq!(
            KeyStroke::parse("Alt-/"),
            Some(KeyStroke::new(Modifiers::ALT, Key::Char('/')))
        );
        assert_eq!(
            KeyStroke::parse("Ctrl-Shift-z"),
            Some(KeyStroke::new(Modifiers::CTRL_SHIFT, Key::Char('z')))
        );

        let chain = parse_action_chain("SelectToEndOfLine,Cut").unwrap();
        assert_eq!(chain, vec![Action::SelectToEndOfLine, Action::Cut]);

        let sq = parse_action_chain("Save,Quit").unwrap();
        assert_eq!(sq, vec![Action::Save, Action::Quit]);

        let comment = parse_action_chain("lua:comment.comment").unwrap();
        assert_eq!(comment, vec![Action::ToggleComment]);
    }

    #[test]
    fn user_override_replaces_and_unbinds() {
        let mut overrides = BTreeMap::new();
        overrides.insert("Ctrl-k".to_string(), "SelectToEndOfLine,Cut".to_string());
        overrides.insert("Ctrl-d".to_string(), "None".to_string());

        let (km, warnings) = KeyMap::from_overrides(&overrides);
        assert!(warnings.is_empty());
        assert_eq!(
            km.lookup(&KeyStroke::parse("Ctrl-k").unwrap()),
            Some(&[Action::SelectToEndOfLine, Action::Cut][..])
        );
        assert_eq!(km.lookup(&KeyStroke::parse("Ctrl-d").unwrap()), None);
    }

    #[test]
    fn ctrl_comma_opens_config_by_default() {
        assert_eq!(
            KeyStroke::parse("Ctrl-,"),
            Some(KeyStroke::new(Modifiers::CTRL, Key::Char(',')))
        );
        assert_eq!(
            KeyStroke::parse("Ctrl-comma"),
            Some(KeyStroke::new(Modifiers::CTRL, Key::Char(',')))
        );
        let (km, warnings) = KeyMap::from_overrides(&BTreeMap::new());
        assert!(warnings.is_empty());
        assert_eq!(
            km.lookup(&KeyStroke::parse("Ctrl-,").unwrap()),
            Some(&[Action::OpenConfig][..])
        );
    }

    #[test]
    fn all_keybind_presets_parse_and_load_cleanly() {
        for &preset in KeybindPreset::ALL {
            assert_eq!(KeybindPreset::parse(preset.canonical_name()), Some(preset));
            for &(k, v) in COMMON_BASE.iter().chain(preset_bindings(preset)) {
                assert!(
                    KeyStroke::parse(k).is_some(),
                    "preset {preset} has invalid key '{k}'"
                );
                assert!(
                    parse_action_chain(v).is_ok(),
                    "preset {preset} has invalid action '{v}'"
                );
            }
            let (km, warnings) = KeyMap::from_preset_and_overrides(preset, &BTreeMap::new());
            assert!(warnings.is_empty(), "preset {preset} warnings: {warnings:?}");
            assert_eq!(km.preset(), preset);
            assert!(!km.help_entries().is_empty());
        }

        // Spot-check distinctive preset bindings
        let (cua, _) = KeyMap::from_preset_and_overrides(KeybindPreset::Cua, &BTreeMap::new());
        assert_eq!(
            cua.lookup(&KeyStroke::parse("Ctrl-a").unwrap()),
            Some(&[Action::SelectAll][..])
        );
        assert_eq!(
            cua.lookup(&KeyStroke::parse("Ctrl-y").unwrap()),
            Some(&[Action::Redo][..])
        );

        let (nano, _) = KeyMap::from_preset_and_overrides(KeybindPreset::Nano, &BTreeMap::new());
        assert_eq!(
            nano.lookup(&KeyStroke::parse("Ctrl-o").unwrap()),
            Some(&[Action::Save][..])
        );
        assert_eq!(
            nano.lookup(&KeyStroke::parse("Ctrl-x").unwrap()),
            Some(&[Action::Save, Action::Quit][..])
        );
        assert_eq!(
            nano.lookup(&KeyStroke::parse("Ctrl-u").unwrap()),
            Some(&[Action::Yank][..])
        );

        let (emacs, _) = KeyMap::from_preset_and_overrides(KeybindPreset::Emacs, &BTreeMap::new());
        assert_eq!(
            emacs.lookup(&KeyStroke::parse("Ctrl-s").unwrap()),
            Some(&[Action::Find][..])
        );
        assert_eq!(
            emacs.lookup(&KeyStroke::parse("Alt-w").unwrap()),
            Some(&[Action::Copy][..])
        );

        let (micro, _) = KeyMap::from_preset_and_overrides(KeybindPreset::Micro, &BTreeMap::new());
        assert_eq!(
            micro.lookup(&KeyStroke::parse("Ctrl-e").unwrap()),
            Some(&[Action::CommandMode][..])
        );

        let (vscode, _) =
            KeyMap::from_preset_and_overrides(KeybindPreset::Vscode, &BTreeMap::new());
        assert_eq!(vscode.status_badge(), "[vscode]");
        assert_eq!(
            vscode.lookup(&KeyStroke::parse("Ctrl-Shift-p").unwrap()),
            Some(&[Action::CommandMode][..])
        );
        assert_eq!(
            vscode.lookup(&KeyStroke::parse("Ctrl-d").unwrap()),
            Some(&[Action::AddCursorNextMatch][..])
        );
        assert_eq!(
            vscode.lookup(&KeyStroke::parse("Shift-Alt-Up").unwrap()),
            Some(&[Action::AddCursorAbove][..])
        );
        assert_eq!(
            vscode.lookup(&KeyStroke::parse("Shift-Alt-Down").unwrap()),
            Some(&[Action::AddCursorBelow][..])
        );
    }

    #[test]
    fn keybindings_table_preset_and_dynamic_help_reflect_overrides() {
        let mut overrides = BTreeMap::new();
        overrides.insert("preset".to_string(), "nano".to_string());
        overrides.insert("Ctrl-o".to_string(), "None".to_string());
        overrides.insert("Alt-s".to_string(), "Save".to_string());

        let (km, warnings) =
            KeyMap::from_preset_and_overrides(KeybindPreset::AgdeltDefault, &overrides);
        assert!(warnings.is_empty());
        assert_eq!(km.preset(), KeybindPreset::Nano);
        assert_eq!(km.lookup(&KeyStroke::parse("Ctrl-o").unwrap()), None);
        assert_eq!(
            km.lookup(&KeyStroke::parse("Alt-s").unwrap()),
            Some(&[Action::Save][..])
        );
        // Dynamic help should list Alt-s for Save now (not Ctrl-o)
        let save_row = km
            .help_entries()
            .iter()
            .find(|(_, desc)| desc == "Save now")
            .expect("save row present");
        assert!(save_row.0.contains("Alt-s"));
        assert!(!save_row.0.contains("Ctrl-o"));
    }

    #[test]
    fn menu_and_config_shortcuts_can_be_rebound_and_unbound() {
        let mut overrides = BTreeMap::new();
        overrides.insert("Alt-m".to_string(), "None".to_string());
        overrides.insert("F2".to_string(), "None".to_string());
        overrides.insert("Ctrl-m".to_string(), "Menu".to_string());
        overrides.insert("Ctrl-,".to_string(), "None".to_string());
        overrides.insert("Alt-,".to_string(), "OpenConfig".to_string());

        let (km, warnings) =
            KeyMap::from_preset_and_overrides(KeybindPreset::AgdeltDefault, &overrides);
        assert!(warnings.is_empty());
        assert_eq!(km.lookup(&KeyStroke::parse("Alt-m").unwrap()), None);
        assert_eq!(km.lookup(&KeyStroke::parse("F2").unwrap()), None);
        assert_eq!(
            km.lookup(&KeyStroke::parse("Ctrl-m").unwrap()),
            Some(&[Action::Menu][..])
        );
        assert_eq!(km.menu_key_hint().as_deref(), Some("Ctrl-m"));
        assert_eq!(km.lookup(&KeyStroke::parse("Ctrl-,").unwrap()), None);
        assert_eq!(
            km.lookup(&KeyStroke::parse("Alt-,").unwrap()),
            Some(&[Action::OpenConfig][..])
        );
    }

    #[test]
    fn status_badge_reports_active_preset_and_custom_override_marker() {
        let (def_km, _) =
            KeyMap::from_preset_and_overrides(KeybindPreset::AgdeltDefault, &BTreeMap::new());
        assert_eq!(def_km.status_badge(), "[agdelt]");

        let (emacs_km, _) =
            KeyMap::from_preset_and_overrides(KeybindPreset::Emacs, &BTreeMap::new());
        assert_eq!(emacs_km.status_badge(), "[emacs]");

        let mut overrides = BTreeMap::new();
        overrides.insert("preset".to_string(), "nano".to_string());
        let (nano_clean, _) =
            KeyMap::from_preset_and_overrides(KeybindPreset::AgdeltDefault, &overrides);
        assert_eq!(nano_clean.status_badge(), "[nano]");

        overrides.insert("Ctrl-s".to_string(), "Save".to_string());
        let (nano_custom, _) =
            KeyMap::from_preset_and_overrides(KeybindPreset::AgdeltDefault, &overrides);
        assert_eq!(nano_custom.status_badge(), "[nano*]");
    }
}
