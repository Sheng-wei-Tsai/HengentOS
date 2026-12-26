//! Opens a folder for a person. Changes nothing, so it needs no approval.

use crate::command::{CommandRunner, CommandSpec};
use crate::security_detail::SettingsPane;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const TIMEOUT_SECS: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenIn {
    Orca,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenError {
    /// Not a project, course or child worktree that is shown.
    UnknownPlace,
    /// Orca isn't installed, isn't running, or doesn't have this folder.
    NotInOrca,
    OpenFailed,
}

/// The terminal to use: Ghostty if it is installed.
pub fn terminal() -> PathBuf {
    let ghostty = Path::new("/Applications/Ghostty.app");
    if ghostty.exists() {
        ghostty.to_path_buf()
    } else {
        "/System/Applications/Utilities/Terminal.app".into()
    }
}

/// Opens one of a fixed set of System Settings pages.
pub fn open_settings(runner: &dyn CommandRunner, pane: SettingsPane) -> Result<(), OpenError> {
    let spec = CommandSpec::new(Path::new("/usr/bin/open"), &[pane.url()], TIMEOUT_SECS);
    match runner.run(&spec) {
        Ok(output) if output.success() => Ok(()),
        _ => Err(OpenError::OpenFailed),
    }
}

/// `folder` must come from `MissionPaths::resolve`.
pub fn open(
    runner: &dyn CommandRunner,
    orca: Option<&Path>,
    terminal: &Path,
    folder: &Path,
    app: OpenIn,
) -> Result<(), OpenError> {
    let folder = folder.to_str().ok_or(OpenError::OpenFailed)?;
    let run = |program: &Path, args: &[&str], error| {
        let spec = CommandSpec::new(program, args, TIMEOUT_SECS);
        match runner.run(&spec) {
            Ok(output) if output.success() => Ok(()),
            _ => Err(error),
        }
    };
    let launcher = Path::new("/usr/bin/open");
    match app {
        OpenIn::Orca => {
            let orca = orca.ok_or(OpenError::NotInOrca)?;
            let workspace = format!("path:{folder}");
            let activate = ["worktree", "activate", "--worktree", &workspace, "--json"];
            run(orca, &activate, OpenError::NotInOrca)?;
            run(launcher, &["-a", "Orca"], OpenError::OpenFailed)
        }
        OpenIn::Terminal => {
            let terminal = terminal.to_str().ok_or(OpenError::OpenFailed)?;
            run(launcher, &["-a", terminal, folder], OpenError::OpenFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};
    use std::sync::Mutex;

    struct Fake {
        fails: &'static str,
        calls: Mutex<Vec<String>>,
    }
    impl CommandRunner for Fake {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            assert!(spec.program.is_absolute());
            let call = spec.display();
            let failed = !self.fails.is_empty() && call.contains(self.fails);
            self.calls.lock().unwrap().push(call);
            Ok(CommandOutput {
                exit_code: Some(i32::from(failed)),
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    fn run(
        orca: Option<&str>,
        app: OpenIn,
        fails: &'static str,
    ) -> (Result<(), OpenError>, Vec<String>) {
        let runner = Fake {
            fails,
            calls: Mutex::default(),
        };
        let result = open(
            &runner,
            orca.map(Path::new),
            Path::new("/Applications/Synthetic.app"),
            Path::new("/synthetic/my app"),
            app,
        );
        (result, runner.calls.into_inner().unwrap())
    }

    #[test]
    fn orca_shows_the_workspace_and_comes_to_the_front() {
        let (result, calls) = run(Some("/synthetic/orca"), OpenIn::Orca, "");
        assert_eq!(result, Ok(()));
        assert_eq!(
            calls,
            [
                "orca worktree activate --worktree path:/synthetic/my app --json",
                "open -a Orca"
            ]
        );
    }

    #[test]
    fn folder_that_orca_does_not_have_says_so() {
        let (result, calls) = run(Some("/synthetic/orca"), OpenIn::Orca, "activate");
        assert_eq!((result, calls.len()), (Err(OpenError::NotInOrca), 1));
        assert_eq!(run(None, OpenIn::Orca, "").0, Err(OpenError::NotInOrca));
    }

    #[test]
    fn terminal_opens_in_the_folder() {
        let (result, calls) = run(None, OpenIn::Terminal, "");
        assert_eq!(result, Ok(()));
        assert_eq!(
            calls,
            ["open -a /Applications/Synthetic.app /synthetic/my app"]
        );
        assert_eq!(
            run(None, OpenIn::Terminal, "open").0,
            Err(OpenError::OpenFailed)
        );
    }

    #[test]
    fn settings_page_opens_with_its_fixed_address() {
        let runner = Fake {
            fails: "",
            calls: Mutex::default(),
        };
        assert_eq!(open_settings(&runner, SettingsPane::FileVault), Ok(()));
        assert_eq!(
            runner.calls.into_inner().unwrap(),
            [format!("open {}", SettingsPane::FileVault.url())]
        );
        let failing = Fake {
            fails: "open",
            calls: Mutex::default(),
        };
        assert_eq!(
            open_settings(&failing, SettingsPane::Firewall),
            Err(OpenError::OpenFailed)
        );
    }
}
