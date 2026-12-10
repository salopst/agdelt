mod babel;
mod clipboard;
mod complete;
mod config;
mod crypto;
mod document;
mod editor;
mod git;
mod history;
mod ipc;
mod keymap;
mod profile;
mod syntax;
mod table;
mod themes;
mod ui;

use config::{Config, ReinvokeMode, default_config_path};
use document::{ScratchDocument, resolve_target_file};
use editor::Editor;
use history::{FileHistory, ViewStateStore};
use ipc::{AcquireOutcome, acquire_or_notify};
use keymap::KeyMap;
use profile::StartupProfiler;
use std::path::PathBuf;
use std::process::ExitCode;

struct CliArgs {
    file: Option<PathBuf>,
    config: Option<PathBuf>,
    reinvoke_override: Option<ReinvokeMode>,
    init_config: bool,
    show_help: bool,
    show_version: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cli = CliArgs {
        file: None,
        config: None,
        reinvoke_override: None,
        init_config: false,
        show_help: false,
        show_version: false,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => cli.show_help = true,
            "-V" | "--version" => cli.show_version = true,
            "--init-config" => cli.init_config = true,
            "--focus" => cli.reinvoke_override = Some(ReinvokeMode::Focus),
            "--reopen" => cli.reinvoke_override = Some(ReinvokeMode::Reopen),
            "--toggle" => cli.reinvoke_override = Some(ReinvokeMode::Toggle),
            "-f" | "--file" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Missing path after --file".to_string())?;
                cli.file = Some(PathBuf::from(val));
            }
            "-c" | "--config" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Missing path after --config".to_string())?;
                cli.config = Some(PathBuf::from(val));
            }
            other if other.starts_with('-') => {
                return Err(format!("Unknown option: {other} (try --help)"));
            }
            positional => {
                if cli.file.is_some() {
                    return Err(format!("Unexpected extra argument: {positional}"));
                }
                cli.file = Some(PathBuf::from(positional));
            }
        }
    }
    Ok(cli)
}

fn print_help() {
    println!(
        r#"agdelt {version}
Silver tablet. Scratch notes. Minimalist single-binary Markdown scratchpad.

USAGE:
  agdelt [OPTIONS] [FILE]

OPTIONS:
  -f, --file <PATH>     Target Markdown file (overrides AGDELT_SCRATCH_FILE)
  -c, --config <PATH>   Path to config.toml (default: ~/.config/agdelt/config.toml)
      --focus           If already open, focus/raise existing window
      --reopen          If already open (and unfocused), save & reopen at same cursor
      --toggle          If already open, cleanly save & close it
      --init-config     Write a documented starter config.toml and exit
  -V, --version         Print version information
  -h, --help            Print this help message

ENVIRONMENT:
  AGDELT_SCRATCH_FILE   Default notes file (fallback: $XDG_DATA_HOME/agdelt/00-scratch.md)
  XDG_DATA_HOME         Notes data root directory (fallback: ~/.local/share)
  XDG_CONFIG_HOME       Config root directory (fallback: ~/.config)
"#,
        version = env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let mut profiler = StartupProfiler::from_env();

    let cli = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("agdelt: {e}");
            return ExitCode::from(2);
        }
    };
    profiler.mark("cli_parsed");

    if cli.show_help {
        print_help();
        return ExitCode::SUCCESS;
    }

    if cli.show_version {
        println!("agdelt {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    if cli.init_config {
        let path = cli.config.unwrap_or_else(default_config_path);
        if path.exists() {
            eprintln!(
                "agdelt: config already exists at {} (remove it first to regenerate)",
                path.display()
            );
            return ExitCode::FAILURE;
        }
        if let Some(parent) = path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("agdelt: failed to create config dir: {e}");
            return ExitCode::FAILURE;
        }
        if let Err(e) = std::fs::write(&path, Config::starter_template()) {
            eprintln!("agdelt: failed to write {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
        println!("Wrote starter config to {}", path.display());
        return ExitCode::SUCCESS;
    }

    let (config, cfg_warn) = Config::load(cli.config.as_deref());
    let (keymap, km_warns) =
        KeyMap::from_preset_and_overrides(config.editor.keybind_preset, &config.keybindings);
    let startup_warning = cfg_warn.or_else(|| km_warns.into_iter().next());
    profiler.mark("config_loaded");

    let target_file = resolve_target_file(cli.file.as_deref(), &config.document);
    let reinvoke_mode = cli.reinvoke_override.unwrap_or(config.window.on_reinvoke);

    let (guard, reopen_cursor) = match acquire_or_notify(&target_file, reinvoke_mode) {
        Ok(AcquireOutcome::HandledByExisting) => return ExitCode::SUCCESS,
        Ok(AcquireOutcome::Primary {
            guard,
            reopen_cursor,
        }) => (guard, reopen_cursor),
        Err(e) => {
            eprintln!("agdelt: {e}");
            return ExitCode::FAILURE;
        }
    };
    profiler.mark("ipc_acquired");

    let prepend_new_entry = reopen_cursor.is_none();
    let (document, lines, initial_line, pending_secret_unlock) =
        if crypto::is_secret_path(&target_file) {
            // Defer unlocking an encrypted note to the masked GUI passphrase modal so plaintext
            // is never read as UTF-8 or written unencrypted before unlocking.
            let placeholder_path = config::default_data_dir().join(document::DEFAULT_SCRATCH_FILENAME);
            let (doc, lines, init_l) =
                match ScratchDocument::open(placeholder_path, &config.document, false) {
                    Ok(res) => res,
                    Err(e) => {
                        eprintln!("agdelt: failed to initialize scratch fallback: {e}");
                        return ExitCode::FAILURE;
                    }
                };
            (doc, lines, init_l, Some(target_file))
        } else {
            match ScratchDocument::open(target_file, &config.document, prepend_new_entry) {
                Ok((doc, lines, init_l)) => (doc, lines, init_l, None),
                Err(e) => {
                    eprintln!("agdelt: failed to open scratch file: {e}");
                    return ExitCode::FAILURE;
                }
            }
        };
    profiler.mark("document_opened");

    let mut editor = Editor::new(
        lines,
        initial_line,
        config.editor.tab_width,
        config.editor.comment_format.clone(),
    );
    if pending_secret_unlock.is_none()
        && let Some((line, col)) = reopen_cursor
    {
        editor.set_cursor(line, col, false);
    }

    let mut history = FileHistory::load_default();
    if reopen_cursor.is_none() && pending_secret_unlock.is_none() {
        history.record_open(&document.path);
    }

    let view_state = ViewStateStore::load_default();
    if pending_secret_unlock.is_none()
        && let Some(saved) = view_state.get(&document.path)
    {
        editor.apply_view_state(saved);
    }

    let launch = ui::AppLaunch {
        config,
        config_path: cli.config,
        startup_warning,
        document,
        editor,
        keymap,
        history,
        view_state,
        guard,
        profiler,
        pending_secret_unlock,
    };

    if let Err(e) = ui::run_gui(launch) {
        eprintln!("agdelt: {e}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
