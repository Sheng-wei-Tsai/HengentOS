//! The user's own LaunchAgents: which exist and which are on.
//!
//! An agent that is on has its file in `~/Library/LaunchAgents`. One that is
//! off has it in `~/Library/LaunchAgents-disabled`, where macOS never looks.

use crate::SourceError;
use crate::command::{CommandRunner, CommandSpec};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Agents that can't be switched off here. mac-sentinel's scan feeds the
/// Security card, so turning it off would weaken a protection unnoticed.
const PROTECTED: [&str; 1] = ["com.apple."];

/// Daemons that use a lot of memory and are only needed now and then.
pub const HEAVY: [&str; 3] = [
    "homebrew.mxcl.mysql",
    "homebrew.mxcl.postgresql@15",
    "com.github.facebook.watchman",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchAgent {
    pub label: String,
    /// Starts at login.
    pub on: bool,
    /// launchd has it now. Differs from `on` if it was switched some other way.
    pub loaded: bool,
    pub heavy: bool,
}

pub fn plist_path(home: &Path, label: &str, on: bool) -> PathBuf {
    home.join(folder(on)).join(format!("{label}.plist"))
}

fn folder(on: bool) -> &'static str {
    if on {
        "Library/LaunchAgents"
    } else {
        "Library/LaunchAgents-disabled"
    }
}

/// Labels of agents that may be switched, on or off, sorted.
pub fn switchable(home: &Path) -> Vec<String> {
    let labels: BTreeSet<String> = [true, false]
        .iter()
        .filter_map(|on| std::fs::read_dir(home.join(folder(*on))).ok())
        .flat_map(|entries| entries.flatten())
        // Not a symlink: its target could change after the preview.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let label = name.strip_suffix(".plist")?;
            is_switchable(label).then(|| label.to_string())
        })
        .collect();
    labels.into_iter().collect()
}

fn is_switchable(label: &str) -> bool {
    label.starts_with(|c: char| c.is_ascii_alphanumeric())
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@'))
        && !label.contains(".mac-sentinel.")
        && !PROTECTED.iter().any(|prefix| label.starts_with(prefix))
}

/// Looks `label` up in the output of `launchctl list`.
pub(crate) fn is_loaded(list: &str, label: &str) -> bool {
    list.lines()
        .any(|line| line.split('\t').nth(2) == Some(label))
}

pub fn list_launch_agents(
    runner: &dyn CommandRunner,
    launchctl: &Path,
    home: &Path,
    labels: &[String],
) -> Result<Vec<LaunchAgent>, SourceError> {
    let output = runner.run(&CommandSpec::new(launchctl, &["list"], 20))?;
    if !output.success() {
        return Err(SourceError::Unreadable);
    }
    let mut agents: Vec<LaunchAgent> = labels
        .iter()
        .map(|label| LaunchAgent {
            on: plist_path(home, label, true).exists(),
            loaded: is_loaded(&output.stdout, label),
            heavy: HEAVY.contains(&label.as_str()),
            label: label.clone(),
        })
        .collect();
    agents.sort_by_key(|agent| !agent.heavy);
    Ok(agents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};
    use crate::test_support::TempDir;

    fn home_with(on: &[&str], off: &[&str]) -> TempDir {
        let home = TempDir::new("agents");
        for (folder, names) in [("LaunchAgents", on), ("LaunchAgents-disabled", off)] {
            let dir = home.path().join("Library").join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            for name in names {
                std::fs::write(dir.join(name), "").unwrap();
            }
        }
        home
    }

    #[test]
    fn offers_plain_user_agents_from_both_folders() {
        let home = home_with(
            &[
                "com.synthetic.b.plist",
                "com.apple.synthetic.plist",
                "org.example.mac-sentinel.scan.plist",
                "has space.plist",
                "-flag.plist",
                "notes.txt",
            ],
            &["homebrew.mxcl.postgresql@15.plist", "com.synthetic.b.plist"],
        );
        let link = home
            .path()
            .join("Library/LaunchAgents/com.synthetic.link.plist");
        std::os::unix::fs::symlink("/tmp/elsewhere", link).unwrap();
        assert_eq!(
            switchable(home.path()),
            ["com.synthetic.b", "homebrew.mxcl.postgresql@15"]
        );
        assert!(switchable(Path::new("/synthetic/none")).is_empty());
    }

    #[test]
    fn the_folder_decides_what_is_on_and_launchd_what_is_running() {
        struct Launchctl(i32);
        impl CommandRunner for Launchctl {
            fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
                assert_eq!(spec.args, ["list"]);
                Ok(CommandOutput {
                    exit_code: Some(self.0),
                    stdout: "PID\tStatus\tLabel\n-\t0\tcom.synthetic.a\n9\t0\tcom.synthetic.bb\n"
                        .into(),
                    stderr: String::new(),
                })
            }
        }
        let home = home_with(
            &["com.synthetic.a.plist", "com.synthetic.b.plist"],
            &["homebrew.mxcl.mysql.plist"],
        );
        let labels = switchable(home.path());
        let list = |code| {
            list_launch_agents(
                &Launchctl(code),
                Path::new("/bin/launchctl"),
                home.path(),
                &labels,
            )
        };
        let seen: Vec<_> = list(0)
            .unwrap()
            .into_iter()
            .map(|a| (a.label, a.on, a.loaded, a.heavy))
            .collect();
        assert_eq!(
            seen,
            [
                // Heavy daemons come first.
                ("homebrew.mxcl.mysql".to_string(), false, false, true),
                ("com.synthetic.a".to_string(), true, true, false),
                ("com.synthetic.b".to_string(), true, false, false),
            ]
        );
        assert_eq!(list(1), Err(SourceError::Unreadable));
    }
}
