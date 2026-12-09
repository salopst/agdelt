use crate::config::{default_data_dir, default_state_dir};
use crate::document::{DEFAULT_SCRATCH_FILENAME, atomic_write};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileUsage {
    pub path: String,
    pub count: u64,
    pub last_used: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct HistoryFile {
    #[serde(default)]
    files: Vec<FileUsage>,
}

/// Persistent open-frequency tracker stored in `$XDG_STATE_HOME/agdelt/history.toml`.
#[derive(Debug, Clone)]
pub struct FileHistory {
    store_path: PathBuf,
    entries: HashMap<PathBuf, (u64, u64)>,
}

impl FileHistory {
    pub fn default_store_path() -> PathBuf {
        default_state_dir().join("history.toml")
    }

    pub fn load_default() -> Self {
        Self::load(Self::default_store_path())
    }

    pub fn load(store_path: PathBuf) -> Self {
        let mut entries: HashMap<PathBuf, (u64, u64)> = HashMap::new();
        if let Ok(raw) = fs::read_to_string(&store_path)
            && let Ok(parsed) = toml::from_str::<HistoryFile>(&raw)
        {
            for item in parsed.files {
                if !item.path.is_empty() {
                    let key = normalize_path(Path::new(&item.path));
                    let slot = entries.entry(key).or_insert((0, 0));
                    slot.0 = slot.0.saturating_add(item.count);
                    slot.1 = slot.1.max(item.last_used);
                }
            }
        }
        Self {
            store_path,
            entries,
        }
    }

    pub fn record_open(&mut self, path: &Path) {
        let key = normalize_path(path);
        let now = unix_now();
        let entry = self.entries.entry(key).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = now;
        let _ = self.save();
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.store_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut files: Vec<FileUsage> = self
            .entries
            .iter()
            .map(|(p, &(count, last_used))| FileUsage {
                path: p.to_string_lossy().into_owned(),
                count,
                last_used,
            })
            .collect();
        files.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| b.last_used.cmp(&a.last_used))
                .then_with(|| a.path.cmp(&b.path))
        });
        let doc = HistoryFile { files };
        let body = toml::to_string_pretty(&doc).unwrap_or_default();
        atomic_write(&self.store_path, body.as_bytes())
    }

    /// Return up to `limit` notes files ranked by `(frequency DESC, recency DESC, name ASC)`.
    /// Always includes existing `*.md` files inside `data_dir` and the default `00-scratch.md`.
    pub fn top_files(&self, data_dir: &Path, current_file: &Path, limit: usize) -> Vec<FileUsage> {
        let mut combined: HashMap<PathBuf, (u64, u64)> = HashMap::new();

        // 1. Seed with tracked files that still exist (or match current/default)
        let default_note = normalize_path(&data_dir.join(DEFAULT_SCRATCH_FILENAME));
        let current_norm = normalize_path(current_file);
        for (path, &(count, last_used)) in &self.entries {
            if path.exists() || *path == current_norm || *path == default_note {
                combined.insert(path.clone(), (count, last_used));
            }
        }

        // 2. Discover any `.md` and `.md.enc` (secret) files in `data_dir`
        if let Ok(read_dir) = fs::read_dir(data_dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                if path.is_file() && is_managed_note_ext(&path) {
                    let norm = normalize_path(&path);
                    combined.entry(norm).or_insert((0, 0));
                }
            }
        }

        // 3. Always ensure default scratch & current file are selectable
        combined.entry(default_note).or_insert((0, 0));
        combined.entry(current_norm).or_insert((0, 0));

        let mut list: Vec<FileUsage> = combined
            .into_iter()
            .map(|(p, (count, last_used))| FileUsage {
                path: p.to_string_lossy().into_owned(),
                count,
                last_used,
            })
            .collect();

        list.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| b.last_used.cmp(&a.last_used))
                .then_with(|| file_label(&a.path).cmp(&file_label(&b.path)))
        });
        list.truncate(limit);
        list
    }

    /// Count managed `.md` and `.md.enc` files in `data_dir`.
    pub fn managed_note_count(data_dir: &Path) -> usize {
        let mut paths = Vec::new();
        if let Ok(read_dir) = fs::read_dir(data_dir) {
            for entry in read_dir.flatten() {
                let p = entry.path();
                if p.is_file() && is_managed_note_ext(&p) {
                    paths.push(normalize_path(&p));
                }
            }
        }
        paths.len()
    }
}

fn is_managed_note_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("enc"))
}

/// Sanitize a user-entered scratch note name into `<slug>.md`, preventing path traversal.
pub fn sanitize_note_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return None;
    }
    let stem = trimmed
        .strip_suffix(".md")
        .or_else(|| trimmed.strip_suffix(".MD"))
        .unwrap_or(trimmed)
        .trim();
    if stem.is_empty() {
        return None;
    }
    let mut slug = String::with_capacity(stem.len());
    let mut last_dash = false;
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
            slug.push(ch);
            last_dash = false;
        } else if (ch.is_whitespace() || ch == ':') && !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_matches(['-', '.']).to_string();
    if slug.is_empty() {
        return None;
    }
    Some(format!("{slug}.md"))
}

pub fn create_managed_note_path(raw_name: &str, max_files: usize) -> Result<PathBuf, String> {
    create_managed_note_path_in(&default_data_dir(), raw_name, max_files)
}

pub fn create_managed_secret_note_path(raw_name: &str, max_files: usize) -> Result<PathBuf, String> {
    let trimmed = raw_name
        .trim()
        .strip_suffix(".enc")
        .or_else(|| raw_name.trim().strip_suffix(".ENC"))
        .unwrap_or(raw_name.trim());
    let md_path = create_managed_note_path_in(&default_data_dir(), trimmed, max_files)?;
    let mut enc_name = md_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("secret.md")
        .to_string();
    enc_name.push_str(".enc");
    Ok(md_path.with_file_name(enc_name))
}

pub fn create_managed_note_path_in(
    data_dir: &Path,
    raw_name: &str,
    max_files: usize,
) -> Result<PathBuf, String> {
    let fname = sanitize_note_filename(raw_name)
        .ok_or_else(|| "Invalid note name (use letters, digits, -, _)".to_string())?;
    let target = data_dir.join(&fname);
    if !target.exists() && max_files > 0 {
        let count = FileHistory::managed_note_count(data_dir);
        if count >= max_files {
            return Err(format!(
                "Note limit reached ({count}/{max_files} files; raise document.max_files in config.toml)"
            ));
        }
    }
    Ok(target)
}

pub fn file_label(path_str: &str) -> String {
    Path::new(path_str)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path_str)
        .to_string()
}

pub fn normalize_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedFoldEntry {
    pub heading: String,
    /// 0-based occurrence index counted from the bottom of the file so prepending
    /// a new timestamped entry at the top on next launch never shifts existing folds.
    pub rev_occ: usize,
    /// `"folded"` or `"children"`.
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteViewState {
    #[serde(default)]
    pub folds: Vec<SavedFoldEntry>,
    #[serde(default)]
    pub show_all_images: bool,
    #[serde(default)]
    pub shown_image_targets: Vec<String>,
}

impl NoteViewState {
    pub fn is_empty(&self) -> bool {
        self.folds.is_empty() && !self.show_all_images && self.shown_image_targets.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredViewStateEntry {
    path: String,
    #[serde(default)]
    updated_at: u64,
    #[serde(flatten)]
    state: NoteViewState,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ViewStateFile {
    #[serde(default)]
    notes: Vec<StoredViewStateEntry>,
}

/// Persistent per-note fold & inline-image view state stored in `$XDG_STATE_HOME/agdelt/view_state.toml`.
/// Explicitly excludes narrowing (too disorienting across sessions) and skips encrypted `*.md.enc` notes.
#[derive(Debug, Clone)]
pub struct ViewStateStore {
    store_path: PathBuf,
    entries: HashMap<PathBuf, (u64, NoteViewState)>,
}

impl ViewStateStore {
    pub fn default_store_path() -> PathBuf {
        default_state_dir().join("view_state.toml")
    }

    pub fn load_default() -> Self {
        Self::load(Self::default_store_path())
    }

    pub fn load(store_path: PathBuf) -> Self {
        let mut entries = HashMap::new();
        if let Ok(raw) = fs::read_to_string(&store_path)
            && let Ok(parsed) = toml::from_str::<ViewStateFile>(&raw)
        {
            for item in parsed.notes {
                if !item.path.is_empty() && !item.state.is_empty() {
                    let key = normalize_path(Path::new(&item.path));
                    entries.insert(key, (item.updated_at, item.state));
                }
            }
        }
        Self {
            store_path,
            entries,
        }
    }

    pub fn get(&self, path: &Path) -> Option<&NoteViewState> {
        if crate::crypto::is_secret_path(path) {
            return None;
        }
        let key = normalize_path(path);
        self.entries.get(&key).map(|(_, st)| st)
    }

    pub fn update(&mut self, path: &Path, state: NoteViewState) {
        if crate::crypto::is_secret_path(path) {
            return;
        }
        let key = normalize_path(path);
        if state.is_empty() {
            if self.entries.remove(&key).is_some() {
                let _ = self.save();
            }
            return;
        }
        self.entries.insert(key, (unix_now(), state));
        let _ = self.save();
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.store_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut notes: Vec<StoredViewStateEntry> = self
            .entries
            .iter()
            .filter(|(_, (_, st))| !st.is_empty())
            .map(|(p, (ts, st))| StoredViewStateEntry {
                path: p.to_string_lossy().into_owned(),
                updated_at: *ts,
                state: st.clone(),
            })
            .collect();
        notes.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.path.cmp(&b.path)));
        notes.truncate(100);
        let doc = ViewStateFile { notes };
        let body = toml::to_string_pretty(&doc).unwrap_or_default();
        atomic_write(&self.store_path, body.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_top_five_by_frequency_and_discovers_data_dir_files() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agdelt_hist_{nanos}"));
        let data_dir = root.join("data");
        let store = root.join("history.toml");
        fs::create_dir_all(&data_dir).unwrap();

        let mut files = Vec::new();
        for name in [
            "00-scratch.md",
            "alpha.md",
            "beta.md",
            "gamma.md",
            "delta.md",
            "epsilon.md",
        ] {
            let p = data_dir.join(name);
            fs::write(&p, "note\n").unwrap();
            files.push(p);
        }

        let mut hist = FileHistory::load(store.clone());
        // Record varying open counts
        for _ in 0..5 {
            hist.record_open(&files[2]); // beta: 5
        }
        for _ in 0..3 {
            hist.record_open(&files[0]); // 00-scratch: 3
        }
        for _ in 0..2 {
            hist.record_open(&files[4]); // delta: 2
        }
        hist.record_open(&files[1]); // alpha: 1

        // Reload from disk to verify persistence
        let reloaded = FileHistory::load(store);
        let top = reloaded.top_files(&data_dir, &files[0], 5);
        assert_eq!(top.len(), 5);
        assert_eq!(file_label(&top[0].path), "beta.md");
        assert_eq!(top[0].count, 5);
        assert_eq!(file_label(&top[1].path), "00-scratch.md");
        assert_eq!(top[1].count, 3);
        assert_eq!(file_label(&top[2].path), "delta.md");
        assert_eq!(file_label(&top[3].path), "alpha.md");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sanitizes_note_names_and_enforces_max_files() {
        assert_eq!(
            sanitize_note_filename("Project Alpha"),
            Some("Project-Alpha.md".to_string())
        );
        assert_eq!(
            sanitize_note_filename("work.md"),
            Some("work.md".to_string())
        );
        assert_eq!(sanitize_note_filename("../escape"), None);
        assert_eq!(sanitize_note_filename("   "), None);

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data_dir = std::env::temp_dir().join(format!("agdelt_maxf_{nanos}"));
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("a.md"), "").unwrap();
        fs::write(data_dir.join("b.md"), "").unwrap();

        // Opening an existing file still works at the limit
        assert!(create_managed_note_path_in(&data_dir, "a", 2).is_ok());
        // Creating a 3rd file when max_files = 2 is rejected
        assert!(create_managed_note_path_in(&data_dir, "c", 2).is_err());

        let _ = fs::remove_dir_all(&data_dir);
    }
}
