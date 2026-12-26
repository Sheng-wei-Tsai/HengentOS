//! Read-only git questions about one checkout.

use crate::SourceError;
use crate::command::{CommandOutput, CommandRunner, CommandSpec};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const TIMEOUT_SECS: u64 = 20;

/// A repo with the name it is shown under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoDir {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Copy)]
pub(crate) struct Git<'a> {
    pub runner: &'a dyn CommandRunner,
    pub program: &'a Path,
    pub dir: &'a Path,
}

/// Another checkout of the same repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Worktree {
    pub name: String,
    pub path: PathBuf,
    pub branch: String,
}

impl Git<'_> {
    pub fn output(&self, args: &[&str]) -> Result<CommandOutput, SourceError> {
        let dir = self.dir.to_str().ok_or(SourceError::Unreadable)?;
        // Reading must not take the lock a running git command may need.
        let args = [&["--no-optional-locks", "-C", dir], args].concat();
        Ok(self
            .runner
            .run(&CommandSpec::new(self.program, &args, TIMEOUT_SECS))?)
    }

    /// Standard output, or `None` if git refused the question.
    pub fn read(&self, args: &[&str]) -> Result<Option<String>, SourceError> {
        let output = self.output(args)?;
        Ok(output.success().then_some(output.stdout))
    }

    pub fn count(&self, args: &[&str]) -> Result<Option<usize>, SourceError> {
        Ok(self.read(args)?.and_then(|count| count.trim().parse().ok()))
    }

    /// Files with uncommitted changes, as paths below the repo. Leaves out an
    /// untracked `HANDOFF.md`, which a local tool writes by itself.
    pub fn changed_files(&self) -> Result<Option<Vec<String>>, SourceError> {
        Ok(self.read(&["status", "--porcelain"])?.map(|status| {
            status
                .lines()
                .filter(|line| *line != "?? HANDOFF.md")
                .filter_map(|line| line.get(3..))
                .map(String::from)
                .collect()
        }))
    }

    pub fn uncommitted(&self) -> Result<Option<usize>, SourceError> {
        Ok(self.changed_files()?.map(|files| files.len()))
    }

    /// `main`, or `master` in a repo without one.
    pub fn base_branch(&self) -> Result<&'static str, SourceError> {
        let main = ["rev-parse", "--verify", "--quiet", "refs/heads/main"];
        Ok(if self.read(&main)?.is_some() {
            "main"
        } else {
            "master"
        })
    }

    /// Every checkout except the main one, which git lists first.
    pub fn child_worktrees(&self) -> Result<Vec<Worktree>, SourceError> {
        let list = self.read(&["worktree", "list", "--porcelain"])?;
        Ok(parse_worktrees(&list.unwrap_or_default())
            .into_iter()
            .skip(1)
            .flatten()
            .collect())
    }
}

/// One entry per checkout. `None` for one without a branch.
fn parse_worktrees(list: &str) -> Vec<Option<Worktree>> {
    list.split("\n\n")
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let field = |name| entry.lines().find_map(|line| line.strip_prefix(name));
            let path = PathBuf::from(field("worktree ")?);
            Some(Worktree {
                name: path.file_name()?.to_str()?.to_string(),
                branch: field("branch refs/heads/")?.to_string(),
                path,
            })
        })
        .collect()
}

/// When a file was last changed, in Unix seconds.
pub(crate) fn modified_at(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let age = modified.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(age.as_secs()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktrees_are_named_by_folder_and_need_a_branch() {
        let list = "worktree /synthetic/projects/app\nHEAD 1\nbranch refs/heads/main\n\n\
            worktree /synthetic/work trees/fix-login\nHEAD 2\nbranch refs/heads/orca/fix-login\n\n\
            worktree /synthetic/detached\nHEAD 3\ndetached\n";
        let parsed = parse_worktrees(list);
        assert_eq!(parsed.len(), 3);
        assert_eq!(
            parsed[1],
            Some(Worktree {
                name: "fix-login".into(),
                path: "/synthetic/work trees/fix-login".into(),
                branch: "orca/fix-login".into(),
            })
        );
        assert_eq!(parsed[2], None);
    }
}
