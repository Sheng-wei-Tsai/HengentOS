//! Folders that grow until someone cleans them.

use serde::Serialize;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const GB: u64 = 1_000_000_000; // As Finder counts.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    Measured,
    /// macOS doesn't let this app look inside. Not the same as empty.
    NoAccess,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CacheWatch {
    pub id: &'static str,
    pub state: FolderState,
    pub bytes: Option<u64>,
    pub limit_bytes: u64,
    pub over_limit: bool,
    pub action_id: &'static str,
}

/// Name, folder, size worth cleaning at, and the action that cleans it.
const WATCHED: [(&str, &str, u64, &str); 4] = [
    ("npm", ".npm", GB, "workstation.npm_cache_clean"),
    ("uv", ".cache/uv", GB, "workstation.uv_cache_prune"),
    (
        "homebrew",
        "Library/Caches/Homebrew",
        GB,
        "workstation.brew_cleanup",
    ),
    ("trash", ".Trash", 2 * GB, "workstation.trash_empty"),
];

impl CacheWatch {
    fn measured(id: &'static str, bytes: u64, limit_bytes: u64, action_id: &'static str) -> Self {
        Self {
            id,
            state: FolderState::Measured,
            bytes: Some(bytes),
            limit_bytes,
            over_limit: bytes >= limit_bytes,
            action_id,
        }
    }
}

pub fn watch_caches(home: &Path) -> Vec<CacheWatch> {
    std::thread::scope(|scope| {
        WATCHED
            .map(|(id, folder, limit, action)| {
                scope.spawn(move || {
                    let state = match folder_size(&home.join(folder)) {
                        Ok(bytes) => return CacheWatch::measured(id, bytes, limit, action),
                        Err(err) if err.kind() == io::ErrorKind::NotFound => FolderState::Missing,
                        Err(_) => FolderState::NoAccess,
                    };
                    CacheWatch {
                        id,
                        state,
                        bytes: None,
                        limit_bytes: limit,
                        over_limit: false,
                        action_id: action,
                    }
                })
            })
            .into_iter()
            .filter_map(|reader| reader.join().ok())
            .collect()
    })
}

/// Space a folder takes on disk. Doesn't follow links, and counts a file with
/// several names once. Fails only if `path` itself can't be read.
pub(crate) fn folder_size(path: &Path) -> io::Result<u64> {
    /// The unit of `blocks()`, whatever the disk uses.
    const BLOCK: u64 = 512;

    let mut total = 0;
    let mut counted = HashSet::new();
    let mut folders = vec![std::fs::read_dir(path)?];
    while let Some(folder) = folders.pop() {
        for entry in folder.flatten() {
            // Describes a link itself, not what it points to.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                folders.extend(std::fs::read_dir(entry.path()));
            } else if meta.nlink() == 1 || counted.insert((meta.dev(), meta.ino())) {
                total += meta.blocks() * BLOCK;
            }
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::os::unix::fs::PermissionsExt;

    fn watch(home: &Path, id: &str) -> CacheWatch {
        watch_caches(home).into_iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn size_counts_nested_files_once_and_ignores_links() {
        let dir = TempDir::new("size");
        let root = dir.path().join("cache");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(dir.path().join("outside"), vec![1; 400_000]).unwrap();
        std::fs::write(root.join("a/b/file"), vec![1; 100_000]).unwrap();
        let before = folder_size(&root).unwrap();
        assert!((100_000..200_000).contains(&before), "{before}");
        std::fs::hard_link(root.join("a/b/file"), root.join("a/same-file")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), root.join("link")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("a/loop")).unwrap();
        assert_eq!(folder_size(&root).unwrap(), before);
    }

    #[test]
    fn an_unreadable_folder_is_not_reported_as_empty() {
        let home = TempDir::new("trash");
        let trash = home.path().join(".Trash");
        std::fs::create_dir(&trash).unwrap();
        std::fs::set_permissions(&trash, PermissionsExt::from_mode(0o000)).unwrap();
        let watched = watch(home.path(), "trash");
        std::fs::set_permissions(&trash, PermissionsExt::from_mode(0o700)).unwrap();
        assert_eq!(watched.state, FolderState::NoAccess);
        assert_eq!((watched.bytes, watched.over_limit), (None, false));
        let missing = watch(home.path(), "npm");
        assert_eq!((missing.state, missing.bytes), (FolderState::Missing, None));
    }

    #[test]
    fn a_folder_is_over_its_limit_from_the_limit_up() {
        let check = |bytes| CacheWatch::measured("npm", bytes, GB, "x").over_limit;
        assert!(!check(GB - 1));
        assert!(check(GB));
    }
}
