use crate::config::{
    BackupConfig, DocumentConfig, default_backup_dir, default_data_dir, expand_tilde,
};
use chrono::Local;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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

/// Manages loading, timestamped entry prepending, empty-entry pruning, optional AEAD encryption,
/// and atomic saving with 100% drop-in compatibility with the original `micro-scratch.sh` format.
pub struct ScratchDocument {
    pub path: PathBuf,
    pub entry_rule: String,
    /// Whether this session prepended a fresh entry (as opposed to reopening at an existing cursor).
    pub prepended_entry: bool,
    /// Whether this buffer is a raw file (e.g., `config.toml`): no banner, no pruning, no quit backups.
    pub is_raw: bool,
    /// Whether we have written to disk during this session.
    pub written_this_session: bool,
    /// When `Some`, this note is encrypted at rest (`*.md.enc`) using Argon2id + ChaCha20-Poly1305.
    /// Plaintext quit backups are automatically skipped to prevent leaking secrets to disk.
    secret_key: Option<crate::crypto::SecretKey>,
}

impl ScratchDocument {
    pub fn is_secret(&self) -> bool {
        self.secret_key.is_some()
    }

    pub fn set_secret_key(&mut self, key: crate::crypto::SecretKey) {
        self.secret_key = Some(key);
    }

    /// Open a raw file (such as `config.toml`) without prepending a banner or timestamp entry.
    pub fn open_raw(path: PathBuf) -> std::io::Result<(Self, Vec<String>)> {
        let existing_raw = if path.exists() {
            fs::read_to_string(&path)?
        } else {
            String::new()
        };
        let lines = split_lines(&existing_raw);
        let doc = Self {
            path,
            entry_rule: String::new(),
            prepended_entry: false,
            is_raw: true,
            written_this_session: false,
            secret_key: None,
        };
        Ok((doc, lines))
    }

    /// Open (or create) an encrypted secret note (`*.md.enc`) with `passphrase`.
    pub fn open_secret(
        path: PathBuf,
        passphrase: &str,
        cfg: &DocumentConfig,
        prepend_new_entry: bool,
    ) -> Result<(Self, Vec<String>, usize), String> {
        let is_new = !path.exists()
            || fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(true);
        let (existing_raw, secret_key) = if is_new {
            let key = crate::crypto::SecretKey::from_new_passphrase(passphrase)?;
            (String::new(), key)
        } else {
            let blob = fs::read(&path).map_err(|e| format!("Read failed: {e}"))?;
            crate::crypto::decrypt_to_string(passphrase, &blob)?
        };

        let (lines, initial_line) = prepare_scratch_lines(&existing_raw, cfg, prepend_new_entry);
        let mut doc = Self {
            path,
            entry_rule: cfg.entry_rule.clone(),
            prepended_entry: prepend_new_entry,
            is_raw: false,
            written_this_session: false,
            secret_key: Some(secret_key),
        };
        if is_new {
            doc.save_lines(&lines)
                .map_err(|e| format!("Initial encrypted save failed: {e}"))?;
        }
        Ok((doc, lines, initial_line))
    }

    pub fn open(
        path: PathBuf,
        cfg: &DocumentConfig,
        prepend_new_entry: bool,
    ) -> std::io::Result<(Self, Vec<String>, usize)> {
        let existing_raw = if path.exists() {
            fs::read_to_string(&path)?
        } else {
            String::new()
        };

        let (lines, initial_line) = prepare_scratch_lines(&existing_raw, cfg, prepend_new_entry);

        let doc = Self {
            path,
            entry_rule: cfg.entry_rule.clone(),
            prepended_entry: prepend_new_entry,
            is_raw: false,
            written_this_session: false,
            secret_key: None,
        };

        Ok((doc, lines, initial_line))
    }

    /// Save buffer atomically to disk via a temp file in the same directory + rename.
    /// Encrypted notes are always encrypted with a fresh random nonce and written `0600`.
    pub fn save_lines(&mut self, lines: &[String]) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let content = join_lines(lines);
        if let Some(key) = &self.secret_key {
            let blob = crate::crypto::encrypt_bytes(key, content.as_bytes())
                .map_err(std::io::Error::other)?;
            atomic_write_with_mode(&self.path, &blob, true)?;
        } else {
            atomic_write(&self.path, content.as_bytes())?;
        }
        self.written_this_session = true;
        Ok(())
    }

    /// Perform the final save on quit:
    /// - If the top entry is empty (lines 6+ up to next rule are whitespace-only), prune it.
    /// - If nothing was ever written this session and the top entry is empty (and file already existed
    ///   with banner), avoid touching disk so file mtime is preserved!
    #[allow(dead_code)]
    pub fn finalize_and_save(&mut self, lines: &[String]) -> std::io::Result<FinalizeOutcome> {
        let (outcome, _) = self.finalize_and_save_inner(lines)?;
        Ok(outcome)
    }

    /// Perform the final save on quit and, if the document was actually saved (and not raw),
    /// write a timestamped backup and apply the configured retention policy.
    /// Backup failures are returned as a non-fatal warning string so they never abort saving.
    pub fn finalize_with_backup(
        &mut self,
        lines: &[String],
        backup_cfg: &BackupConfig,
    ) -> std::io::Result<(FinalizeOutcome, Option<String>)> {
        let (outcome, final_lines) = self.finalize_and_save_inner(lines)?;
        let mut backup_warning = None;
        // Never write plaintext quit backups for encrypted secret notes!
        if !self.is_raw
            && !self.is_secret()
            && backup_cfg.enabled
            && matches!(
                outcome,
                FinalizeOutcome::Saved | FinalizeOutcome::PrunedAndSaved
            )
            && let Err(e) = create_backup(&self.path, &final_lines, backup_cfg)
        {
            backup_warning = Some(format!("backup warning: {e}"));
        }
        Ok((outcome, backup_warning))
    }

    fn finalize_and_save_inner(
        &mut self,
        lines: &[String],
    ) -> std::io::Result<(FinalizeOutcome, Vec<String>)> {
        if self.is_raw {
            self.save_lines(lines)?;
            return Ok((FinalizeOutcome::Saved, lines.to_vec()));
        }

        let (final_lines, pruned) = if self.prepended_entry {
            prune_empty_top_entry(lines, &self.entry_rule)
        } else {
            (lines.to_vec(), false)
        };

        if pruned && !self.written_this_session {
            // User opened and closed without writing anything — leave disk/mtime untouched.
            return Ok((FinalizeOutcome::PrunedUntouched, final_lines));
        }

        self.save_lines(&final_lines)?;
        let outcome = if pruned {
            FinalizeOutcome::PrunedAndSaved
        } else {
            FinalizeOutcome::Saved
        };
        Ok((outcome, final_lines))
    }
}

/// Resolve the backup directory from config (`backups.dir`) or `$XDG_STATE_HOME/agdelt/backups`.
pub fn resolve_backup_dir(cfg: &BackupConfig) -> PathBuf {
    if let Some(dir) = &cfg.dir
        && !dir.trim().is_empty()
    {
        return expand_tilde(dir);
    }
    default_backup_dir()
}

/// Write a timestamped atomic backup for `source_path` and apply retention pruning.
pub fn create_backup(
    source_path: &Path,
    lines: &[String],
    cfg: &BackupConfig,
) -> std::io::Result<PathBuf> {
    let backup_dir = resolve_backup_dir(cfg);
    fs::create_dir_all(&backup_dir)?;

    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("00-scratch");
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("md");

    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let backup_path = next_backup_path(&backup_dir, stem, ext, &stamp);
    let content = join_lines(lines);
    atomic_write(&backup_path, content.as_bytes())?;

    let _ = prune_backups_at(
        &backup_dir,
        stem,
        ext,
        cfg.max_count,
        cfg.max_age_days,
        SystemTime::now(),
    );
    Ok(backup_path)
}

fn next_backup_path(dir: &Path, stem: &str, ext: &str, stamp: &str) -> PathBuf {
    let first = dir.join(format!("{stem}-{stamp}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 1u32..10_000 {
        let candidate = dir.join(format!("{stem}-{stamp}-{n}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{stamp}-{}.{}", std::process::id(), ext))
}

/// Parse `<stem>-YYYYMMDD-HHMMSS[-N].<ext>` and return a sortable `(YYYYMMDD-HHMMSS, N)` key.
fn parse_backup_key(file_name: &str, stem: &str, ext: &str) -> Option<(String, u32)> {
    let prefix = format!("{stem}-");
    let suffix = format!(".{ext}");
    let middle = file_name.strip_prefix(&prefix)?.strip_suffix(&suffix)?;

    let (stamp, seq) = if middle.len() == 15 {
        (middle, 0u32)
    } else if middle.len() > 16 && middle.as_bytes().get(15) == Some(&b'-') {
        let seq = middle[16..].parse::<u32>().ok()?;
        (&middle[..15], seq)
    } else {
        return None;
    };

    let bytes = stamp.as_bytes();
    if bytes.len() != 15 || bytes[8] != b'-' {
        return None;
    }
    if !bytes[..8].iter().all(u8::is_ascii_digit) || !bytes[9..].iter().all(u8::is_ascii_digit) {
        return None;
    }

    Some((stamp.to_string(), seq))
}

fn prune_backups_at(
    dir: &Path,
    stem: &str,
    ext: &str,
    max_count: usize,
    max_age_days: u64,
    now: SystemTime,
) -> std::io::Result<usize> {
    if max_count == 0 && max_age_days == 0 {
        return Ok(0);
    }

    let max_age = if max_age_days > 0 {
        Some(Duration::from_secs(max_age_days.saturating_mul(86_400)))
    } else {
        None
    };

    let mut matching: Vec<(String, u32, Option<SystemTime>, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((stamp, seq)) = parse_backup_key(name, stem, ext) else {
            continue;
        };
        let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
        matching.push((stamp, seq, mtime, path));
    }

    let mut removed = 0usize;
    let mut survivors = Vec::with_capacity(matching.len());

    // 1. Age-based pruning
    for item in matching {
        let expired = if let (Some(limit), Some(mtime)) = (max_age, item.2) {
            now.duration_since(mtime).is_ok_and(|age| age > limit)
        } else {
            false
        };
        if expired {
            if fs::remove_file(&item.3).is_ok() {
                removed += 1;
            }
        } else {
            survivors.push(item);
        }
    }

    // 2. Count-based pruning (sort newest first)
    if max_count > 0 && survivors.len() > max_count {
        survivors.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        for item in survivors.into_iter().skip(max_count) {
            if fs::remove_file(&item.3).is_ok() {
                removed += 1;
            }
        }
    }

    Ok(removed)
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

fn prepare_scratch_lines(
    existing_raw: &str,
    cfg: &DocumentConfig,
    prepend_new_entry: bool,
) -> (Vec<String>, usize) {
    let mut lines = split_lines(existing_raw);

    // Ensure banner exists on line 1 (with two blank lines underneath, matching the script).
    // If an existing note still uses the legacy unprefixed default banner, upgrade it in place
    // instead of prepending a duplicate banner.
    let first_line = lines.first().map(|l| l.as_str());
    let is_legacy_banner = cfg.banner == crate::config::DEFAULT_BANNER
        && first_line == Some(crate::config::LEGACY_DEFAULT_BANNER);
    let has_banner = first_line == Some(cfg.banner.as_str()) || is_legacy_banner;
    if is_legacy_banner {
        lines[0] = cfg.banner.clone();
    }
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
        6
    } else {
        6.min(lines.len().saturating_sub(1))
    };

    (lines, initial_line)
}

pub(crate) fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    atomic_write_with_mode(target, bytes, false)
}

fn atomic_write_with_mode(target: &Path, bytes: &[u8], private_mode: bool) -> std::io::Result<()> {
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

    let mut file = if private_mode {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp_path)?
        }
        #[cfg(not(unix))]
        {
            File::create(&tmp_path)?
        }
    } else {
        File::create(&tmp_path)?
    };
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
    fn upgrades_legacy_unprefixed_banner_in_place_without_duplicating() {
        let path = temp_file("legacy_banner");
        let cfg = DocumentConfig::default();
        let legacy = format!(
            "{}\n\n\n{}\n##  Mon 2026-12-07 20:00\n\nExisting note\n",
            crate::config::LEGACY_DEFAULT_BANNER,
            cfg.entry_rule
        );
        fs::write(&path, &legacy).unwrap();

        let (mut doc, mut lines, init_line) =
            ScratchDocument::open(path.clone(), &cfg, true).unwrap();
        assert_eq!(init_line, 6);
        assert_eq!(lines[0], cfg.banner);
        assert!(lines[0].starts_with("# "));
        assert!(
            !lines
                .iter()
                .any(|l| l == crate::config::LEGACY_DEFAULT_BANNER),
            "legacy banner should be upgraded in place, not duplicated"
        );
        lines[6] = "Fresh note".to_string();
        let outcome = doc.finalize_and_save(&lines).unwrap();
        assert_eq!(outcome, FinalizeOutcome::Saved);

        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(&cfg.banner));
        assert!(saved.contains("Fresh note"));
        assert!(saved.contains("Existing note"));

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

    #[test]
    fn quit_backup_runs_on_save_skips_when_untouched_and_prunes_per_stem() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agdelt_backup_test_{nanos}"));
        let backup_dir = root.join("backups");
        fs::create_dir_all(&root).unwrap();

        let notes_path = root.join("00-scratch.md");
        let cfg = DocumentConfig::default();
        let backup_cfg = BackupConfig {
            enabled: true,
            dir: Some(backup_dir.to_string_lossy().into_owned()),
            max_count: 2,
            max_age_days: 30,
        };

        // 1. Opening and closing untouched should NOT create a backup
        let (mut doc, lines, _) = ScratchDocument::open(notes_path.clone(), &cfg, true).unwrap();
        let (outcome, warn) = doc.finalize_with_backup(&lines, &backup_cfg).unwrap();
        assert_eq!(outcome, FinalizeOutcome::PrunedUntouched);
        assert!(warn.is_none());
        assert!(!backup_dir.exists());

        // 2. Saving a real note creates a backup; 3 saves with max_count=2 keeps 2 newest
        for i in 1..=3 {
            let (mut doc, mut lines, _) =
                ScratchDocument::open(notes_path.clone(), &cfg, true).unwrap();
            lines[6] = format!("Thought #{i}");
            let (outcome, warn) = doc.finalize_with_backup(&lines, &backup_cfg).unwrap();
            assert_eq!(outcome, FinalizeOutcome::Saved);
            assert!(warn.is_none());
        }

        // Seed an unrelated stem's backup that must NOT be pruned by 00-scratch retention
        let other = backup_dir.join("00-scratch-work-20200101-000000.md");
        fs::write(&other, "keep me\n").unwrap();
        let _ = prune_backups_at(&backup_dir, "00-scratch", "md", 2, 30, SystemTime::now()).unwrap();

        let entries: Vec<String> = fs::read_dir(&backup_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        let scratch_backups: Vec<&String> = entries
            .iter()
            .filter(|n| parse_backup_key(n, "00-scratch", "md").is_some())
            .collect();
        assert_eq!(scratch_backups.len(), 2);
        assert!(other.exists(), "different stem backup must be preserved");

        // 3. Age pruning removes backups older than max_age_days when `now` advances
        let future = SystemTime::now() + Duration::from_secs(31 * 86_400);
        let removed = prune_backups_at(&backup_dir, "00-scratch", "md", 0, 30, future).unwrap();
        assert_eq!(removed, 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn backup_key_parser_enforces_exact_stem_and_timestamp() {
        assert_eq!(
            parse_backup_key("00-scratch-20261207-081530.md", "00-scratch", "md"),
            Some(("20261207-081530".to_string(), 0))
        );
        assert_eq!(
            parse_backup_key("00-scratch-20261207-081530-2.md", "00-scratch", "md"),
            Some(("20261207-081530".to_string(), 2))
        );
        assert_eq!(
            parse_backup_key("00-scratch-work-20261207-081530.md", "00-scratch", "md"),
            None
        );
        assert_eq!(
            parse_backup_key("00-scratch-notes.md", "00-scratch", "md"),
            None
        );
    }

    #[test]
    fn secret_note_encrypts_at_rest_skips_plaintext_backups_and_roundtrips() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agdelt_secret_test_{nanos}"));
        let backup_dir = root.join("backups");
        fs::create_dir_all(&root).unwrap();

        let secret_path = root.join("api-keys.md.enc");
        let cfg = DocumentConfig::default();
        let backup_cfg = BackupConfig {
            enabled: true,
            dir: Some(backup_dir.to_string_lossy().into_owned()),
            max_count: 10,
            max_age_days: 30,
        };

        // 1. Create a brand-new encrypted note
        let (mut doc, mut lines, init_line) =
            ScratchDocument::open_secret(secret_path.clone(), "my-secret-pass", &cfg, true)
                .unwrap();
        assert!(doc.is_secret());
        assert_eq!(init_line, 6);
        lines[6] = "OPENAI_API_KEY=sk-super-secret-value".to_string();

        // 2. Finalize with backups enabled: must encrypt on disk AND write ZERO plaintext backups!
        let (outcome, warn) = doc.finalize_with_backup(&lines, &backup_cfg).unwrap();
        assert_eq!(outcome, FinalizeOutcome::Saved);
        assert!(warn.is_none());
        assert!(
            !backup_dir.exists(),
            "plaintext backup directory must never be created for secret notes"
        );

        // 3. Raw bytes on disk must start with AGDELT01 and must NOT contain plaintext secret
        let raw_bytes = fs::read(&secret_path).unwrap();
        assert_eq!(&raw_bytes[..8], crate::crypto::MAGIC);
        assert!(
            !String::from_utf8_lossy(&raw_bytes).contains("sk-super-secret-value"),
            "plaintext secret must never appear on disk"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&secret_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // 4. Wrong passphrase fails cleanly; right passphrase recovers exact secret
        assert!(ScratchDocument::open_secret(secret_path.clone(), "wrong", &cfg, false).is_err());
        let (_doc2, lines2, _) =
            ScratchDocument::open_secret(secret_path.clone(), "my-secret-pass", &cfg, false)
                .unwrap();
        assert!(lines2.iter().any(|l| l == "OPENAI_API_KEY=sk-super-secret-value"));

        let _ = fs::remove_dir_all(&root);
    }
}
