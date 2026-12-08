use crate::config::BabelConfig;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const RESULTS_MARKER_PREFIX: &str = "<!-- results";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// Line index of the opening fence (` ```lang `).
    pub start_line: usize,
    /// Line index of the closing fence (` ``` `).
    pub end_line: usize,
    /// Normalized lowercase language tag (e.g. `"python"`, `"bash"`, `"calc"`).
    pub language: String,
    /// Raw source code between the opening and closing fences.
    pub code: String,
    /// Inclusive line range `(first_line, last_line)` of an existing `<!-- results -->`
    /// block immediately following this fence (including any single separating blank line).
    pub existing_results: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockLookup {
    Found(CodeBlock),
    NotInBlock,
    UnclosedFence,
    InsideResultsBlock,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskLevel {
    /// Evaluated purely in-process by agdelt's safe math evaluator (no OS process spawned).
    PureInProcess,
    /// Spawns a local interpreter; no obvious system-touching or destructive patterns detected.
    Standard,
    /// Spawns a local interpreter and contains patterns that may touch files, network, shell, or privileges.
    Elevated(Vec<String>),
}

impl RiskLevel {
    pub fn is_elevated(&self) -> bool {
        matches!(self, Self::Elevated(_))
    }

    pub fn reasons(&self) -> &[String] {
        match self {
            Self::Elevated(r) => r.as_slice(),
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BabelOutcome {
    pub language: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub elapsed_ms: u128,
    pub timed_out: bool,
    pub truncated: bool,
    pub error: Option<String>,
}

impl BabelOutcome {
    pub fn is_success(&self) -> bool {
        !self.timed_out && self.error.is_none() && self.exit_code == Some(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunnerSpec {
    InProcessCalc,
    Subprocess {
        program: &'static str,
        args: &'static [&'static str],
        pass_via_arg: bool,
    },
}

fn resolve_runner(lang: &str) -> Option<RunnerSpec> {
    match lang.trim().to_ascii_lowercase().as_str() {
        "calc" | "math" | "expr" => Some(RunnerSpec::InProcessCalc),
        "sh" | "shell" => Some(RunnerSpec::Subprocess {
            program: "sh",
            args: &[],
            pass_via_arg: false,
        }),
        "bash" => Some(RunnerSpec::Subprocess {
            program: "bash",
            args: &[],
            pass_via_arg: false,
        }),
        "zsh" => Some(RunnerSpec::Subprocess {
            program: "zsh",
            args: &[],
            pass_via_arg: false,
        }),
        "python" | "py" | "python3" => Some(RunnerSpec::Subprocess {
            program: "python3",
            args: &["-"],
            pass_via_arg: false,
        }),
        "js" | "javascript" | "node" => Some(RunnerSpec::Subprocess {
            program: "node",
            args: &[],
            pass_via_arg: false,
        }),
        "ruby" | "rb" => Some(RunnerSpec::Subprocess {
            program: "ruby",
            args: &[],
            pass_via_arg: false,
        }),
        "perl" | "pl" => Some(RunnerSpec::Subprocess {
            program: "perl",
            args: &[],
            pass_via_arg: false,
        }),
        "lua" => Some(RunnerSpec::Subprocess {
            program: "lua",
            args: &["-"],
            pass_via_arg: false,
        }),
        "bc" => Some(RunnerSpec::Subprocess {
            program: "bc",
            args: &["-l"],
            pass_via_arg: false,
        }),
        "awk" => Some(RunnerSpec::Subprocess {
            program: "awk",
            args: &[],
            pass_via_arg: true,
        }),
        "jq" => Some(RunnerSpec::Subprocess {
            program: "jq",
            args: &["-n"],
            pass_via_arg: true,
        }),
        "php" => Some(RunnerSpec::Subprocess {
            program: "php",
            args: &[],
            pass_via_arg: false,
        }),
        "r" => Some(RunnerSpec::Subprocess {
            program: "Rscript",
            args: &["-"],
            pass_via_arg: false,
        }),
        _ => None,
    }
}

pub fn supported_languages_summary() -> &'static str {
    "calc/math, sh/bash/zsh, python/py, js/node, ruby, perl, lua, bc, awk, jq, php, r"
}

pub fn runner_display_name(lang: &str) -> Option<&'static str> {
    match resolve_runner(lang)? {
        RunnerSpec::InProcessCalc => Some("built-in math evaluator (in-process)"),
        RunnerSpec::Subprocess { program, .. } => Some(program),
    }
}

pub fn is_language_allowed(lang: &str, cfg: &BabelConfig) -> bool {
    let norm = lang.trim().to_ascii_lowercase();
    if resolve_runner(&norm).is_none() {
        return false;
    }
    if cfg.allowed_languages.is_empty() {
        return true;
    }
    cfg.allowed_languages
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(&norm))
}

/// Locate the fenced code block containing `cursor_line` (opening fence, body, or closing fence).
pub fn find_code_block_at_line(lines: &[String], cursor_line: usize) -> BlockLookup {
    if cursor_line >= lines.len() {
        return BlockLookup::NotInBlock;
    }

    let mut active: Option<(usize, u8, usize, String)> = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some((start_line, marker, marker_len, ref lang)) = active {
            if is_closing_fence(line, marker, marker_len) {
                let end_line = idx;
                if cursor_line >= start_line && cursor_line <= end_line {
                    // Reject executing an auto-generated results fence itself.
                    if start_line > 0 && is_results_marker_line(&lines[start_line - 1]) {
                        return BlockLookup::InsideResultsBlock;
                    }
                    let code = if start_line + 1 < end_line {
                        lines[start_line + 1..end_line].join("\n")
                    } else {
                        String::new()
                    };
                    let existing_results = find_following_results(lines, end_line);
                    return BlockLookup::Found(CodeBlock {
                        start_line,
                        end_line,
                        language: lang.clone(),
                        code,
                        existing_results,
                    });
                }
                active = None;
            }
        } else if let Some((marker, marker_len, lang)) = parse_opening_fence(line) {
            active = Some((idx, marker, marker_len, lang));
        }
    }

    if let Some((start_line, _, _, _)) = active
        && cursor_line >= start_line
    {
        return BlockLookup::UnclosedFence;
    }

    BlockLookup::NotInBlock
}

fn find_following_results(lines: &[String], block_end_line: usize) -> Option<(usize, usize)> {
    let first_after = block_end_line + 1;
    if first_after >= lines.len() {
        return None;
    }
    let mut marker_idx = first_after;
    // Allow at most one blank line between closing fence and `<!-- results... -->`.
    if lines[marker_idx].trim().is_empty() {
        marker_idx += 1;
        if marker_idx >= lines.len() {
            return None;
        }
    }
    if !is_results_marker_line(&lines[marker_idx]) {
        return None;
    }

    // Consume the fenced output block immediately below the marker if present.
    let mut end_idx = marker_idx;
    if marker_idx + 1 < lines.len()
        && let Some((marker, marker_len, _)) = parse_opening_fence(&lines[marker_idx + 1])
    {
        end_idx = marker_idx + 1;
        for (i, line) in lines.iter().enumerate().skip(marker_idx + 2) {
            end_idx = i;
            if is_closing_fence(line, marker, marker_len) {
                break;
            }
        }
    }
    Some((first_after, end_idx))
}

fn is_results_marker_line(line: &str) -> bool {
    let t = line.trim();
    t.starts_with(RESULTS_MARKER_PREFIX) && t.ends_with("-->")
}

fn parse_opening_fence(line: &str) -> Option<(u8, usize, String)> {
    let trimmed = line.trim_start();
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let marker_len = trimmed.bytes().take_while(|&b| b == first).count();
    if marker_len < 3 {
        return None;
    }
    let info = &trimmed[marker_len..];
    if first == b'`' && info.contains('`') {
        return None;
    }
    let tag = info
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{' || c == ';')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    Some((first, marker_len, tag))
}

fn is_closing_fence(line: &str, marker: u8, min_len: usize) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed.bytes().take_while(|&b| b == marker).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

/// Inspect `(language, code)` for potentially destructive or system-touching operations.
/// Used to highlight warnings in the confirmation dialog and enforce `confirm_system_access`.
pub fn assess_risk(lang: &str, code: &str) -> RiskLevel {
    if matches!(resolve_runner(lang), Some(RunnerSpec::InProcessCalc)) {
        return RiskLevel::PureInProcess;
    }

    let is_shell = matches!(
        lang.trim().to_ascii_lowercase().as_str(),
        "sh" | "shell" | "bash" | "zsh"
    );

    let mut reasons: Vec<String> = Vec::new();
    let mut push_reason = |label: &str| {
        if !reasons.iter().any(|r| r == label) {
            reasons.push(label.to_string());
        }
    };

    for raw_line in code.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();

        // 1. Privileged / destructive commands
        for (pat, label) in [
            ("sudo", "privilege escalation (sudo)"),
            ("doas", "privilege escalation (doas)"),
            ("rm ", "file deletion (rm)"),
            ("rm\t", "file deletion (rm)"),
            ("rmdir", "directory deletion (rmdir)"),
            ("shred", "file destruction (shred)"),
            ("mkfs", "disk formatting (mkfs)"),
            ("dd ", "raw disk I/O (dd)"),
            ("chmod", "permission change (chmod)"),
            ("chown", "ownership change (chown)"),
            ("systemctl", "system service control (systemctl)"),
            ("shutdown", "system power control (shutdown)"),
            ("reboot", "system power control (reboot)"),
            ("kill ", "process termination (kill)"),
            ("pkill", "process termination (pkill)"),
            ("killall", "process termination (killall)"),
        ] {
            if contains_command_or_token(&lower, pat) {
                push_reason(label);
            }
        }

        // 2. Network / remote access
        for (pat, label) in [
            ("curl", "network request (curl)"),
            ("wget", "network request (wget)"),
            ("http://", "network URL (http://)"),
            ("https://", "network URL (https://)"),
            ("ssh ", "remote shell (ssh)"),
            ("scp ", "remote copy (scp)"),
            ("rsync", "remote/file sync (rsync)"),
            ("netcat", "network socket (netcat)"),
            ("nc ", "network socket (nc)"),
            ("urllib", "network module (urllib)"),
            ("requests", "network module (requests)"),
            ("httpx", "network module (httpx)"),
            ("fetch(", "network request (fetch)"),
            ("socket", "network socket"),
            ("http.client", "network module (http.client)"),
        ] {
            if lower.contains(pat) {
                push_reason(label);
            }
        }

        // 3. Subprocesses / dynamic execution / filesystem mutation
        for (pat, label) in [
            ("subprocess", "subprocess execution"),
            ("os.system", "shell command (os.system)"),
            ("os.popen", "shell command (os.popen)"),
            ("child_process", "subprocess execution (child_process)"),
            ("shutil", "filesystem operations (shutil)"),
            ("os.remove", "file deletion (os.remove)"),
            ("os.unlink", "file deletion (os.unlink)"),
            ("fs.write", "filesystem write (fs.write)"),
            ("fs.rm", "file deletion (fs.rm)"),
            ("fs.unlink", "file deletion (fs.unlink)"),
            ("open(", "filesystem I/O (open)"),
            ("path(", "filesystem access (Path)"),
            ("eval(", "dynamic code evaluation (eval)"),
            ("exec(", "dynamic code execution (exec)"),
            ("system(", "shell command (system)"),
            ("tee ", "filesystem write (tee)"),
            ("mv ", "file move (mv)"),
            ("cp ", "file copy (cp)"),
            ("mkdir", "directory creation (mkdir)"),
            ("touch ", "file creation (touch)"),
            ("ln ", "symlink/link creation (ln)"),
            ("/etc/", "system path (/etc/)"),
            ("/dev/", "device path (/dev/)"),
            ("/proc/", "system path (/proc/)"),
            ("~/", "home directory path (~/)"),
        ] {
            if contains_command_or_token(&lower, pat) {
                push_reason(label);
            }
        }

        // 4. Shell redirections and command substitution (ignoring `$((...))` arithmetic expansion)
        if is_shell {
            if trimmed.contains(">>") || has_shell_redirect(trimmed) {
                push_reason("shell output redirection (>)");
            }
            if has_shell_command_subst(trimmed) || trimmed.contains('`') {
                push_reason("shell command substitution");
            }
        }

        // 5. Environment / secrets access
        for (pat, label) in [
            ("os.environ", "environment variables (os.environ)"),
            ("process.env", "environment variables (process.env)"),
            ("printenv", "environment dump (printenv)"),
            (".ssh", "SSH key directory (.ssh)"),
            (".gnupg", "GPG keyring (.gnupg)"),
            (".md.enc", "encrypted secret note (.md.enc)"),
        ] {
            if lower.contains(pat) {
                push_reason(label);
            }
        }
    }

    if reasons.is_empty() {
        RiskLevel::Standard
    } else {
        RiskLevel::Elevated(reasons)
    }
}

fn contains_command_or_token(lower_line: &str, pat: &str) -> bool {
    if !lower_line.contains(pat) {
        return false;
    }
    // For patterns containing punctuation/paths/calls, substring match is already specific.
    if pat.contains('.')
        || pat.contains('(')
        || pat.contains('/')
        || pat.ends_with(' ')
        || pat.ends_with('\t')
    {
        // For space-terminated shell commands like "rm ", ensure word boundary before it.
        if pat.ends_with(' ') || pat.ends_with('\t') {
            return has_word_boundary_match(lower_line, pat);
        }
        return true;
    }
    has_word_boundary_match(lower_line, pat)
}

fn has_word_boundary_match(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let before_ok = pos == 0
            || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_';
        let after_pos = pos + needle.len();
        let after_ok = needle.ends_with(' ')
            || needle.ends_with('\t')
            || after_pos >= bytes.len()
            || (!bytes[after_pos].is_ascii_alphanumeric() && bytes[after_pos] != b'_');
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn has_shell_redirect(line: &str) -> bool {
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'>' {
            // Skip `->`, `=>`, `>=`
            let prev = if i > 0 { bytes[i - 1] } else { b' ' };
            let next = bytes.get(i + 1).copied().unwrap_or(b' ');
            if prev == b'-' || prev == b'=' || next == b'=' {
                continue;
            }
            return true;
        }
    }
    false
}

fn has_shell_command_subst(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'$' && bytes[i + 1] == b'(' {
            // `$(( ... ))` is POSIX arithmetic expansion, not command substitution.
            if bytes.get(i + 2) != Some(&b'(') {
                return true;
            }
            i += 3;
            continue;
        }
        i += 1;
    }
    false
}

/// Execute a code block according to `cfg`, enforcing language allowlist, timeout, and output cap.
pub fn execute_block(
    lang: &str,
    code: &str,
    working_dir: &Path,
    cfg: &BabelConfig,
) -> BabelOutcome {
    let norm = lang.trim().to_ascii_lowercase();
    let started = Instant::now();

    if !cfg.enabled {
        return BabelOutcome {
            language: norm,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            elapsed_ms: 0,
            timed_out: false,
            truncated: false,
            error: Some("Babel execution is disabled in config.toml".to_string()),
        };
    }

    let Some(spec) = resolve_runner(&norm) else {
        return BabelOutcome {
            language: norm.clone(),
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            elapsed_ms: 0,
            timed_out: false,
            truncated: false,
            error: Some(format!(
                "Unsupported language '{norm}' (supported: {})",
                supported_languages_summary()
            )),
        };
    };

    if !is_language_allowed(&norm, cfg) {
        return BabelOutcome {
            language: norm.clone(),
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            elapsed_ms: 0,
            timed_out: false,
            truncated: false,
            error: Some(format!(
                "Language '{norm}' is not in [babel] allowed_languages"
            )),
        };
    }

    match spec {
        RunnerSpec::InProcessCalc => match eval_calc_block(code) {
            Ok(out) => BabelOutcome {
                language: norm,
                exit_code: Some(0),
                stdout: out,
                stderr: String::new(),
                elapsed_ms: started.elapsed().as_millis(),
                timed_out: false,
                truncated: false,
                error: None,
            },
            Err(err) => BabelOutcome {
                language: norm,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: err,
                elapsed_ms: started.elapsed().as_millis(),
                timed_out: false,
                truncated: false,
                error: None,
            },
        },
        RunnerSpec::Subprocess {
            program,
            args,
            pass_via_arg,
        } => run_subprocess(
            &norm,
            program,
            args,
            pass_via_arg,
            code,
            working_dir,
            cfg.timeout_secs.max(1),
            cfg.max_output_bytes.max(1024),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_subprocess(
    lang: &str,
    program: &str,
    args: &[&str],
    pass_via_arg: bool,
    code: &str,
    working_dir: &Path,
    timeout_secs: u64,
    max_output_bytes: usize,
) -> BabelOutcome {
    let started = Instant::now();
    let mut cmd = Command::new(program);
    cmd.args(args);
    if pass_via_arg {
        cmd.arg(code);
        cmd.stdin(Stdio::null());
    } else {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    if working_dir.is_dir() {
        cmd.current_dir(working_dir);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return BabelOutcome {
                language: lang.to_string(),
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                elapsed_ms: started.elapsed().as_millis(),
                timed_out: false,
                truncated: false,
                error: Some(format!("Interpreter '{program}' not found in PATH")),
            };
        }
        Err(e) => {
            return BabelOutcome {
                language: lang.to_string(),
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                elapsed_ms: started.elapsed().as_millis(),
                timed_out: false,
                truncated: false,
                error: Some(format!("Failed to start '{program}': {e}")),
            };
        }
    };

    if !pass_via_arg
        && let Some(mut stdin) = child.stdin.take()
    {
        let payload = if code.ends_with('\n') {
            code.as_bytes().to_vec()
        } else {
            let mut v = code.as_bytes().to_vec();
            v.push(b'\n');
            v
        };
        std::thread::spawn(move || {
            let _ = stdin.write_all(&payload);
            let _ = stdin.flush();
        });
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let half_cap = max_output_bytes;
    let out_handle = std::thread::spawn(move || read_bounded(stdout_pipe, half_cap));
    let err_handle = std::thread::spawn(move || read_bounded(stderr_pipe, half_cap));

    let timeout = Duration::from_secs(timeout_secs);
    let mut timed_out = false;
    let mut exit_code = None;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }

    let (stdout_bytes, out_trunc) = out_handle.join().unwrap_or_default();
    let (stderr_bytes, err_trunc) = err_handle.join().unwrap_or_default();

    BabelOutcome {
        language: lang.to_string(),
        exit_code,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        elapsed_ms: started.elapsed().as_millis(),
        timed_out,
        truncated: out_trunc || err_trunc,
        error: None,
    }
}

fn read_bounded<R: Read>(pipe: Option<R>, max_bytes: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = pipe else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < max_bytes {
                    let take = (max_bytes - out.len()).min(n);
                    out.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

/// Format a `BabelOutcome` as clean, idempotent Markdown lines to insert right after a code fence.
pub fn format_result_lines(outcome: &BabelOutcome) -> Vec<String> {
    let trunc_tag = if outcome.truncated { " [truncated]" } else { "" };
    let header = if let Some(err) = &outcome.error {
        format!("<!-- results: error -->\n<!-- {err} -->")
    } else if outcome.timed_out {
        format!(
            "<!-- results: timeout ({}ms){trunc_tag} -->",
            outcome.elapsed_ms
        )
    } else {
        match outcome.exit_code {
            Some(0) => format!("<!-- results: ok ({}ms){trunc_tag} -->", outcome.elapsed_ms),
            Some(code) => format!(
                "<!-- results: exit {code} ({}ms){trunc_tag} -->",
                outcome.elapsed_ms
            ),
            None => format!(
                "<!-- results: terminated ({}ms){trunc_tag} -->",
                outcome.elapsed_ms
            ),
        }
    };

    let mut body_parts: Vec<String> = Vec::new();
    if let Some(err) = &outcome.error {
        body_parts.push(err.clone());
    } else {
        let out_trim = outcome.stdout.trim_end_matches(&['\n', '\r'][..]);
        let err_trim = outcome.stderr.trim_end_matches(&['\n', '\r'][..]);
        if !out_trim.is_empty() {
            body_parts.push(out_trim.to_string());
        }
        if !err_trim.is_empty() {
            if !out_trim.is_empty() {
                body_parts.push(format!("[stderr]\n{err_trim}"));
            } else {
                body_parts.push(err_trim.to_string());
            }
        }
        if outcome.timed_out {
            body_parts.push("[timed out — process terminated]".to_string());
        }
        if body_parts.is_empty() {
            body_parts.push("(no output)".to_string());
        }
    }

    let body = body_parts.join("\n");
    let fence_len = max_backtick_run(&body).saturating_add(1).max(3);
    let fence = "`".repeat(fence_len);

    // Keep header single-line so `is_results_marker_line` always recognizes it cleanly.
    let marker_line = if outcome.error.is_some() {
        "<!-- results: error -->".to_string()
    } else {
        header
    };

    let mut lines = vec![String::new(), marker_line, format!("{fence}text")];
    for l in body.lines() {
        lines.push(l.trim_end_matches('\r').to_string());
    }
    lines.push(fence);
    lines
}

fn max_backtick_run(text: &str) -> usize {
    let mut best = 0usize;
    let mut cur = 0usize;
    for b in text.bytes() {
        if b == b'`' {
            cur += 1;
            if cur > best {
                best = cur;
            }
        } else {
            cur = 0;
        }
    }
    best
}

// ============================================================================
// Pure-Rust In-Process Safe Math Evaluator (`calc` / `math` / `expr`)
// ============================================================================

pub fn eval_calc_block(code: &str) -> Result<String, String> {
    let mut vars: HashMap<String, f64> = HashMap::new();
    vars.insert("pi".into(), std::f64::consts::PI);
    vars.insert("e".into(), std::f64::consts::E);
    vars.insert("tau".into(), std::f64::consts::TAU);

    let mut outputs: Vec<(Option<String>, f64)> = Vec::new();
    for (idx, raw) in code.lines().enumerate() {
        let stripped = strip_calc_comment(raw).trim();
        if stripped.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        if let Some((lhs, rhs)) = split_assignment(stripped) {
            let val = eval_expr(rhs, &vars).map_err(|e| format!("line {line_no}: {e}"))?;
            vars.insert(lhs.to_string(), val);
            vars.insert("ans".into(), val);
            outputs.push((Some(lhs.to_string()), val));
        } else {
            let val = eval_expr(stripped, &vars).map_err(|e| format!("line {line_no}: {e}"))?;
            vars.insert("ans".into(), val);
            outputs.push((None, val));
        }
    }

    if outputs.is_empty() {
        return Ok(String::new());
    }

    if outputs.len() == 1 {
        let (_, val) = &outputs[0];
        return Ok(format_number(*val));
    }

    let lines: Vec<String> = outputs
        .into_iter()
        .map(|(name, val)| match name {
            Some(n) => format!("{n} = {}", format_number(val)),
            None => format_number(val),
        })
        .collect();
    Ok(lines.join("\n"))
}

fn strip_calc_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'#' {
            return &line[..i];
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
    }
    line
}

fn split_assignment(line: &str) -> Option<(&str, &str)> {
    let eq = line.find('=')?;
    // Reject `==`
    if line.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    let lhs = line[..eq].trim();
    let rhs = line[eq + 1..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    let mut chars = lhs.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((lhs, rhs))
}

fn format_number(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    let v = if v == 0.0 { 0.0 } else { v };
    if v.abs() < 1e15 && (v.fract().abs() < 1e-12) {
        return format!("{}", v.round() as i64);
    }
    if v.abs() >= 1e-9 && v.abs() < 1e15 {
        let s = format!("{v:.12}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        return trimmed.to_string();
    }
    format!("{v:e}")
}

#[derive(Debug, Clone, PartialEq)]
enum CalcTok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
    Comma,
}

fn tokenize_calc(input: &str) -> Result<Vec<CalcTok>, String> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b.is_ascii_digit() || (b == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            let mut seen_dot = false;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                if bytes[i] == b'.' {
                    if seen_dot {
                        break;
                    }
                    seen_dot = true;
                }
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let exp_start = i;
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
                let digits_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == digits_start {
                    i = exp_start;
                }
            }
            let num_str = input[start..i].replace('_', "");
            let val: f64 = num_str
                .parse()
                .map_err(|_| format!("invalid number '{num_str}'"))?;
            out.push(CalcTok::Num(val));
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(CalcTok::Ident(input[start..i].to_string()));
            continue;
        }
        match b {
            b'+' => {
                out.push(CalcTok::Plus);
                i += 1;
            }
            b'-' => {
                out.push(CalcTok::Minus);
                i += 1;
            }
            b'*' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    out.push(CalcTok::Caret);
                    i += 2;
                } else {
                    out.push(CalcTok::Star);
                    i += 1;
                }
            }
            b'/' => {
                out.push(CalcTok::Slash);
                i += 1;
            }
            b'%' => {
                out.push(CalcTok::Percent);
                i += 1;
            }
            b'^' => {
                out.push(CalcTok::Caret);
                i += 1;
            }
            b'(' => {
                out.push(CalcTok::LParen);
                i += 1;
            }
            b')' => {
                out.push(CalcTok::RParen);
                i += 1;
            }
            b',' => {
                out.push(CalcTok::Comma);
                i += 1;
            }
            _ => {
                let ch = input[i..].chars().next().unwrap_or('?');
                return Err(format!("unexpected character '{ch}'"));
            }
        }
    }
    Ok(out)
}

struct CalcParser<'a> {
    toks: Vec<CalcTok>,
    pos: usize,
    vars: &'a HashMap<String, f64>,
}

fn eval_expr(input: &str, vars: &HashMap<String, f64>) -> Result<f64, String> {
    let toks = tokenize_calc(input)?;
    if toks.is_empty() {
        return Err("empty expression".to_string());
    }
    let mut p = CalcParser { toks, pos: 0, vars };
    let val = p.parse_add()?;
    if p.pos < p.toks.len() {
        return Err(format!("unexpected token {:?}", p.toks[p.pos]));
    }
    Ok(val)
}

impl<'a> CalcParser<'a> {
    fn peek(&self) -> Option<&CalcTok> {
        self.toks.get(self.pos)
    }

    fn parse_add(&mut self) -> Result<f64, String> {
        let mut left = self.parse_mul()?;
        while let Some(tok) = self.peek() {
            match tok {
                CalcTok::Plus => {
                    self.pos += 1;
                    left += self.parse_mul()?;
                }
                CalcTok::Minus => {
                    self.pos += 1;
                    left -= self.parse_mul()?;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<f64, String> {
        let mut left = self.parse_pow()?;
        while let Some(tok) = self.peek() {
            match tok {
                CalcTok::Star => {
                    self.pos += 1;
                    left *= self.parse_pow()?;
                }
                CalcTok::Slash => {
                    self.pos += 1;
                    let r = self.parse_pow()?;
                    if r == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    left /= r;
                }
                CalcTok::Percent => {
                    self.pos += 1;
                    let r = self.parse_pow()?;
                    if r == 0.0 {
                        return Err("modulo by zero".to_string());
                    }
                    left %= r;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_pow(&mut self) -> Result<f64, String> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(CalcTok::Caret)) {
            self.pos += 1;
            let exp = self.parse_pow()?; // right-associative
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(CalcTok::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(CalcTok::Minus) => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(CalcTok::Num(n)) => {
                self.pos += 1;
                Ok(n)
            }
            Some(CalcTok::LParen) => {
                self.pos += 1;
                let v = self.parse_add()?;
                if !matches!(self.peek(), Some(CalcTok::RParen)) {
                    return Err("expected ')'".to_string());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(CalcTok::Ident(name)) => {
                self.pos += 1;
                if matches!(self.peek(), Some(CalcTok::LParen)) {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(CalcTok::RParen)) {
                        loop {
                            args.push(self.parse_add()?);
                            if matches!(self.peek(), Some(CalcTok::Comma)) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.peek(), Some(CalcTok::RParen)) {
                        return Err(format!("expected ')' after {name}(...)"));
                    }
                    self.pos += 1;
                    eval_builtin_fn(&name, &args)
                } else if let Some(&v) = self.vars.get(&name) {
                    Ok(v)
                } else if let Some(&v) = self.vars.get(&name.to_ascii_lowercase()) {
                    Ok(v)
                } else {
                    Err(format!("unknown variable '{name}'"))
                }
            }
            Some(other) => Err(format!("unexpected token {other:?}")),
            None => Err("unexpected end of expression".to_string()),
        }
    }
}

fn eval_builtin_fn(name: &str, args: &[f64]) -> Result<f64, String> {
    let check_arity = |expected: usize| -> Result<(), String> {
        if args.len() != expected {
            Err(format!(
                "{name}() expects {expected} argument(s), got {}",
                args.len()
            ))
        } else {
            Ok(())
        }
    };
    match name.to_ascii_lowercase().as_str() {
        "sqrt" => {
            check_arity(1)?;
            Ok(args[0].sqrt())
        }
        "abs" => {
            check_arity(1)?;
            Ok(args[0].abs())
        }
        "sin" => {
            check_arity(1)?;
            Ok(args[0].sin())
        }
        "cos" => {
            check_arity(1)?;
            Ok(args[0].cos())
        }
        "tan" => {
            check_arity(1)?;
            Ok(args[0].tan())
        }
        "asin" => {
            check_arity(1)?;
            Ok(args[0].asin())
        }
        "acos" => {
            check_arity(1)?;
            Ok(args[0].acos())
        }
        "atan" => {
            check_arity(1)?;
            Ok(args[0].atan())
        }
        "ln" => {
            check_arity(1)?;
            Ok(args[0].ln())
        }
        "log2" => {
            check_arity(1)?;
            Ok(args[0].log2())
        }
        "log10" => {
            check_arity(1)?;
            Ok(args[0].log10())
        }
        "log" => match args.len() {
            1 => Ok(args[0].log10()),
            2 => Ok(args[0].log(args[1])),
            n => Err(format!("log() expects 1 or 2 arguments, got {n}")),
        },
        "exp" => {
            check_arity(1)?;
            Ok(args[0].exp())
        }
        "floor" => {
            check_arity(1)?;
            Ok(args[0].floor())
        }
        "ceil" => {
            check_arity(1)?;
            Ok(args[0].ceil())
        }
        "round" => {
            check_arity(1)?;
            Ok(args[0].round())
        }
        "pow" => {
            check_arity(2)?;
            Ok(args[0].powf(args[1]))
        }
        "min" => {
            if args.is_empty() {
                return Err("min() expects at least 1 argument".to_string());
            }
            Ok(args.iter().copied().fold(f64::INFINITY, f64::min))
        }
        "max" => {
            if args.is_empty() {
                return Err("max() expects at least 1 argument".to_string());
            }
            Ok(args.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        }
        _ => Err(format!("unknown function '{name}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_code_block_and_existing_results_block() {
        let lines: Vec<String> = vec![
            "# Heading",
            "```python",
            "print(2 + 2)",
            "```",
            "",
            "<!-- results: ok (4ms) -->",
            "```text",
            "4",
            "```",
            "after",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        assert_eq!(find_code_block_at_line(&lines, 0), BlockLookup::NotInBlock);
        let BlockLookup::Found(blk) = find_code_block_at_line(&lines, 2) else {
            panic!("expected code block");
        };
        assert_eq!(blk.start_line, 1);
        assert_eq!(blk.end_line, 3);
        assert_eq!(blk.language, "python");
        assert_eq!(blk.code, "print(2 + 2)");
        assert_eq!(blk.existing_results, Some((4, 8)));

        // Cursor inside the results block itself must be rejected cleanly.
        assert_eq!(
            find_code_block_at_line(&lines, 7),
            BlockLookup::InsideResultsBlock
        );
    }

    #[test]
    fn in_process_calc_evaluates_math_variables_and_functions() {
        assert_eq!(eval_calc_block("2 + 2").unwrap(), "4");
        assert_eq!(eval_calc_block("0.1 + 0.2").unwrap(), "0.3");
        assert_eq!(
            eval_calc_block("# budget\nprice = 120\ntax = 0.2\nprice * (1 + tax)").unwrap(),
            "price = 120\ntax = 0.2\n144"
        );
        assert_eq!(eval_calc_block("2 ^ 3 ^ 2").unwrap(), "512");
        assert_eq!(eval_calc_block("sqrt(81) + max(1, 5, 3)").unwrap(), "14");
    }

    #[test]
    fn risk_scanner_distinguishes_pure_standard_and_system_touching() {
        assert_eq!(assess_risk("calc", "2 + 2"), RiskLevel::PureInProcess);
        assert_eq!(assess_risk("python", "print(2 + 2)"), RiskLevel::Standard);
        assert_eq!(assess_risk("sh", "echo $((2 + 2))"), RiskLevel::Standard);

        let risky_sh = assess_risk("bash", "rm -rf /tmp/foo && curl https://example.com > out.txt");
        assert!(risky_sh.is_elevated());
        let joined = risky_sh.reasons().join(", ");
        assert!(joined.contains("rm"));
        assert!(joined.contains("curl"));
        assert!(joined.contains("redirection"));

        let risky_py = assess_risk("python", "import subprocess\nsubprocess.run(['ls'])");
        assert!(risky_py.is_elevated());
        assert!(risky_py.reasons().iter().any(|r| r.contains("subprocess")));
    }

    #[test]
    fn executes_sh_and_enforces_disabled_and_timeout() {
        let mut cfg = BabelConfig::default();
        assert!(!cfg.enabled);
        let disabled = execute_block("sh", "echo hi", Path::new("/tmp"), &cfg);
        assert!(disabled.error.is_some());

        cfg.enabled = true;
        let ok = execute_block("sh", "echo $((2 + 2))", Path::new("/tmp"), &cfg);
        assert!(ok.is_success());
        assert_eq!(ok.stdout.trim(), "4");

        let formatted = format_result_lines(&ok);
        assert!(formatted[1].starts_with("<!-- results: ok"));
        assert_eq!(formatted[2], "```text");
        assert_eq!(formatted[3], "4");
        assert_eq!(formatted[4], "```");

        cfg.timeout_secs = 1;
        let timed = execute_block("sh", "sleep 5", Path::new("/tmp"), &cfg);
        assert!(timed.timed_out);
    }

    #[test]
    fn format_result_escapes_nested_triple_backticks() {
        let out = BabelOutcome {
            language: "sh".into(),
            exit_code: Some(0),
            stdout: "```rust\nfn main() {}\n```".into(),
            stderr: String::new(),
            elapsed_ms: 2,
            timed_out: false,
            truncated: false,
            error: None,
        };
        let lines = format_result_lines(&out);
        assert_eq!(lines[2], "````text");
        assert_eq!(lines.last().map(String::as_str), Some("````"));
    }
}
