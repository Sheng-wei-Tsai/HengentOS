//! Single-watcher lock shared by the desktop app and `learnforge watch`.
//!
//! Uses an advisory OS file lock, so a crashed or killed watcher never leaves a
//! stale lock behind; the file content only names the holder for messages.

use anyhow::{Context as _, Result};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write as _;
use std::path::Path;

pub const LOCK_FILE: &str = "radar-watch.lock";

/// Held for as long as a watcher runs; released on drop or process exit.
#[derive(Debug)]
pub struct WatcherLock {
    _file: File,
}

#[derive(Debug)]
pub enum LockAttempt {
    Acquired(WatcherLock),
    /// Another watcher runs; the string names it, e.g. `desktop app (pid 42)`.
    HeldBy(String),
}

impl WatcherLock {
    pub fn acquire(data_dir: &Path, owner: &str) -> Result<LockAttempt> {
        std::fs::create_dir_all(data_dir)
            .with_context(|| format!("failed to create {}", data_dir.display()))?;
        let path = data_dir.join(LOCK_FILE);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("failed to open {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let holder = std::fs::read_to_string(&path).unwrap_or_default();
                let holder = holder.trim();
                return Ok(LockAttempt::HeldBy(if holder.is_empty() {
                    "another watcher".into()
                } else {
                    holder.into()
                }));
            }
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("failed to lock {}", path.display()));
            }
        }
        file.set_len(0)?;
        write!(file, "{owner} (pid {})", std::process::id())?;
        Ok(LockAttempt::Acquired(Self { _file: file }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_watcher_at_a_time_and_release_on_drop() {
        let dir = std::env::temp_dir().join(format!("learnforge-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let first = match WatcherLock::acquire(&dir, "desktop app").unwrap() {
            LockAttempt::Acquired(l) => l,
            LockAttempt::HeldBy(h) => panic!("unexpected holder {h}"),
        };
        match WatcherLock::acquire(&dir, "cli").unwrap() {
            LockAttempt::HeldBy(h) => {
                assert_eq!(h, format!("desktop app (pid {})", std::process::id()))
            }
            LockAttempt::Acquired(_) => panic!("two watchers"),
        }
        drop(first);
        // The leftover file (e.g. after a crash) must not block the next watcher.
        assert!(matches!(
            WatcherLock::acquire(&dir, "cli").unwrap(),
            LockAttempt::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
