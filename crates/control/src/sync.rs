//! Whether work on this Mac also exists somewhere else.
//!
//! Reads only. Nothing here contacts a remote, so "behind" is as of the last
//! `git fetch`.

use crate::SourceError;
use crate::command::{CommandRunner, CommandSpec};
use crate::git::{Git, RepoDir, modified_at};
use chrono::{Local, NaiveDateTime, TimeZone};
use serde::Serialize;
use std::path::Path;

/// Repos that hold this Mac's configuration.
pub const CONFIG_REPOS: [&str; 2] = ["dotfiles", "agent-dotfiles"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoLight {
    InSync,
    /// Something is uncommitted, unpushed or not pulled.
    Drift,
    /// Never compared with a remote, or unreadable.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoSync {
    pub name: String,
    pub light: RepoLight,
    pub uncommitted: Option<usize>,
    /// Commits that no remote branch has.
    pub unpushed: Option<usize>,
    /// Commits on the remote's main branch that this checkout lacks.
    pub behind: Option<usize>,
    /// Unix seconds of the last `git fetch`.
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderLight {
    UpToDate,
    /// The newest change is later than the last sync.
    Waiting,
    /// Running, but it doesn't say when it last synced.
    Running,
    NotRunning,
    NotInCloud,
    Missing,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderSync {
    pub id: &'static str,
    pub light: FolderLight,
    pub last_sync: Option<i64>,
    pub changed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStatus {
    pub folders: Vec<FolderSync>,
    pub repos: Vec<RepoSync>,
}

pub fn read_repos(runner: &dyn CommandRunner, git: &Path, repos: &[RepoDir]) -> Vec<RepoSync> {
    std::thread::scope(|scope| {
        let reads: Vec<_> = repos
            .iter()
            .map(|repo| (repo, scope.spawn(|| read_repo(runner, git, repo))))
            .collect();
        reads
            .into_iter()
            .map(|(repo, read)| {
                // One unreadable repo must not hide the others.
                read.join()
                    .unwrap_or(Err(SourceError::Unreadable))
                    .unwrap_or_else(|_| RepoSync {
                        name: repo.name.clone(),
                        light: RepoLight::Unknown,
                        uncommitted: None,
                        unpushed: None,
                        behind: None,
                        checked_at: None,
                    })
            })
            .collect()
    })
}

fn read_repo(
    runner: &dyn CommandRunner,
    program: &Path,
    repo: &RepoDir,
) -> Result<RepoSync, SourceError> {
    let git = Git {
        runner,
        program,
        dir: &repo.path,
    };
    let uncommitted = git.uncommitted()?.ok_or(SourceError::Unreadable)?;
    let known = git.read(&["for-each-ref", "--count=1", "refs/remotes"])?;
    let (mut unpushed, mut behind) = (None, None);
    // Without remote branches to compare with, every commit would look unpushed.
    if known.is_some_and(|refs| !refs.trim().is_empty()) {
        unpushed = git.count(&["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
        for branch in ["origin/HEAD", "origin/main"] {
            let range = format!("HEAD..refs/remotes/{branch}");
            behind = git.count(&["rev-list", "--count", &range])?;
            if behind.is_some() {
                break;
            }
        }
    }
    let light = if uncommitted > 0 || unpushed > Some(0) || behind > Some(0) {
        RepoLight::Drift
    } else if unpushed.is_some() {
        RepoLight::InSync
    } else {
        RepoLight::Unknown
    };
    Ok(RepoSync {
        name: repo.name.clone(),
        light,
        uncommitted: Some(uncommitted),
        unpushed,
        behind,
        checked_at: modified_at(&repo.path.join(".git/FETCH_HEAD")),
    })
}

/// When the newest file below `folder` was changed.
fn newest_change(folder: &Path) -> Option<i64> {
    let mut newest = None;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && entry.file_name() != ".DS_Store" {
                newest = newest.max(modified_at(&entry.path()));
            }
        }
    }
    newest
}

/// The Career folder, against iCloud Drive's own sync time.
pub fn read_icloud(runner: &dyn CommandRunner, folder: &Path) -> FolderSync {
    let result = |light, last_sync, changed_at| FolderSync {
        id: "career_icloud",
        light,
        last_sync,
        changed_at,
    };
    if !folder.is_dir() {
        return result(FolderLight::Missing, None, None);
    }
    let changed_at = newest_change(folder);
    let status = CommandSpec::new(
        Path::new("/usr/bin/brctl"),
        &["status", "com.apple.CloudDocs"],
        20,
    );
    let text = match runner.run(&status) {
        Ok(output) if output.success() => output.stdout,
        _ => return result(FolderLight::Unknown, None, changed_at),
    };
    // The folder is in iCloud only while "Desktop & Documents Folders" is on.
    if text.contains("Desktop & Documents: current=NO") {
        return result(FolderLight::NotInCloud, None, changed_at);
    }
    let last_sync = parse_last_sync(&text);
    let is_shared = text.contains("Desktop & Documents: current=YES");
    let light = match (last_sync, changed_at) {
        (Some(synced), changed) if is_shared => {
            if text.contains("caught-up") && changed.is_none_or(|changed| changed <= synced) {
                FolderLight::UpToDate
            } else {
                FolderLight::Waiting
            }
        }
        _ => FolderLight::Unknown,
    };
    result(light, last_sync, changed_at)
}

/// `last-sync:2026-12-20 22:09:17.641`, in local time.
fn parse_last_sync(status: &str) -> Option<i64> {
    let (_, rest) = status.split_once("last-sync:")?;
    let at = NaiveDateTime::parse_from_str(rest.get(..19)?, "%Y-%m-%d %H:%M:%S").ok()?;
    Some(Local.from_local_datetime(&at).earliest()?.timestamp())
}

/// Google Drive reports no sync time, so this only says if it can be syncing.
pub fn read_google_drive(home: &Path, is_running: bool) -> FolderSync {
    let is_installed = std::fs::read_dir(home.join("Library/CloudStorage"))
        .into_iter()
        .flatten()
        .flatten()
        // The rest of the name is the account's email address.
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("GoogleDrive-")
        });
    FolderSync {
        id: "google_drive",
        light: match (is_installed, is_running) {
            (false, _) => FolderLight::Missing,
            (true, true) => FolderLight::Running,
            (true, false) => FolderLight::NotRunning,
        },
        last_sync: None,
        changed_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};
    use crate::test_support::TempDir;
    use std::time::UNIX_EPOCH;

    type Answer = fn(&str) -> (i32, &'static str);

    /// Answers by the words of the command line.
    struct Fake(Answer);
    impl CommandRunner for Fake {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            let line = spec.args.join(" ");
            for word in ["fetch", "pull", "push"] {
                assert!(!line.split(' ').any(|w| w == word), "{line}");
            }
            let (exit_code, stdout) = (self.0)(&line);
            Ok(CommandOutput {
                exit_code: Some(exit_code),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        }
    }

    fn repo(answer: Answer) -> RepoSync {
        let dir = RepoDir {
            name: "dotfiles".into(),
            path: "/synthetic/dotfiles".into(),
        };
        read_repos(&Fake(answer), Path::new("/synthetic/git"), &[dir]).remove(0)
    }

    #[test]
    fn repo_with_nothing_outstanding_is_in_sync() {
        let repo = repo(|line| match line {
            l if l.contains("status") => (0, "?? HANDOFF.md\n"),
            l if l.contains("for-each-ref") => (0, "refs/remotes/origin/main\n"),
            _ => (0, "0\n"),
        });
        assert_eq!(repo.light, RepoLight::InSync);
        assert_eq!((repo.uncommitted, repo.unpushed), (Some(0), Some(0)));
    }

    #[test]
    fn any_outstanding_work_is_drift() {
        let dirty = repo(|line| match line {
            l if l.contains("status") => (0, " M zsh/.zshrc\n?? new file\n"),
            l if l.contains("for-each-ref") => (0, "refs/remotes/origin/main\n"),
            _ => (0, "0\n"),
        });
        assert_eq!(
            (dirty.light, dirty.uncommitted),
            (RepoLight::Drift, Some(2))
        );
        let json = serde_json::to_string(&dirty).unwrap();
        assert!(!json.contains("zshrc") && !json.contains("synthetic"));

        let unpushed = repo(|line| match line {
            l if l.contains("status") => (0, ""),
            l if l.contains("for-each-ref") => (0, "refs/remotes/origin/main\n"),
            l if l.contains("--not --remotes") => (0, "5\n"),
            _ => (0, "0\n"),
        });
        assert_eq!(
            (unpushed.light, unpushed.unpushed),
            (RepoLight::Drift, Some(5))
        );

        let behind = repo(|line| match line {
            l if l.contains("status") => (0, ""),
            l if l.contains("for-each-ref") => (0, "refs/remotes/origin/main\n"),
            // The remote's default branch is unknown, so main is used.
            l if l.contains("origin/HEAD") => (128, ""),
            l if l.contains("origin/main") => (0, "3\n"),
            _ => (0, "0\n"),
        });
        assert_eq!((behind.light, behind.behind), (RepoLight::Drift, Some(3)));
    }

    #[test]
    fn repo_never_compared_is_unknown_not_fully_unpushed() {
        let repo = repo(|line| match line {
            l if l.contains("status") => (0, ""),
            l if l.contains("for-each-ref") => (0, ""),
            l if l.contains("--remotes") => (0, "900\n"),
            _ => (128, ""),
        });
        assert_eq!(repo.light, RepoLight::Unknown);
        assert_eq!((repo.unpushed, repo.behind), (None, None));
    }

    #[test]
    fn unreadable_repo_keeps_its_row() {
        let repo = repo(|_| (128, ""));
        assert_eq!((repo.light, repo.uncommitted), (RepoLight::Unknown, None));
        assert_eq!(repo.name, "dotfiles");
    }

    /// iCloud last synced at 12:00 on a day in 2020, local time.
    const ICLOUD: &str = "1 containers matching 'com.apple.CloudDocs'\n\
        <c{1}m client:idle sync:has-synced-down last-sync:2020-06-01 12:00:00.500, requestID:1, caught-up, x>\n\
        \nDesktop & Documents: current=YES lastEnabled=(never)\n";

    fn career(changed: Option<&str>) -> TempDir {
        let dir = TempDir::new("career");
        if let Some(at) = changed {
            let file = std::fs::File::create(dir.path().join("cv.pdf")).unwrap();
            let at = NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").unwrap();
            let at = Local.from_local_datetime(&at).unwrap().timestamp();
            let at = UNIX_EPOCH + std::time::Duration::from_secs(at as u64);
            file.set_modified(at).unwrap();
        }
        dir
    }

    #[test]
    fn career_folder_waits_when_changed_after_the_last_sync() {
        let icloud = Fake(|line| {
            assert_eq!(line, "status com.apple.CloudDocs");
            (0, ICLOUD)
        });
        let before = career(Some("2020-06-01 11:59"));
        let synced = read_icloud(&icloud, before.path());
        assert_eq!(synced.light, FolderLight::UpToDate);
        assert_eq!(synced.last_sync.unwrap() - synced.changed_at.unwrap(), 60);
        let after = career(Some("2020-06-01 12:01"));
        assert_eq!(
            read_icloud(&icloud, after.path()).light,
            FolderLight::Waiting
        );
    }

    #[test]
    fn icloud_that_is_still_busy_is_not_up_to_date() {
        let dir = career(Some("2020-06-01 11:59"));
        let busy = read_icloud(
            &Fake(|_| {
                (
                    0,
                    "last-sync:2020-06-01 12:00:00.500, needs-sync\nDesktop & Documents: current=YES",
                )
            }),
            dir.path(),
        );
        assert_eq!(busy.light, FolderLight::Waiting);
    }

    #[test]
    fn icloud_is_never_assumed() {
        let dir = career(Some("2020-06-01 11:59"));
        let off = read_icloud(
            &Fake(|_| {
                (
                    0,
                    "last-sync:2020-06-01 12:00:00.500, caught-up\nDesktop & Documents: current=NO",
                )
            }),
            dir.path(),
        );
        assert_eq!(off.light, FolderLight::NotInCloud);
        let changed_format = read_icloud(&Fake(|_| (0, "something new")), dir.path());
        assert_eq!(changed_format.light, FolderLight::Unknown);
        let failed = read_icloud(&Fake(|_| (1, "")), dir.path());
        assert_eq!(failed.light, FolderLight::Unknown);
        let missing = read_icloud(&Fake(|_| (0, ICLOUD)), Path::new("/synthetic/none"));
        assert_eq!(missing.light, FolderLight::Missing);
    }

    #[test]
    fn google_drive_never_shows_the_account() {
        let home = TempDir::new("drive");
        assert_eq!(
            read_google_drive(home.path(), true).light,
            FolderLight::Missing
        );
        let account = "Library/CloudStorage/GoogleDrive-fake.person@example.com";
        std::fs::create_dir_all(home.path().join(account)).unwrap();
        assert_eq!(
            read_google_drive(home.path(), false).light,
            FolderLight::NotRunning
        );
        let running = read_google_drive(home.path(), true);
        assert_eq!(running.light, FolderLight::Running);
        assert!(
            !serde_json::to_string(&running)
                .unwrap()
                .contains("fake.person")
        );
    }
}
