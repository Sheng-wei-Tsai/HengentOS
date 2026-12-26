//! Atomic writes of HengentOS-owned files. Mode 0600, same approach as
//! `write_private_atomic` in the portfolio crate.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) fn write_private_atomic(dest: &Path, bytes: &[u8]) -> Result<(), ()> {
    let dir = dest.parent().ok_or(())?;
    std::fs::create_dir_all(dir).map_err(|_| ())?;
    for attempt in 0..8u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = dir.join(format!(
            ".hengentos-{}-{}-{attempt}.tmp",
            std::process::id(),
            nanos
        ));
        if tmp.parent() != Some(dir) {
            return Err(());
        }
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp);
        let mut file = match opened {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(()),
        };
        if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(());
        }
        drop(file);
        if std::fs::rename(&tmp, dest).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(());
        }
        let _ = std::fs::set_permissions(dest, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        return Ok(());
    }
    Err(())
}

pub(crate) fn fingerprint(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(&bytes))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "missing".into(),
        Err(_) => "unreadable".into(),
    }
}
