use crate::config::{Config, KeybindPreset, ThemePreset};
use crate::history::{FileUsage, file_label};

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
            description: "Jump to line number".into(),
            needs_arg: true,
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
}
