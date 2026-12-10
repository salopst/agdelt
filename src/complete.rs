use crate::config::{Config, KeybindPreset, ThemePreset, expand_tilde};
use crate::history::{FileHistory, FileUsage, file_label, normalize_path};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandCandidate {
    /// Executable command string (e.g. `"theme gruvbox-dark"`, `"wrap"`, `"note work.md"`).
    pub command: String,
    /// Short annotation displayed on the right side of the Vertico row.
    pub description: String,
    /// When true (e.g. `"goto "`), Enter/Tab fills the prefix into the minibuffer to accept an argument.
    pub needs_arg: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoredCandidate {
    pub candidate: CommandCandidate,
    pub score: i32,
    /// Character indices inside `candidate.command` matched by the query (for accent highlighting).
    pub matched_chars: Vec<usize>,
}

/// Build the full live `M-x` command catalog from current editor state, themes, keymaps, and notes.
pub fn build_command_catalog(
    cfg: &Config,
    active_keymap: KeybindPreset,
    notes: &[FileUsage],
) -> Vec<CommandCandidate> {
    let wrap_state = if cfg.editor.soft_wrap { "on" } else { "off" };
    let ln_state = if cfg.editor.line_numbers { "on" } else { "off" };

    let mut out = vec![
        CommandCandidate {
            command: "save".into(),
            description: "Save current file".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "quit".into(),
            description: "Save and quit".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "menu".into(),
            description: "Open menu (notes, themes, keybinds)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "find-file".into(),
            description: "Fuzzy file finder over notes & search_dirs (Alt-o / Ctrl-p)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "fzf".into(),
            description: "Fuzzy file finder (alias for find-file)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "new-secret ".into(),
            description: "Create encrypted secret note (*.md.enc — Argon2id + ChaCha20)".into(),
            needs_arg: true,
        },
        CommandCandidate {
            command: "change-passphrase".into(),
            description: "Re-key current encrypted secret note with a new passphrase".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "lock-note".into(),
            description: "Save encrypted secret note, wipe key, and return to scratch".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "config".into(),
            description: "Open / return from config.toml".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "reload".into(),
            description: "Reload config.toml from disk".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "init-config".into(),
            description: "Write starter config.toml".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "wrap".into(),
            description: format!("Toggle soft word wrap ({wrap_state})"),
            needs_arg: false,
        },
        CommandCandidate {
            command: "linenums".into(),
            description: format!("Toggle line numbers ({ln_state})"),
            needs_arg: false,
        },
        CommandCandidate {
            command: "goto ".into(),
            description: "Jump to line[:col] (Alt-g)".into(),
            needs_arg: true,
        },
        CommandCandidate {
            command: "replace".into(),
            description: "Regex-first search & replace (Ctrl-Shift-r / Alt-% / Ctrl-f then Tab)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "narrow".into(),
            description: "Narrow to selection or current entry".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "widen".into(),
            description: "Widen narrowed buffer back to full note".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "fold-cycle".into(),
            description: "Org-cycle fold on current heading (Tab on heading)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "fold-global".into(),
            description: "Org global fold cycle: OVERVIEW / CONTENTS / ALL (Shift-Tab)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "fold-overview".into(),
            description: "Fold all top-level entries to OVERVIEW".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "fold-contents".into(),
            description: "Show all heading levels, fold bodies (CONTENTS)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "unfold-all".into(),
            description: "Unfold every heading (SHOW ALL)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "images".into(),
            description: "Cycle inline image previews (this -> all -> text only)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "images-all".into(),
            description: "Show all inline image previews".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "images-off".into(),
            description: "Hide all inline image previews (text only)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "git-init".into(),
            description: "Initialize local .git backup repo in notes directory".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "git-commit".into(),
            description: "Save and commit current note to local .git repo".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "git-status".into(),
            description: "Show local notes .git branch, commit count, and state".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "git-log".into(),
            description: "Show latest local .git commits for notes".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "babel-run".into(),
            description: format!(
                "Execute fenced code block at cursor (Ctrl-Enter; {})",
                if cfg.babel.enabled { "enabled" } else { "off in config" }
            ),
            needs_arg: false,
        },
        CommandCandidate {
            command: "babel-clear".into(),
            description: "Remove <!-- results --> block below current code fence".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "format-md-table".into(),
            description: "Align Markdown table at cursor (Tab in table aligns & advances cell)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "format-all-tables".into(),
            description: "Align every Markdown table in current note".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "next-heading".into(),
            description: "Jump to next heading / entry (wraps)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "prev-heading".into(),
            description: "Jump to previous heading / entry (wraps)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "new-entry".into(),
            description: "Prepend fresh timestamped entry at top".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "timestamp".into(),
            description: "Insert timestamped block at cursor".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-next".into(),
            description: "Add cursor at next match (select word first)".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-prev".into(),
            description: "Add cursor at previous match".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-all".into(),
            description: "Add cursors at all matching occurrences".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-lines".into(),
            description: "Add cursor on every line in selection".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-above".into(),
            description: "Add cursor on line above".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-below".into(),
            description: "Add cursor on line below".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "mc-clear".into(),
            description: "Collapse back to single cursor".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "help".into(),
            description: "Toggle keybindings help overlay".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "theme".into(),
            description: "Toggle dark / light in current theme family".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "theme next".into(),
            description: "Cycle to next theme preset".into(),
            needs_arg: false,
        },
        CommandCandidate {
            command: "theme prev".into(),
            description: "Cycle to previous theme preset".into(),
            needs_arg: false,
        },
    ];

    for &preset in ThemePreset::ALL {
        let active_tag = if preset == cfg.theme.preset {
            " (active)"
        } else {
            ""
        };
        out.push(CommandCandidate {
            command: format!("theme {}", preset.canonical_name()),
            description: format!("{}{active_tag}", preset.display_name()),
            needs_arg: false,
        });
    }

    out.push(CommandCandidate {
        command: "keymap next".into(),
        description: "Cycle to next keybind preset".into(),
        needs_arg: false,
    });
    out.push(CommandCandidate {
        command: "keymap prev".into(),
        description: "Cycle to previous keybind preset".into(),
        needs_arg: false,
    });

    for &preset in KeybindPreset::ALL {
        let active_tag = if preset == active_keymap {
            " (active)"
        } else {
            ""
        };
        out.push(CommandCandidate {
            command: format!("keymap {}", preset.canonical_name()),
            description: format!("{}{active_tag}", preset.display_name()),
            needs_arg: false,
        });
    }

    for usage in notes {
        let label = file_label(&usage.path);
        let desc = if usage.count > 0 {
            format!("Switch note ({}×)", usage.count)
        } else {
            "Switch note".into()
        };
        out.push(CommandCandidate {
            command: format!("note {label}"),
            description: desc,
            needs_arg: false,
        });
    }

    out
}

const MAX_FUZZY_FILES: usize = 2000;
const MAX_FUZZY_DEPTH: usize = 4;

fn is_searchable_note_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "txt" | "org" | "rst" | "toml" | "enc"
    )
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "target" | "node_modules" | "assets" | "__pycache__" | "dist" | "build"
        )
}

fn collect_files_recursive(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_FUZZY_DEPTH || out.len() >= MAX_FUZZY_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if !should_skip_dir(&name_str) {
                dirs.push(path);
            }
        } else if path.is_file() && !name_str.starts_with('.') && is_searchable_note_file(&path) {
            files.push(path);
        }
    }
    files.sort();
    dirs.sort();
    for f in files {
        if out.len() >= MAX_FUZZY_FILES {
            return;
        }
        out.push(f);
    }
    for d in dirs {
        collect_files_recursive(&d, depth + 1, out);
    }
}

/// Build the fuzzy file finder catalog covering `$XDG_DATA_HOME/agdelt/` (ranked by frequency/recency)
/// plus any recursive directories configured in `[document] search_dirs`.
/// Returns `(candidates, display_label -> absolute_path)`.
pub fn build_file_catalog(
    data_dir: &Path,
    extra_dirs: &[String],
    active_path: &Path,
    history: &FileHistory,
) -> (Vec<CommandCandidate>, HashMap<String, PathBuf>) {
    let mut candidates = Vec::new();
    let mut path_map = HashMap::new();
    let mut seen_norm: HashSet<PathBuf> = HashSet::new();
    let active_norm = normalize_path(active_path);

    // 1. Primary agdelt notes ranked by open frequency / recency
    let managed = history.top_files(data_dir, active_path, 200);
    for usage in managed {
        let p = PathBuf::from(&usage.path);
        let norm = normalize_path(&p);
        if !seen_norm.insert(norm.clone()) {
            continue;
        }
        let label = file_label(&usage.path);
        let is_secret = crate::crypto::is_secret_path(&p);
        let desc = if norm == active_norm {
            if is_secret {
                "active · secret".to_string()
            } else {
                "active".to_string()
            }
        } else if usage.count > 0 {
            if is_secret {
                format!("secret · {}×", usage.count)
            } else {
                format!("notes · {}×", usage.count)
            }
        } else if is_secret {
            "secret".to_string()
        } else {
            "notes".to_string()
        };
        path_map.insert(label.clone(), p);
        candidates.push(CommandCandidate {
            command: label,
            description: desc,
            needs_arg: false,
        });
    }

    // 2. Any extra nested files inside `data_dir` (e.g. subdirectories of `$XDG_DATA_HOME/agdelt/`)
    let mut nested_managed = Vec::new();
    collect_files_recursive(data_dir, 0, &mut nested_managed);
    for p in nested_managed {
        let norm = normalize_path(&p);
        if !seen_norm.insert(norm.clone()) {
            continue;
        }
        let rel = p
            .strip_prefix(data_dir)
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_else(|_| file_label(&norm.to_string_lossy()));
        let desc = if norm == active_norm {
            "active".to_string()
        } else {
            "notes".to_string()
        };
        path_map.insert(rel.clone(), p);
        candidates.push(CommandCandidate {
            command: rel,
            description: desc,
            needs_arg: false,
        });
    }

    // 3. User-configured extra search directories (`[document] search_dirs`)
    for raw_dir in extra_dirs {
        let trimmed = raw_dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let root = expand_tilde(trimmed);
        if !root.is_dir() {
            continue;
        }
        let root_tag = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed)
            .to_string();
        let mut found = Vec::new();
        collect_files_recursive(&root, 0, &mut found);
        for p in found {
            if candidates.len() >= MAX_FUZZY_FILES {
                break;
            }
            let norm = normalize_path(&p);
            if !seen_norm.insert(norm.clone()) {
                continue;
            }
            let rel = p
                .strip_prefix(&root)
                .map(|r| format!("{root_tag}/{}", r.to_string_lossy()))
                .unwrap_or_else(|_| file_label(&norm.to_string_lossy()));
            let desc = if norm == active_norm {
                "active".to_string()
            } else {
                trimmed.to_string()
            };
            path_map.insert(rel.clone(), p);
            candidates.push(CommandCandidate {
                command: rel,
                description: desc,
                needs_arg: false,
            });
        }
    }

    (candidates, path_map)
}

/// Filter and rank candidates using Emacs Orderless semantics:
/// - Space-separated terms match in **any order** (substring or flex-fuzzy subsequence).
/// - Terms prefixed with `!` exclude matching candidates (e.g., `theme !light`).
pub fn filter_orderless(query: &str, catalog: &[CommandCandidate]) -> Vec<ScoredCandidate> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return catalog
            .iter()
            .cloned()
            .map(|candidate| ScoredCandidate {
                candidate,
                score: 0,
                matched_chars: Vec::new(),
            })
            .collect();
    }

    let mut scored: Vec<(usize, ScoredCandidate)> = Vec::new();
    for (orig_idx, cand) in catalog.iter().enumerate() {
        if let Some((score, matched_chars)) = score_candidate(&terms, cand) {
            scored.push((
                orig_idx,
                ScoredCandidate {
                    candidate: cand.clone(),
                    score,
                    matched_chars,
                },
            ));
        }
    }

    scored.sort_by(|a, b| b.1.score.cmp(&a.1.score).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(_, s)| s).collect()
}

fn score_candidate(terms: &[&str], cand: &CommandCandidate) -> Option<(i32, Vec<usize>)> {
    let cmd_chars: Vec<char> = cand.command.chars().collect();
    let cmd_lower: Vec<char> = cmd_chars
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let cmd_lower_str: String = cmd_lower.iter().collect();
    let desc_lower_str = cand.description.to_ascii_lowercase();

    let mut total_score = 0i32;
    let mut matched = vec![false; cmd_chars.len()];

    for &raw_term in terms {
        if let Some(neg) = raw_term.strip_prefix('!') {
            if neg.is_empty() {
                continue;
            }
            let neg_lower = neg.to_ascii_lowercase();
            if cmd_lower_str.contains(&neg_lower) || desc_lower_str.contains(&neg_lower) {
                return None;
            }
            continue;
        }

        let term_lower: Vec<char> = raw_term.chars().map(|c| c.to_ascii_lowercase()).collect();
        if term_lower.is_empty() {
            continue;
        }

        // 1. Substring match in command name (highest priority)
        if let Some((start_idx, bonus)) = best_substring_match(&cmd_lower, &term_lower) {
            total_score += 120 + bonus;
            for slot in matched.iter_mut().skip(start_idx).take(term_lower.len()) {
                *slot = true;
            }
            continue;
        }

        // 2. Flex-fuzzy subsequence match in command name
        if let Some((fscore, indices)) = fuzzy_subsequence_match(&cmd_lower, &term_lower) {
            total_score += 55 + fscore;
            for idx in indices {
                if let Some(slot) = matched.get_mut(idx) {
                    *slot = true;
                }
            }
            continue;
        }

        // 3. Substring match in description
        let term_str: String = term_lower.iter().collect();
        if desc_lower_str.contains(&term_str) {
            total_score += 25;
            continue;
        }

        return None;
    }

    // Mild preference for exact command match & shorter concise commands
    let full_query = terms.join(" ").to_ascii_lowercase();
    if cmd_lower_str.trim() == full_query {
        total_score += 200;
    }
    total_score -= cmd_chars.len() as i32;

    let matched_chars: Vec<usize> = matched
        .into_iter()
        .enumerate()
        .filter_map(|(i, hit)| hit.then_some(i))
        .collect();
    Some((total_score, matched_chars))
}

fn is_boundary(prev: Option<char>) -> bool {
    matches!(prev, None | Some(' ' | '-' | '_' | '.' | '/'))
}

fn best_substring_match(haystack: &[char], needle: &[char]) -> Option<(usize, i32)> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let mut best: Option<(usize, i32)> = None;
    for start in 0..=(haystack.len() - needle.len()) {
        if haystack[start..start + needle.len()] == *needle {
            let mut bonus = 0;
            if start == 0 {
                bonus += 45;
            } else if is_boundary(haystack.get(start - 1).copied()) {
                bonus += 30;
            }
            if start + needle.len() == haystack.len()
                || is_boundary(haystack.get(start + needle.len()).copied())
            {
                bonus += 10;
            }
            if best.is_none_or(|(_, b)| bonus > b) {
                best = Some((start, bonus));
            }
        }
    }
    best
}

fn fuzzy_subsequence_match(haystack: &[char], needle: &[char]) -> Option<(i32, Vec<usize>)> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let mut indices = Vec::with_capacity(needle.len());
    let mut hi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for &nc in needle {
        let mut found = None;
        while hi < haystack.len() {
            if haystack[hi] == nc {
                found = Some(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
        let idx = found?;
        if idx == 0 {
            score += 20;
        } else if is_boundary(haystack.get(idx - 1).copied()) {
            score += 15;
        }
        if let Some(prev) = prev_match {
            if idx == prev + 1 {
                score += 12;
            } else {
                score -= ((idx - prev - 1) as i32).min(8);
            }
        }
        prev_match = Some(idx);
        indices.push(idx);
    }

    Some((score, indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orderless_matches_out_of_order_terms_fuzzy_and_negation() {
        let cfg = Config::default();
        let catalog = build_command_catalog(&cfg, KeybindPreset::AgdeltDefault, &[]);

        // Out-of-order multi-term match: "dark gruv" -> "theme gruvbox-dark"
        let res = filter_orderless("dark gruv", &catalog);
        assert!(!res.is_empty());
        assert_eq!(res[0].candidate.command, "theme gruvbox-dark");
        assert!(!res[0].matched_chars.is_empty());

        // Fuzzy subsequence: "ln" -> "linenums"
        let ln = filter_orderless("ln", &catalog);
        assert!(ln.iter().any(|r| r.candidate.command == "linenums"));

        // Negation: "theme !light" excludes all light presets
        let dark_only = filter_orderless("theme !light", &catalog);
        assert!(!dark_only.is_empty());
        assert!(
            dark_only
                .iter()
                .all(|r| !r.candidate.command.contains("light")
                    && !r.candidate.description.to_ascii_lowercase().contains("light"))
        );

        // Description match: "word" finds "wrap"
        let wrap = filter_orderless("word", &catalog);
        assert!(wrap.iter().any(|r| r.candidate.command == "wrap"));
    }

    #[test]
    fn empty_query_returns_full_catalog_in_order() {
        let cfg = Config::default();
        let catalog = build_command_catalog(&cfg, KeybindPreset::AgdeltDefault, &[]);
        let res = filter_orderless("", &catalog);
        assert_eq!(res.len(), catalog.len());
        assert_eq!(res[0].candidate.command, "save");
    }

    #[test]
    fn file_catalog_discovers_managed_and_extra_dirs_skipping_git_and_assets() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agdelt_fzf_test_{nanos}"));
        let data_dir = root.join("agdelt");
        let extra_dir = root.join("Notes");
        fs::create_dir_all(data_dir.join("assets")).unwrap();
        fs::create_dir_all(data_dir.join(".git")).unwrap();
        fs::create_dir_all(extra_dir.join("work")).unwrap();
        fs::create_dir_all(extra_dir.join("target")).unwrap();

        let scratch = data_dir.join("00-scratch.md");
        let ideas = data_dir.join("ideas.md");
        let plan = extra_dir.join("work/project-plan.md");
        fs::write(&scratch, "# scratch\n").unwrap();
        fs::write(&ideas, "# ideas\n").unwrap();
        fs::write(&plan, "# plan\n").unwrap();
        fs::write(data_dir.join("assets/img.png"), b"png").unwrap();
        fs::write(data_dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(extra_dir.join("target/ignored.md"), "skip me\n").unwrap();

        let hist = FileHistory::load(root.join("history.toml"));
        let (catalog, map) = build_file_catalog(
            &data_dir,
            &[extra_dir.to_string_lossy().into_owned()],
            &scratch,
            &hist,
        );
        assert!(catalog.iter().any(|c| c.command == "00-scratch.md"));
        assert!(catalog.iter().any(|c| c.command == "ideas.md"));
        assert!(catalog.iter().any(|c| c.command == "Notes/work/project-plan.md"));
        assert!(!catalog.iter().any(|c| c.command.contains("ignored.md")));
        assert!(!catalog.iter().any(|c| c.command.contains("HEAD")));
        assert_eq!(
            map.get("Notes/work/project-plan.md").map(PathBuf::as_path),
            Some(plan.as_path())
        );

        // Fuzzy query matches nested file out-of-order
        let hits = filter_orderless("plan work", &catalog);
        assert_eq!(hits[0].candidate.command, "Notes/work/project-plan.md");

        let _ = fs::remove_dir_all(&root);
    }
}
