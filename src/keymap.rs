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
    FindNext,
    FindPrevious,
    CommandMode,
    Help,
    Escape,
    ToggleLineNumbers,
    ToggleWordWrap,
    ToggleTheme,
    ReloadConfig,
    OpenConfig,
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
            "findnext" => Some(Self::FindNext),
            "findprevious" => Some(Self::FindPrevious),
            "commandmode" => Some(Self::CommandMode),
            "help" | "command:help" => Some(Self::Help),
            "escape" | "cancel" => Some(Self::Escape),
            "togglelinenumbers" => Some(Self::ToggleLineNumbers),
            "togglewordwrap" => Some(Self::ToggleWordWrap),
            "toggletheme" => Some(Self::ToggleTheme),
            "reloadconfig" => Some(Self::ReloadConfig),
            "openconfig" | "config" | "editconfig" => Some(Self::OpenConfig),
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

#[derive(Debug, Clone)]
pub struct KeyMap {
    bindings: HashMap<KeyStroke, Vec<Action>>,
    labels: Vec<(String, String)>,
}

impl KeyMap {
    /// Build the default hybrid micro + Emacs keymap overlaid with any user bindings.
    pub fn from_overrides(overrides: &BTreeMap<String, String>) -> (Self, Vec<String>) {
        let mut bindings = HashMap::new();
        let mut warnings = Vec::new();

        let defaults: &[(&str, &str)] = &[
            // Navigation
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
            // Selection & Emacs mark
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
            ("Alt-a", "SelectAll"),
            ("Ctrl-Space", "ToggleMark"),
            // Editing & line operations
            ("Enter", "InsertNewline"),
            ("Backspace", "Backspace"),
            ("Delete", "Delete"),
            ("Ctrl-Backspace", "DeleteWordLeft"),
            ("Ctrl-Delete", "DeleteWordRight"),
            ("Alt-Backspace", "DeleteWordLeft"),
            ("Alt-d", "DeleteWordRight"),
            ("Tab", "Indent"),
            ("Shift-Tab", "Outdent"),
            ("Ctrl-d", "DuplicateLine"),
            ("Alt-Up", "MoveLinesUp"),
            ("Alt-Down", "MoveLinesDown"),
            ("Ctrl-/", "ToggleComment"),
            ("Alt-/", "ToggleComment"),
            ("Ctrl-_", "ToggleComment"),
            ("Ctrl-Shift-_", "ToggleComment"),
            // Clipboard & kill-ring (hybrid micro + Emacs)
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
            ("Ctrl-,", "OpenConfig"),
            ("Ctrl-h", "Help"),
            ("F1", "Help"),
            ("Escape", "Escape"),
            ("Ctrl-g", "Escape"),
        ];

        for (k, v) in defaults {
            if let (Some(ks), Ok(acts)) = (KeyStroke::parse(k), parse_action_chain(v)) {
                bindings.insert(ks, acts);
            }
        }

        // Apply user overrides
        for (k, v) in overrides {
            match KeyStroke::parse(k) {
                Some(ks) => match parse_action_chain(v) {
                    Ok(acts) if acts.is_empty() => {
                        bindings.remove(&ks);
                    }
                    Ok(acts) => {
                        bindings.insert(ks, acts);
                    }
                    Err(e) => warnings.push(format!("Keybind '{k}': {e}")),
                },
                None => warnings.push(format!("Invalid keybind '{k}'")),
            }
        }

        let labels = build_help_summary(&bindings);
        (Self { bindings, labels }, warnings)
    }

    pub fn lookup(&self, stroke: &KeyStroke) -> Option<&[Action]> {
        self.bindings.get(stroke).map(Vec::as_slice)
    }

    pub fn help_entries(&self) -> &[(String, String)] {
        &self.labels
    }
}

fn build_help_summary(bindings: &HashMap<KeyStroke, Vec<Action>>) -> Vec<(String, String)> {
    // Highlight the most useful shortcuts in a clean grouped order for the Ctrl-h overlay.
    let curated: &[(&str, &str)] = &[
        ("Ctrl-q", "Save & Quit"),
        ("Ctrl-s", "Save now"),
        ("Ctrl-Space", "Set/toggle Emacs mark (Enter copies)"),
        ("Ctrl-g / Esc", "Cancel mark / find / overlay"),
        ("Ctrl-a / Ctrl-e", "Start / End of line"),
        ("Ctrl-p / n / b", "Up / Down / Left"),
        ("Alt-b / Alt-f", "Word left / right"),
        ("Ctrl-k / Ctrl-u", "Kill to end / start of line"),
        ("Ctrl-w / Ctrl-y", "Cut or kill word / Yank"),
        ("Ctrl-c / Alt-w", "Copy selection"),
        ("Ctrl-v", "Paste text or clipboard PNG image"),
        ("Ctrl-x / Alt-a", "Cut / Select all"),
        ("Ctrl-z / Ctrl-Shift-z", "Undo / Redo"),
        ("Ctrl-d", "Duplicate line"),
        ("Alt-Up / Alt-Down", "Move line(s) up / down"),
        ("Ctrl-/ / Alt-/", "Toggle comment"),
        ("Ctrl-f / F3", "Incremental Find / Next match"),
        ("Alt-x", "Command bar (wrap, linenums, theme, reload)"),
        ("Ctrl-,", "Open / return from config.toml"),
        ("Ctrl-h / F1", "Toggle this Help overlay"),
    ];

    let mut out: Vec<(String, String)> = curated
        .iter()
        .map(|(k, d)| (k.to_string(), d.to_string()))
        .collect();

    // Note count of total active bindings at the end.
    out.push((
        format!("({} bindings)", bindings.len()),
        "Customize in ~/.config/agdelt/config.toml".to_string(),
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
}
