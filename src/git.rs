use crate::config::{GitConfig, default_data_dir};
use chrono::Local;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DEFAULT_GITIGNORE: &str = "\
# agdelt temporary / OS files
*.tmp
*.agdelt-tmp
*.swp
*~
.DS_Store
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitCommitOutcome {
    /// Notes directory has no `.git` repository (and auto-init did not apply).
    NotARepo,
    /// Nothing changed relative to `HEAD` — skipped creating an empty commit.
    Clean,
    /// Created a new commit.
    Committed { short_hash: String, pushed_bg: bool },
}

fn repo_dir_for(doc_path: &Path) -> Result<PathBuf, String> {
    doc_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot resolve notes directory".to_string())
}

/// Returns true when `dir` is `$XDG_DATA_HOME/agdelt` (or a subdirectory of it).
/// Used as a safety guard so `auto_init` never runs `git init` inside unrelated folders like `~/` or `/tmp`.
fn is_managed_data_dir(dir: &Path) -> bool {
    let data = default_data_dir();
    if dir == data || dir.starts_with(&data) {
        return true;
    }
    if let (Ok(cd), Ok(c_data)) = (fs::canonicalize(dir), fs::canonicalize(&data)) {
        return cd == c_data || cd.starts_with(&c_data);
    }
    false
}

fn run_git(repo_dir: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "git binary not found on PATH".to_string()
            } else {
                format!("failed to run git: {e}")
            }
        })
}

fn ensure_gitignore(repo_dir: &Path) {
    let gi = repo_dir.join(".gitignore");
    if !gi.exists() {
        let _ = fs::write(&gi, DEFAULT_GITIGNORE);
    }
}

fn has_git_identity(repo_dir: &Path) -> bool {
    let name_ok = run_git(repo_dir, &["config", "--get", "user.name"])
        .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty());
    let email_ok = run_git(repo_dir, &["config", "--get", "user.email"])
        .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty());
    name_ok && email_ok
}

fn has_remote(repo_dir: &Path) -> bool {
    run_git(repo_dir, &["remote"])
        .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
}

fn spawn_background_push(repo_dir: &Path) -> bool {
    if !has_remote(repo_dir) {
        return false;
    }
    Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["push", "--quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Initialize a `.git` repository inside `doc_path`'s directory (with a clean `.gitignore`).
pub fn init_repo(doc_path: &Path) -> Result<String, String> {
    let repo_dir = repo_dir_for(doc_path)?;
    fs::create_dir_all(&repo_dir).map_err(|e| format!("create dir failed: {e}"))?;

    let already = repo_dir.join(".git").exists();
    if !already {
        let out = run_git(&repo_dir, &["init", "--quiet"])?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "git init failed".to_string()
            } else {
                err
            });
        }
    }
    ensure_gitignore(&repo_dir);

    if already {
        Ok(format!("git repo already exists in {}", repo_dir.display()))
    } else {
        Ok(format!(
            "Initialized git repo in {} (set [git] enabled = true in config.toml for auto-commits)",
            repo_dir.display()
        ))
    }
}

/// Stage and commit changes to `doc_path` (plus its `assets_dir` and `.gitignore`) inside its directory's
/// `.git` repository. Non-fatal by design; callers should log or display errors without blocking saves.
pub fn commit_note(
    doc_path: &Path,
    assets_dir: &str,
    cfg: &GitConfig,
    allow_auto_init: bool,
) -> Result<GitCommitOutcome, String> {
    let repo_dir = repo_dir_for(doc_path)?;
    if !repo_dir.join(".git").exists() {
        if allow_auto_init && cfg.auto_init && is_managed_data_dir(&repo_dir) {
            let _ = init_repo(doc_path)?;
        } else {
            return Ok(GitCommitOutcome::NotARepo);
        }
    }
    ensure_gitignore(&repo_dir);

    // Stage only the active note file, assets dir (if present), and .gitignore — never unrelated files.
    let mut stage_paths: Vec<String> = Vec::new();
    if let Some(fname) = doc_path.file_name().and_then(|s| s.to_str())
        && doc_path.exists()
    {
        stage_paths.push(fname.to_string());
    }
    if !assets_dir.trim().is_empty() && repo_dir.join(assets_dir).exists() {
        stage_paths.push(assets_dir.to_string());
    }
    if repo_dir.join(".gitignore").exists() {
        stage_paths.push(".gitignore".to_string());
    }
    if stage_paths.is_empty() {
        return Ok(GitCommitOutcome::Clean);
    }

    let mut add_args: Vec<&str> = Vec::with_capacity(stage_paths.len() + 2);
    add_args.push("add");
    add_args.push("--");
    for p in &stage_paths {
        add_args.push(p.as_str());
    }
    let add_out = run_git(&repo_dir, &add_args)?;
    if !add_out.status.success() {
        let err = String::from_utf8_lossy(&add_out.stderr).trim().to_string();
        return Err(format!("git add failed: {err}"));
    }

    // Check if anything is actually staged relative to HEAD (handles unborn HEAD too).
    let has_head = run_git(&repo_dir, &["rev-parse", "--verify", "HEAD"])
        .is_ok_and(|o| o.status.success());
    let nothing_staged = if has_head {
        run_git(&repo_dir, &["diff", "--cached", "--quiet"])?.status.success()
    } else {
        let st = run_git(&repo_dir, &["status", "--porcelain"])?;
        String::from_utf8_lossy(&st.stdout).trim().is_empty()
    };
    if nothing_staged {
        return Ok(GitCommitOutcome::Clean);
    }

    let fname = doc_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("00-scratch.md");
    let template = cfg.commit_message.replace("{file}", fname);
    let message = Local::now().format(&template).to_string();

    let commit_out = if has_git_identity(&repo_dir) {
        run_git(&repo_dir, &["commit", "--quiet", "-m", &message])?
    } else {
        run_git(
            &repo_dir,
            &[
                "-c",
                "user.name=agdelt",
                "-c",
                "user.email=agdelt@localhost",
                "commit",
                "--quiet",
                "-m",
                &message,
            ],
        )?
    };
    if !commit_out.status.success() {
        let err = String::from_utf8_lossy(&commit_out.stderr).trim().to_string();
        return Err(format!("git commit failed: {err}"));
    }

    let short_hash = run_git(&repo_dir, &["rev-parse", "--short", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ok".to_string());

    let pushed_bg = if cfg.auto_push {
        spawn_background_push(&repo_dir)
    } else {
        false
    };

    Ok(GitCommitOutcome::Committed {
        short_hash,
        pushed_bg,
    })
}

/// Compact one-line status summary for the status bar (`M-x git-status`).
pub fn repo_status_summary(doc_path: &Path) -> Result<String, String> {
    let repo_dir = repo_dir_for(doc_path)?;
    if !repo_dir.join(".git").exists() {
        return Ok("git: not initialized (run M-x git-init)".to_string());
    }

    let branch = run_git(&repo_dir, &["symbolic-ref", "--short", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "HEAD".to_string());

    let count = run_git(&repo_dir, &["rev-list", "--count", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "0".to_string());

    let porcelain = run_git(&repo_dir, &["status", "--porcelain"])?;
    let dirty_files = String::from_utf8_lossy(&porcelain.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    let state = if dirty_files == 0 {
        "clean".to_string()
    } else if dirty_files == 1 {
        "1 changed".to_string()
    } else {
        format!("{dirty_files} changed")
    };

    Ok(format!("git: {branch} · {count} commits · {state}"))
}

/// Compact summary of recent commits for the status bar (`M-x git-log`).
pub fn recent_log_summary(doc_path: &Path, max_entries: usize) -> Result<String, String> {
    let repo_dir = repo_dir_for(doc_path)?;
    if !repo_dir.join(".git").exists() {
        return Ok("git: not initialized (run M-x git-init)".to_string());
    }
    let n = max_entries.clamp(1, 10).to_string();
    let out = run_git(&repo_dir, &["log", "-n", &n, "--format=%h %s"])?;
    if !out.status.success() {
        return Ok("git: no commits yet".to_string());
    }
    let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        Ok("git: no commits yet".to_string())
    } else {
        Ok(format!("git log: {}", lines.join("  |  ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn init_commit_status_log_and_skip_empty_commits_work() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agdelt_git_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let note = dir.join("00-scratch.md");
        fs::write(&note, "# scratch\n\nFirst thought\n").unwrap();

        let cfg = GitConfig {
            enabled: true,
            auto_init: true,
            auto_commit_on_quit: true,
            auto_commit_on_save: false,
            commit_message: "agdelt: {file}".to_string(),
            auto_push: false,
        };

        // Outside XDG data dir, auto_init must refuse to initialize silently
        let before = commit_note(&note, "assets", &cfg, true).unwrap();
        assert_eq!(before, GitCommitOutcome::NotARepo);
        assert!(!dir.join(".git").exists());

        // Explicit init creates .git + .gitignore
        let msg = init_repo(&note).unwrap();
        assert!(msg.contains("Initialized git repo"));
        assert!(dir.join(".git").exists());
        assert!(dir.join(".gitignore").exists());

        // First commit succeeds
        let first = commit_note(&note, "assets", &cfg, false).unwrap();
        assert!(matches!(first, GitCommitOutcome::Committed { .. }));

        // Second commit with no changes returns Clean (no empty commit spam)
        let second = commit_note(&note, "assets", &cfg, false).unwrap();
        assert_eq!(second, GitCommitOutcome::Clean);

        // Status and log report clean repo with 1 commit
        let st = repo_status_summary(&note).unwrap();
        assert!(st.contains("1 commits"));
        assert!(st.contains("clean"));

        let log = recent_log_summary(&note, 3).unwrap();
        assert!(log.contains("agdelt: 00-scratch.md"));

        // Editing note + adding an asset commits both
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/shot.png"), b"png-bytes").unwrap();
        fs::write(&note, "# scratch\n\nSecond thought\n").unwrap();
        let third = commit_note(&note, "assets", &cfg, false).unwrap();
        assert!(matches!(third, GitCommitOutcome::Committed { .. }));
        let st2 = repo_status_summary(&note).unwrap();
        assert!(st2.contains("2 commits"));

        let _ = fs::remove_dir_all(&dir);
    }
}
