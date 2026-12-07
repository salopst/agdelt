use crate::config::ReinvokeMode;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReopenReply {
    /// Existing window is already focused; keep it running with zero flicker.
    AlreadyFocused,
    /// Existing window saved and is exiting; reopen at `(line, col)`.
    ClosingAt(usize, usize),
}

#[derive(Debug, Clone)]
pub enum IpcCommand {
    Focus { activation_token: Option<String> },
    ToggleQuit,
    ReopenRequest { reply_tx: std::sync::mpsc::Sender<ReopenReply> },
}

#[derive(Debug)]
pub enum AcquireOutcome {
    /// We hold the single-instance lock and should start the GUI.
    Primary {
        guard: InstanceGuard,
        /// If we took over from a `Reopen` handoff, open at this exact `(line, col)` without prepending a new timestamp.
        reopen_cursor: Option<(usize, usize)>,
    },
    /// Another instance was running and handled the request; exit cleanly.
    HandledByExisting,
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::fs::{self, File, OpenOptions};
    use std::io::{BufRead, BufReader, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::thread;
    use std::time::{Duration, Instant};

    #[derive(Debug)]
    pub struct InstanceGuard {
        _lock_file: File,
        sock_path: PathBuf,
    }

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.sock_path);
        }
    }

    impl InstanceGuard {
        pub fn start_listener<F>(&self, on_command: F) -> std::io::Result<()>
        where
            F: Fn(IpcCommand) + Send + 'static,
        {
            let _ = fs::remove_file(&self.sock_path);
            let listener = UnixListener::bind(&self.sock_path)?;
            thread::Builder::new()
                .name("agdelt-ipc".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        handle_client(stream, &on_command);
                    }
                })?;
            Ok(())
        }
    }

    fn handle_client<F>(mut stream: UnixStream, on_command: &F)
    where
        F: Fn(IpcCommand),
    {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        });
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("FOCUS") {
            let token = rest.trim();
            let activation_token = if token.is_empty() {
                None
            } else {
                Some(token.to_string())
            };
            on_command(IpcCommand::Focus { activation_token });
            let _ = stream.write_all(b"OK\n");
        } else if trimmed == "TOGGLE" {
            on_command(IpcCommand::ToggleQuit);
            let _ = stream.write_all(b"OK\n");
        } else if trimmed == "REOPEN" {
            let (tx, rx) = std::sync::mpsc::channel();
            on_command(IpcCommand::ReopenRequest { reply_tx: tx });
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(ReopenReply::AlreadyFocused) => {
                    let _ = stream.write_all(b"FOCUSED\n");
                }
                Ok(ReopenReply::ClosingAt(l, c)) => {
                    let _ = writeln!(stream, "CURSOR {l} {c}");
                }
                Err(_) => {
                    let _ = stream.write_all(b"OK\n");
                }
            }
        }
    }

    fn runtime_paths(target_file: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
        let base = if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR")
            && !xdg.is_empty()
        {
            PathBuf::from(xdg).join("agdelt")
        } else {
            let uid = unsafe { libc::geteuid() };
            std::env::temp_dir().join(format!("agdelt-{uid}"))
        };
        fs::create_dir_all(&base)?;

        // Key per target file so editing two different scratch files simultaneously is allowed.
        let canonical = fs::canonicalize(target_file).unwrap_or_else(|_| target_file.to_path_buf());
        let mut hasher = DefaultHasher::new();
        canonical.hash(&mut hasher);
        let key = format!("{:016x}", hasher.finish());

        Ok((base.join(format!("{key}.lock")), base.join(format!("{key}.sock"))))
    }

    fn try_flock(file: &File) -> std::io::Result<bool> {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            Ok(true)
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                Ok(false)
            } else {
                Err(err)
            }
        }
    }

    pub fn acquire_or_notify(
        target_file: &Path,
        mode: ReinvokeMode,
    ) -> std::io::Result<AcquireOutcome> {
        let (lock_path, sock_path) = runtime_paths(target_file)?;
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;

        if try_flock(&lock_file)? {
            return Ok(AcquireOutcome::Primary {
                guard: InstanceGuard {
                    _lock_file: lock_file,
                    sock_path,
                },
                reopen_cursor: None,
            });
        }

        // Another instance holds the lock — talk to it over the Unix socket.
        match mode {
            ReinvokeMode::Focus => {
                if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
                    let _ = writeln!(stream, "FOCUS {token}");
                    let mut resp = String::new();
                    let _ = BufReader::new(stream).read_line(&mut resp);
                    return Ok(AcquireOutcome::HandledByExisting);
                }
            }
            ReinvokeMode::Toggle => {
                if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let _ = stream.write_all(b"TOGGLE\n");
                    let mut resp = String::new();
                    let _ = BufReader::new(stream).read_line(&mut resp);
                    return Ok(AcquireOutcome::HandledByExisting);
                }
            }
            ReinvokeMode::Reopen => {
                let mut reopen_cursor = None;
                if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.write_all(b"REOPEN\n");
                    let mut resp = String::new();
                    if BufReader::new(stream).read_line(&mut resp).is_ok() {
                        let trimmed = resp.trim();
                        if trimmed == "FOCUSED" {
                            return Ok(AcquireOutcome::HandledByExisting);
                        }
                        let parts: Vec<&str> = trimmed.split_whitespace().collect();
                        if parts.len() == 3
                            && parts[0] == "CURSOR"
                            && let (Ok(l), Ok(c)) = (parts[1].parse(), parts[2].parse())
                        {
                            reopen_cursor = Some((l, c));
                        }
                    }
                }
                // Wait up to 5 seconds for the old instance to save and drop the lock.
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if try_flock(&lock_file)? {
                        return Ok(AcquireOutcome::Primary {
                            guard: InstanceGuard {
                                _lock_file: lock_file,
                                sock_path,
                            },
                            reopen_cursor,
                        });
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "agdelt: lock still held after 5s: {}",
                        lock_path.display()
                    ),
                ));
            }
        }

        // Socket wasn't reachable (instance starting up or exiting) — brief retry before failing.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if try_flock(&lock_file)? {
                return Ok(AcquireOutcome::Primary {
                    guard: InstanceGuard {
                        _lock_file: lock_file,
                        sock_path,
                    },
                    reopen_cursor: None,
                });
            }
            thread::sleep(Duration::from_millis(25));
        }

        Ok(AcquireOutcome::HandledByExisting)
    }
}

#[cfg(not(unix))]
mod fallback_impl {
    use super::*;

    #[derive(Debug)]
    pub struct InstanceGuard;

    impl InstanceGuard {
        pub fn start_listener<F>(&self, _on_command: F) -> std::io::Result<()>
        where
            F: Fn(IpcCommand) + Send + 'static,
        {
            Ok(())
        }
    }

    pub fn acquire_or_notify(
        _target_file: &Path,
        _mode: ReinvokeMode,
    ) -> std::io::Result<AcquireOutcome> {
        Ok(AcquireOutcome::Primary {
            guard: InstanceGuard,
            reopen_cursor: None,
        })
    }
}

#[cfg(unix)]
pub use unix_impl::{InstanceGuard, acquire_or_notify};

#[cfg(not(unix))]
pub use fallback_impl::{InstanceGuard, acquire_or_notify};

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn single_instance_focus_ipc_roundtrip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let target = std::env::temp_dir().join(format!("agdelt_ipc_{nanos}.md"));

        let primary = acquire_or_notify(&target, ReinvokeMode::Focus).unwrap();
        let guard = match primary {
            AcquireOutcome::Primary { guard, .. } => guard,
            _ => panic!("expected primary"),
        };

        let received = Arc::new(Mutex::new(false));
        let received_clone = Arc::clone(&received);
        guard
            .start_listener(move |cmd| {
                if matches!(cmd, IpcCommand::Focus { .. }) {
                    *received_clone.lock().unwrap() = true;
                }
            })
            .unwrap();

        let secondary = acquire_or_notify(&target, ReinvokeMode::Focus).unwrap();
        assert!(matches!(secondary, AcquireOutcome::HandledByExisting));
        assert!(*received.lock().unwrap());
    }

    #[test]
    fn reopen_keeps_primary_alive_when_already_focused() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let target = std::env::temp_dir().join(format!("agdelt_ipc_focused_{nanos}.md"));

        let primary = acquire_or_notify(&target, ReinvokeMode::Reopen).unwrap();
        let guard = match primary {
            AcquireOutcome::Primary { guard, .. } => guard,
            _ => panic!("expected primary"),
        };

        guard
            .start_listener(move |cmd| {
                if let IpcCommand::ReopenRequest { reply_tx } = cmd {
                    let _ = reply_tx.send(ReopenReply::AlreadyFocused);
                }
            })
            .unwrap();

        let secondary = acquire_or_notify(&target, ReinvokeMode::Reopen).unwrap();
        assert!(matches!(secondary, AcquireOutcome::HandledByExisting));
        // Primary guard still holds lock undisturbed
        drop(guard);
    }

    #[test]
    fn reopen_hands_off_cursor_when_unfocused() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let target = std::env::temp_dir().join(format!("agdelt_ipc_reopen_{nanos}.md"));

        let primary = acquire_or_notify(&target, ReinvokeMode::Reopen).unwrap();
        let guard = match primary {
            AcquireOutcome::Primary { guard, .. } => guard,
            _ => panic!("expected primary"),
        };

        let guard_slot = Arc::new(Mutex::new(Some(guard)));
        let drop_slot = Arc::clone(&guard_slot);
        guard_slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .start_listener(move |cmd| {
                if let IpcCommand::ReopenRequest { reply_tx } = cmd {
                    let _ = reply_tx.send(ReopenReply::ClosingAt(12, 4));
                    // Simulate primary exiting and releasing the flock
                    drop(drop_slot.lock().unwrap().take());
                }
            })
            .unwrap();

        let secondary = acquire_or_notify(&target, ReinvokeMode::Reopen).unwrap();
        match secondary {
            AcquireOutcome::Primary {
                reopen_cursor: Some((12, 4)),
                ..
            } => {}
            other => panic!("expected Primary with cursor (12, 4), got {other:?}"),
        }
    }
}
