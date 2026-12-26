//! Finds how a project runs its own tests, so a merge can run them first.

use crate::command::CommandSpec;
use std::path::{Path, PathBuf};

const TIMEOUT_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestTools {
    pub cargo: Option<PathBuf>,
    /// Runs JavaScript tools with the Node version the project asks for.
    pub mise: Option<PathBuf>,
    pub uv: Option<PathBuf>,
    pub go: Option<PathBuf>,
}

/// The test commands of the project in `dir`. Only files at its top level
/// count. Empty if it has no tests this can recognize.
///
/// `Err` names a tool that the tests need and this Mac doesn't have.
pub(crate) fn test_commands(
    tools: &TestTools,
    dir: &Path,
) -> Result<Vec<CommandSpec>, &'static str> {
    let has = |name: &str| dir.join(name).is_file();
    let command = |program: &Option<PathBuf>, name, args: &[&str]| {
        let program = program.as_ref().ok_or(name)?;
        Ok(CommandSpec::new(program, args, TIMEOUT_SECS).in_dir(dir))
    };
    let mut found = Vec::new();
    if has("Cargo.toml") {
        found.push(command(&tools.cargo, "cargo", &["test", "--workspace"])?);
    }
    if has_test_script(dir) {
        let manager = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("bun.lock") || has("bun.lockb") {
            "bun"
        } else if has("yarn.lock") {
            "yarn"
        } else {
            "npm"
        };
        let args = ["exec", "--", manager, "run", "test"];
        found.push(command(&tools.mise, "mise", &args)?);
    }
    let uses_pytest = std::fs::read_to_string(dir.join("pyproject.toml"))
        .is_ok_and(|text| text.contains("pytest"));
    if uses_pytest && has("uv.lock") {
        found.push(command(&tools.uv, "uv", &["run", "pytest", "-q"])?);
    }
    if has("go.mod") {
        found.push(command(&tools.go, "go", &["test", "./..."])?);
    }
    Ok(found)
}

fn has_test_script(dir: &Path) -> bool {
    let script = std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|package| Some(package["scripts"]["test"].as_str()?.to_string()));
    // `npm init` writes a script that only fails.
    script.is_some_and(|script| !script.trim().is_empty() && !script.contains("no test specified"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn tools() -> TestTools {
        let tool = |name: &str| Some(PathBuf::from("/synthetic/bin").join(name));
        TestTools {
            cargo: tool("cargo"),
            mise: tool("mise"),
            uv: tool("uv"),
            go: tool("go"),
        }
    }

    fn commands(files: &[(&str, &str)]) -> Vec<String> {
        let dir = TempDir::new("project-tests");
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let found = test_commands(&tools(), dir.path()).unwrap();
        assert!(found.iter().all(|c| c.dir.as_deref() == Some(dir.path())));
        found.iter().map(|c| c.args.join(" ")).collect()
    }

    #[test]
    fn each_kind_of_project_uses_its_own_tool() {
        const PACKAGE: &str = r#"{"scripts":{"test":"vitest run"}}"#;
        assert_eq!(commands(&[("Cargo.toml", "")]), ["test --workspace"]);
        assert_eq!(
            commands(&[("package.json", PACKAGE), ("bun.lock", "")]),
            ["exec -- bun run test"]
        );
        assert_eq!(
            commands(&[("package.json", PACKAGE), ("package-lock.json", "")]),
            ["exec -- npm run test"]
        );
        assert_eq!(
            commands(&[("pyproject.toml", "dev = [\"pytest>=8\"]"), ("uv.lock", "")]),
            ["run pytest -q"]
        );
        assert_eq!(commands(&[("go.mod", ""), ("Cargo.toml", "")]).len(), 2);
    }

    #[test]
    fn a_project_without_real_tests_has_no_commands() {
        assert!(commands(&[("README.md", "")]).is_empty());
        assert!(commands(&[("package.json", r#"{"scripts":{"build":"vite"}}"#)]).is_empty());
        let placeholder = r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#;
        assert!(commands(&[("package.json", placeholder)]).is_empty());
        assert!(commands(&[("pyproject.toml", "pytest"), ("package.json", "not json")]).is_empty());
    }

    #[test]
    fn a_missing_tool_is_an_error_not_a_skipped_test() {
        let dir = TempDir::new("project-tests-missing");
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        assert_eq!(
            test_commands(&TestTools::default(), dir.path()),
            Err("cargo")
        );
    }
}
