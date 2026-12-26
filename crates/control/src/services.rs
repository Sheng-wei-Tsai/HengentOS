//! State of the on-demand development services Homebrew manages.

use crate::SourceError;
use crate::catalog::DEV_SERVICES;
use crate::command::{CommandRunner, CommandSpec};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DevService {
    pub name: String,
    pub running: bool,
}

/// Installed services from the allowlist. Others, such as a window manager,
/// are left out because HengentOS offers no action for them.
pub fn list_dev_services(
    runner: &dyn CommandRunner,
    brew: &Path,
) -> Result<Vec<DevService>, SourceError> {
    #[derive(Deserialize)]
    struct Row {
        name: String,
        #[serde(default)]
        status: String,
    }
    let spec = CommandSpec::new(brew, &["services", "list", "--json"], 30);
    let output = runner.run(&spec)?;
    if !output.success() {
        return Err(SourceError::Unreadable);
    }
    let rows: Vec<Row> =
        serde_json::from_str(&output.stdout).map_err(|_| SourceError::Unreadable)?;
    Ok(rows
        .into_iter()
        .filter(|row| DEV_SERVICES.contains(&row.name.as_str()))
        .map(|row| DevService {
            running: row.status == "started",
            name: row.name,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};

    struct Brew(Result<CommandOutput, CommandError>);
    impl CommandRunner for Brew {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            assert_eq!(spec.args, ["services", "list", "--json"]);
            self.0.clone()
        }
    }

    fn list(exit_code: i32, stdout: &str) -> Result<Vec<DevService>, SourceError> {
        let output = CommandOutput {
            exit_code: Some(exit_code),
            stdout: stdout.into(),
            stderr: String::new(),
        };
        list_dev_services(&Brew(Ok(output)), Path::new("/synthetic/brew"))
    }

    #[test]
    fn lists_only_allowlisted_services_without_paths() {
        let services = list(
            0,
            r#"[{"name": "mysql", "status": "started", "user": "fakeuser", "file": "/Users/fakeuser/a.plist"},
                {"name": "postgresql@17", "status": "none", "user": null, "file": "/opt/x"},
                {"name": "sketchybar", "status": "started"}]"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(services).unwrap(),
            serde_json::json!([{"name": "mysql", "running": true}, {"name": "postgresql@17", "running": false}])
        );
    }

    #[test]
    fn failures_are_not_an_empty_list() {
        assert_eq!(list(1, "[]"), Err(SourceError::Unreadable));
        assert_eq!(list(0, "Error"), Err(SourceError::Unreadable));
        let brew = Path::new("/synthetic/brew");
        let timed_out = list_dev_services(&Brew(Err(CommandError::TimedOut)), brew);
        assert_eq!(timed_out, Err(SourceError::TimedOut));
        let gone = list_dev_services(&Brew(Err(CommandError::NotStarted)), brew);
        assert_eq!(gone, Err(SourceError::Missing));
    }
}
