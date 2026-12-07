use crate::config::{DocumentConfig, default_data_dir, expand_tilde};
use chrono::Local;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const DEFAULT_SCRATCH_FILENAME: &str = "00-scratch.md";

/// Resolve the target scratch file path using the precedence:
/// 1. Explicit CLI path
/// 2. `AGDELT_SCRATCH_FILE` environment variable
/// 3. `document.file` in `config.toml`
/// 4. `$XDG_DATA_HOME/agdelt/00-scratch.md` (fallback `~/.local/share/agdelt/00-scratch.md`)
pub fn resolve_target_file(cli_file: Option<&Path>, cfg: &DocumentConfig) -> PathBuf {
    if let Some(p) = cli_file {
        return expand_tilde(&p.to_string_lossy());
    }
    if let Ok(env_file) = std::env::var("AGDELT_SCRATCH_FILE")
        && !env_file.trim().is_empty()
    {
        return expand_tilde(&env_file);
    }
    if let Some(cfg_file) = &cfg.file
        && !cfg_file.trim().is_empty()
    {
        return expand_tilde(cfg_file);
    }
    default_data_dir().join(DEFAULT_SCRATCH_FILENAME)
}

/// Manages loading, timestamped entry prepending, empty-entry pruning, and atomic saving
/// with 100% drop-in compatibility with the original `micro-scratch.sh` format.
#[derive(Debug, Clone)]
pub struct ScratchDocument {
    pub path: PathBuf,
    pub entry_rule: String,
    /// Whether this session prepended a fresh entry (as opposed to reopening at an existing cursor).
    pub prepended_entry: bool,
    /// Whether the file existed prior to opening.
    pub existed_on_disk: bool,
    /// Whether we have written to disk during this session.
    pub written_this_session: bool,
}

impl ScratchDocument {
    pub fn open(
        path: PathBuf,
        cfg: &DocumentConfig,
        prepend_new_entry: bool,
    ) -> std::io::Result<(Self, Vec<String>, usize)> {
        let existed_on_disk = path.exists();
        let existing_raw = if existed_on_disk {
            fs::read_to_string(&path)?
        } else {
            String::new()
        };

        let mut lines = split_lines(&existing_raw);

        // Ensure banner exists on line 1 (with two blank lines underneath, matching the script).
        let has_banner = lines.first().map(|l| l.as_str()) == Some(cfg.banner.as_str());
        if !has_banner {
            let mut prefixed = Vec::with_capacity(lines.len() + 3);
            prefixed.push(cfg.banner.clone());
            prefixed.push(String::new());
            prefixed.push(String::new());
            if !(lines.len() == 1 && lines[0].is_empty()) {
                prefixed.extend(lines);
            }
            lines = prefixed;
        } else {
            // Ensure at least 3 header lines exist (banner + 2 blank lines).
            while lines.len() < 3 {
                lines.push(String::new());
            }
        }

        let initial_line = if prepend_new_entry {
            let stamp = Local::now().format(&cfg.timestamp_format).to_string();
            let entry_lines = vec![
                cfg.entry_rule.clone(),
                stamp,
                String::new(),
                String::new(),
            ];
            let tail = lines.split_off(3);
            lines.extend(entry_lines);
            lines.extend(tail);
            // 0-indexed line 6 == 1-indexed line 7 (matching `micro +7`).
            6
        } else {
            6.min(lines.len().saturating_sub(1))
        };

        let doc = Self {
            path,
            entry_rule: cfg.entry_rule.clone(),
            prepended_entry: prepend_new_entry,
            existed_on_disk,
            written_this_session: false,
        };

        Ok((doc, lines, initial_line))
    }

    /// Save buffer atomically to disk via a temp file in the same directory + rename.
    pub fn save_lines(&mut self, lines: &[String]) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let content = join_lines(lines);
        atomic_write(&self.path, content.as_bytes())?;
        self.written_this_session = true;
        Ok(())
    }

    /// Perform the final save on quit:
    /// - If the top entry is empty (lines 6+ up to next rule are whitespace-only), prune it.
    /// - If nothing was ever written this session and the top entry is empty (and file already existed
    ///   with banner), avoid touching disk so file mtime is preserved!
    pub fn finalize_and_save(&mut self, lines: &[String]) -> std::io::Result<FinalizeOutcome> {
        let (final_lines, pruned) = if self.prepended_entry {
            prune_empty_top_entry(lines, &self.entry_rule)
        } else {
            (lines.to_vec(), false)
        };

        if pruned && !self.written_this_session && self.existed_on_disk {
            // User opened and closed without writing anything — leave file mtime untouched.
            return Ok(FinalizeOutcome::PrunedUntouched);
        }

        // If the file didn't exist before and the user typed nothing (only banner remains),
        // still avoid creating an empty stub file unless they actually wrote something.
        if pruned && !self.written_this_session && !self.existed_on_disk {
            return Ok(FinalizeOutcome::PrunedUntouched);
        }

        self.save_lines(&final_lines)?;
        if pruned {
            Ok(FinalizeOutcome::PrunedAndSaved)
        } else {
            Ok(FinalizeOutcome::Saved)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizeOutcome {
    Saved,
    PrunedAndSaved,
    PrunedUntouched,
}

/// Drops an empty top entry (0-indexed lines 3..end), matching the bash script:
/// - Line 4 (idx 3): rule (`────...`)
/// - Line 5 (idx 4): timestamp (`## ...`)
/// - Line 6..end (idx 5..end): entry body up to just before the next line starting with `────` (or EOF).
/// If all body lines are whitespace-only, remove lines `3..end`.
pub fn prune_empty_top_entry(lines: &[String], entry_rule: &str) -> (Vec<String>, bool) {
    if lines.len() < 5 {
        return (lines.to_vec(), false);
    }

    // Rule detection prefix: first 4 chars of entry_rule (e.g. "────"), or full rule if shorter.
    let rule_prefix: String = entry_rule.chars().take(4).collect();
    if rule_prefix.is_empty() || !lines[3].starts_with(&rule_prefix) {
        return (lines.to_vec(), false);
    }

    // Find next rule starting at 1-indexed line 5 (0-indexed idx 4) -> wait: in bash script:
    // `awk 'NR>=5 && /^────/ {print NR; exit}'` (NR 5 is 0-indexed 4, which is the timestamp line,
    // so the next rule is at idx >= 5 unless user deleted the timestamp).
    let end_idx = lines
        .iter()
        .enumerate()
        .skip(4)
        .find(|(_, line)| line.starts_with(&rule_prefix))
        .map(|(idx, _)| idx)
        .unwrap_or(lines.len());

    // Body is 0-indexed 5..end_idx (1-indexed 6..(end-1)).
    if end_idx > 5 {
        let body_is_empty = lines[5..end_idx]
            .iter()
            .all(|line| line.trim().is_empty());
        if body_is_empty {
            let mut out = Vec::with_capacity(lines.len().saturating_sub(end_idx - 3));
            out.extend_from_slice(&lines[..3]);
            out.extend_from_slice(&lines[end_idx..]);
            return (out, true);
        }
    }

    (lines.to_vec(), false)
}

pub fn split_lines(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = raw
        .split('\n')
        .map(|s| s.strip_suffix('\r').unwrap_or(s).to_string())
        .collect();
    // Avoid a phantom trailing empty line when the file ends with `\n`.
    if raw.ends_with('\n') && lines.len() > 1 {
        lines.pop();
    }
    lines
}

pub fn join_lines(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(DEFAULT_SCRATCH_FILENAME);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{nanos}.tmp"));

    let mut file = File::create(&tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);

    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("agdelt_test_{name}_{nanos}.md"))
    }

    #[test]
    fn prepends_banner_and_entry_and_prunes_when_empty() {
        let path = temp_file("empty_prune");
        let cfg = DocumentConfig::default();

        // Seed an existing file with one older entry
        let older = format!(
            "{}\n\n\n{}\n##  Sat 2026-12-05 10:00\n\nOlder note\n",
            cfg.banner, cfg.entry_rule
        );
        fs::write(&path, &older).unwrap();

        let (mut doc, lines, init_line) = ScratchDocument::open(path.clone(), &cfg, true).unwrap();
        assert_eq!(init_line, 6);
        assert_eq!(lines[0], cfg.banner);
        assert_eq!(lines[3], cfg.entry_rule);
        assert!(lines[4].starts_with("##  "));
        assert_eq!(lines[6], "");
        assert_eq!(lines[7], cfg.entry_rule);

        // Closing untouched should report PrunedUntouched and keep older content
        let outcome = doc.finalize_and_save(&lines).unwrap();
        assert_eq!(outcome, FinalizeOutcome::PrunedUntouched);
        assert_eq!(fs::read_to_string(&path).unwrap(), older);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn saves_non_empty_entry_and_prunes_if_cleared_after_autosave() {
        let path = temp_file("autosave_prune");
        let cfg = DocumentConfig::default();

        let older = format!(
            "{}\n\n\n{}\n##  Sat 2026-12-05 10:00\n\nKeep me\n",
            cfg.banner, cfg.entry_rule
        );
        fs::write(&path, &older).unwrap();

        let (mut doc, mut lines, _) = ScratchDocument::open(path.clone(), &cfg, true).unwrap();
        lines[6] = "Hello scratch!".to_string();
        doc.save_lines(&lines).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("Hello scratch!"));

        // Now user erases what they typed before quitting
        lines[6].clear();
        let outcome = doc.finalize_and_save(&lines).unwrap();
        assert_eq!(outcome, FinalizeOutcome::PrunedAndSaved);
        assert_eq!(fs::read_to_string(&path).unwrap(), older);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn carries_existing_content_without_banner_underneath() {
        let path = temp_file("no_banner");
        let cfg = DocumentConfig::default();
        fs::write(&path, "Legacy plain text\n").unwrap();

        let (mut doc, mut lines, init_line) =
            ScratchDocument::open(path.clone(), &cfg, true).unwrap();
        assert_eq!(init_line, 6);
        assert_eq!(lines[0], cfg.banner);
        lines[6] = "New note".to_string();
        let outcome = doc.finalize_and_save(&lines).unwrap();
        assert_eq!(outcome, FinalizeOutcome::Saved);

        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(&cfg.banner));
        assert!(saved.contains("New note"));
        assert!(saved.contains("Legacy plain text"));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn default_target_file_uses_agdelt_xdg_path() {
        let cfg = DocumentConfig::default();
        // Only test default fallback when AGDELT_SCRATCH_FILE isn't set in the test env.
        if std::env::var("AGDELT_SCRATCH_FILE").is_err() {
            let resolved = resolve_target_file(None, &cfg);
            assert!(
                resolved.ends_with(Path::new("agdelt").join(DEFAULT_SCRATCH_FILENAME)),
                "expected .../agdelt/00-scratch.md, got {}",
                resolved.display()
            );
        }
        let explicit = Path::new("/tmp/custom-note.md");
        assert_eq!(resolve_target_file(Some(explicit), &cfg), explicit);
    }
}
