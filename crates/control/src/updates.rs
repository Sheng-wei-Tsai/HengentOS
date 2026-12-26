//! Which AI agents and tool managers are installed, how each one updates, and
//! what Homebrew knows to be outdated.
//!
//! A tool that Homebrew installed is updated by Homebrew, because its own
//! updater would leave Homebrew's records wrong. Others use their own updater.

use crate::SourceError;
use crate::command::{CommandRunner, CommandSpec};
use crate::git::modified_at;
use crate::security_detail::is_formula_name;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const VERSION_TIMEOUT_SECS: u64 = 20;
const LIST_TIMEOUT_SECS: u64 = 120;
const UPDATE_TIMEOUT_SECS: u64 = 15 * 60;

pub const CHECK: &str = "updates.check";
pub const ALL: &str = "updates.all";
pub const AGENTS: &str = "updates.agents";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Agent,
    /// Installs other tools.
    Manager,
}

struct Known {
    id: &'static str,
    name: &'static str,
    kind: ToolKind,
    program: &'static str,
    /// Its own update command. `None` if only a package manager updates it.
    update: Option<&'static [&'static str]>,
}

const fn agent(
    id: &'static str,
    name: &'static str,
    program: &'static str,
    update: Option<&'static [&'static str]>,
) -> Known {
    Known {
        id,
        name,
        kind: ToolKind::Agent,
        program,
        update,
    }
}

/// Update commands are listed only where the tool's own help confirms them.
const KNOWN: &[Known] = &[
    agent("claude", "Claude Code", "claude", Some(&["update"])),
    agent("codex", "Codex", "codex", Some(&["update"])),
    agent("agy", "Antigravity (agy)", "agy", Some(&["update"])),
    agent("cursor", "Cursor Agent", "cursor-agent", Some(&["update"])),
    agent(
        "copilot",
        "GitHub Copilot CLI",
        "copilot",
        Some(&["update"]),
    ),
    agent("opencode", "OpenCode", "opencode", Some(&["upgrade"])),
    agent("gemini", "Gemini CLI", "gemini", None),
    agent("grok", "Grok CLI", "grok", None),
    agent("aider", "Aider", "aider", None),
    agent("qwen", "Qwen Code", "qwen", None),
    agent("droid", "Droid", "droid", None),
    Known {
        id: "mise",
        name: "mise",
        kind: ToolKind::Manager,
        program: "mise",
        update: Some(&["self-update", "--yes"]),
    },
    Known {
        id: "uv",
        name: "uv",
        kind: ToolKind::Manager,
        program: "uv",
        update: Some(&["self", "update"]),
    },
];

/// Desktop apps that update themselves while open. Shown, never touched.
const APPS: &[&str] = &[
    "Antigravity",
    "Antigravity IDE",
    "ChatGPT",
    "Claude",
    "Claude Duet",
    "cmux",
    "CodexBar",
    "Cursor",
    "Grok Build",
    "LM Studio",
    "Ollama",
    "Orca",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Via {
    Cask(String),
    Formula(String),
    Itself(&'static [&'static str]),
    /// Installed some other way, such as npm. Shown without a button.
    Elsewhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateTool {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ToolKind,
    pub program: PathBuf,
    pub via: Via,
}

pub fn action_id(tool: &str) -> String {
    format!("updates.tool.{tool}")
}

impl UpdateTool {
    pub fn can_update(&self) -> bool {
        self.via != Via::Elsewhere
    }

    /// What updates it. `None` if nothing here can.
    pub(crate) fn command(&self, brew: Option<&Path>) -> Option<CommandSpec> {
        let with_brew = |flag, package: &String| {
            let args = ["upgrade", flag, package.as_str()];
            Some(CommandSpec::new(brew?, &args, UPDATE_TIMEOUT_SECS))
        };
        match &self.via {
            Via::Cask(package) => with_brew("--cask", package),
            Via::Formula(package) => with_brew("--formula", package),
            Via::Itself(args) => Some(CommandSpec::new(&self.program, args, UPDATE_TIMEOUT_SECS)),
            Via::Elsewhere => None,
        }
    }

    pub(crate) fn package(&self) -> Option<&str> {
        match &self.via {
            Via::Cask(package) | Via::Formula(package) => Some(package),
            Via::Itself(_) | Via::Elsewhere => None,
        }
    }

    pub(crate) fn installed_version(&self, runner: &dyn CommandRunner) -> Option<String> {
        let ask = CommandSpec::new(&self.program, &["--version"], VERSION_TIMEOUT_SECS);
        let output = runner.run(&ask).ok().filter(|output| output.success())?;
        parse_version(&output.stdout)
    }
}

/// Asks every tool at once, since some take seconds to answer.
pub(crate) fn installed_versions(
    runner: &dyn CommandRunner,
    tools: &[UpdateTool],
) -> Vec<Option<String>> {
    std::thread::scope(|scope| {
        let asked: Vec<_> = tools
            .iter()
            .map(|tool| scope.spawn(move || tool.installed_version(runner)))
            .collect();
        asked
            .into_iter()
            .map(|version| version.join().ok().flatten())
            .collect()
    })
}

/// Looks in the usual folders, in the order they come in `PATH`. Of a tool
/// installed twice, only the copy that runs is listed.
pub fn discover(home: &Path) -> Vec<UpdateTool> {
    let folders = [
        home.join(".local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        home.join(".opencode/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    discover_in(&folders)
}

fn discover_in(folders: &[PathBuf]) -> Vec<UpdateTool> {
    KNOWN
        .iter()
        .filter_map(|known| {
            let program = folders
                .iter()
                .map(|folder| folder.join(known.program))
                .find(|path| path.is_file())?;
            let real = program.canonicalize().ok()?;
            let via = match installed_by(&real) {
                Some(via) => via,
                None => known.update.map_or(Via::Elsewhere, Via::Itself),
            };
            Some(UpdateTool {
                id: known.id,
                name: known.name,
                kind: known.kind,
                program,
                via,
            })
        })
        .collect()
}

/// The package manager a program's real path belongs to, if any.
fn installed_by(real: &Path) -> Option<Via> {
    let parts: Vec<&str> = real.iter().filter_map(|part| part.to_str()).collect();
    let after = |folder| {
        let at = parts.iter().position(|part| *part == folder)?;
        parts.get(at + 1).copied().filter(|n| is_formula_name(n))
    };
    if let Some(package) = after("Caskroom") {
        return Some(Via::Cask(package.to_string()));
    }
    if let Some(package) = after("Cellar") {
        return Some(Via::Formula(package.to_string()));
    }
    parts.contains(&"node_modules").then_some(Via::Elsewhere)
}

/// The first word that looks like a version: `opencode v2.6.4` is `2.6.4`.
fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|word| {
            word.trim_start_matches('v')
                .trim_end_matches([',', ';', '.'])
        })
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.'))
        .map(|word| word.chars().take(40).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outdated {
    pub name: String,
    pub installed: String,
    pub latest: String,
}

#[derive(Deserialize)]
struct OutdatedList {
    formulae: Vec<OutdatedEntry>,
    casks: Vec<OutdatedEntry>,
}

#[derive(Deserialize)]
struct OutdatedEntry {
    name: String,
    installed_versions: Vec<String>,
    current_version: String,
    #[serde(default)]
    pinned: bool,
}

/// Everything newer in Homebrew's saved list. Includes apps that also update
/// themselves, which plain `brew outdated` leaves out.
pub(crate) fn outdated(
    runner: &dyn CommandRunner,
    brew: &Path,
) -> Result<Vec<Outdated>, SourceError> {
    let args = ["outdated", "--json=v2", "--greedy"];
    let output = runner.run(&CommandSpec::new(brew, &args, LIST_TIMEOUT_SECS))?;
    // Homebrew may exit with 1 when something is outdated.
    let list: OutdatedList =
        serde_json::from_str(&output.stdout).map_err(|_| SourceError::Unreadable)?;
    Ok(list
        .formulae
        .into_iter()
        .chain(list.casks)
        .map(|entry| (entry.installed_versions.join(", "), entry))
        // A `latest` cask has no version to compare.
        .filter(|(installed, entry)| !entry.pinned && *installed != entry.current_version)
        .map(|(installed, entry)| Outdated {
            name: entry.name,
            installed,
            latest: entry.current_version,
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    Available,
    Current,
    /// Only its own updater knows, and asking would already update it.
    AsksItself,
    /// Not installed in a way this app can update.
    NotManaged,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ToolKind,
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub state: UpdateState,
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppVersion {
    pub name: &'static str,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateStatus {
    /// When Homebrew's list was last downloaded.
    pub list_updated_at: Option<i64>,
    pub tools: Vec<ToolStatus>,
    /// Outdated Homebrew packages that are not in `tools`.
    pub packages: Vec<Outdated>,
    pub apps: Vec<AppVersion>,
}

/// Reads versions and Homebrew's saved list. Downloads nothing.
pub fn read_updates(
    runner: &dyn CommandRunner,
    brew: Option<&Path>,
    tools: &[UpdateTool],
    home: &Path,
    apps_dir: &Path,
) -> UpdateStatus {
    let versions = installed_versions(runner, tools);
    let outdated = brew.and_then(|brew| outdated(runner, brew).ok());
    let status = |(tool, installed): (&UpdateTool, Option<String>)| {
        let newer = tool
            .package()
            .and_then(|name| outdated.as_ref()?.iter().find(|entry| entry.name == name));
        let state = match (&tool.via, &outdated, newer) {
            (Via::Elsewhere, ..) => UpdateState::NotManaged,
            (Via::Itself(_), ..) => UpdateState::AsksItself,
            (_, None, _) => UpdateState::Unknown,
            (_, Some(_), Some(_)) => UpdateState::Available,
            (_, Some(_), None) => UpdateState::Current,
        };
        ToolStatus {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            installed,
            latest: newer.map(|entry| entry.latest.clone()),
            state,
            action_id: tool.can_update().then(|| action_id(tool.id)),
        }
    };
    let statuses = tools.iter().zip(versions).map(status).collect();
    let is_tool = |name: &str| tools.iter().any(|tool| tool.package() == Some(name));
    UpdateStatus {
        list_updated_at: list_updated_at(home),
        tools: statuses,
        packages: outdated
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| !is_tool(&entry.name))
            .collect(),
        apps: app_versions(runner, apps_dir),
    }
}

fn list_updated_at(home: &Path) -> Option<i64> {
    let entries = std::fs::read_dir(home.join("Library/Caches/Homebrew/api")).ok()?;
    entries
        .filter_map(|entry| modified_at(&entry.ok()?.path()))
        .max()
}

fn app_versions(runner: &dyn CommandRunner, apps_dir: &Path) -> Vec<AppVersion> {
    let version = |name: &&'static str| {
        let info = apps_dir.join(format!("{name}.app/Contents/Info.plist"));
        let path = info.is_file().then(|| info.to_str())??;
        let args = [
            "-extract",
            "CFBundleShortVersionString",
            "raw",
            "-o",
            "-",
            path,
        ];
        let ask = CommandSpec::new(Path::new("/usr/bin/plutil"), &args, VERSION_TIMEOUT_SECS);
        let output = runner.run(&ask).ok().filter(|output| output.success())?;
        Some(AppVersion {
            name,
            version: parse_version(&output.stdout)?,
        })
    };
    APPS.iter().filter_map(version).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};
    use crate::test_support::TempDir;

    struct Fake;

    impl CommandRunner for Fake {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            let program = spec.program.file_name().unwrap().to_str().unwrap();
            let stdout = match program {
                "brew" => {
                    assert_eq!(spec.args[0], "outdated", "reading must not change anything");
                    r#"{"formulae":[
                        {"name":"jq","installed_versions":["1.7"],"current_version":"1.8","pinned":false},
                        {"name":"held","installed_versions":["1"],"current_version":"2","pinned":true}],
                       "casks":[
                        {"name":"codex","installed_versions":["0.1.0"],"current_version":"0.2.0"},
                        {"name":"font-x","installed_versions":["latest"],"current_version":"latest"}]}"#
                }
                "codex" => "codex-cli 0.1.0\n",
                "agy" => "1.6.3\n",
                _ => return Err(CommandError::NotStarted),
            };
            Ok(CommandOutput {
                exit_code: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        }
    }

    fn tool(id: &'static str, via: Via) -> UpdateTool {
        UpdateTool {
            id,
            name: id,
            kind: ToolKind::Agent,
            program: Path::new("/synthetic/bin").join(id),
            via,
        }
    }

    #[test]
    fn homebrew_updates_what_homebrew_installed() {
        let dir = TempDir::new("updates");
        let root = dir.path();
        let link = |real: &str, bin: &str| {
            let real = root.join(real);
            std::fs::create_dir_all(real.parent().unwrap()).unwrap();
            std::fs::write(&real, "").unwrap();
            std::fs::create_dir_all(root.join("bin")).unwrap();
            std::os::unix::fs::symlink(real, root.join("bin").join(bin)).unwrap();
        };
        link("Caskroom/claude-code@latest/2.1/claude", "claude");
        link("Cellar/gemini-cli/1.0/bin/gemini", "gemini");
        link("lib/node_modules/@openai/codex/bin/codex.js", "codex");
        link("share/agy", "agy");
        link("share/grok", "grok");
        let found = discover_in(&[root.join("bin")]);
        let via = |id: &str| &found.iter().find(|t| t.id == id).unwrap().via;
        assert_eq!(*via("claude"), Via::Cask("claude-code@latest".into()));
        assert_eq!(*via("gemini"), Via::Formula("gemini-cli".into()));
        assert_eq!(*via("codex"), Via::Elsewhere);
        assert_eq!(*via("agy"), Via::Itself(&["update"]));
        assert_eq!(*via("grok"), Via::Elsewhere, "no confirmed updater");
        assert_eq!(found.len(), 5);
    }

    #[test]
    fn status_says_only_what_is_known() {
        let dir = TempDir::new("updates-status");
        let tools = [
            tool("codex", Via::Cask("codex".into())),
            tool("agy", Via::Itself(&["update"])),
            tool("copilot", Via::Cask("copilot-cli".into())),
            tool("gemini", Via::Elsewhere),
        ];
        let brew = Path::new("/synthetic/bin/brew");
        let status = read_updates(&Fake, Some(brew), &tools, dir.path(), dir.path());
        let states: Vec<_> = status.tools.iter().map(|t| t.state).collect();
        use UpdateState::*;
        assert_eq!(states, [Available, AsksItself, Current, NotManaged]);
        assert_eq!(status.tools[0].installed.as_deref(), Some("0.1.0"));
        assert_eq!(status.tools[0].latest.as_deref(), Some("0.2.0"));
        assert_eq!(status.tools[2].installed, None);
        assert_eq!(status.tools[3].action_id, None);
        let names: Vec<_> = status.packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["jq"], "no pinned, versionless or listed package");

        let without_brew = read_updates(&Fake, None, &tools, dir.path(), dir.path());
        assert_eq!(without_brew.tools[0].state, Unknown);
    }

    #[test]
    fn versions_are_found_in_different_outputs() {
        for (text, version) in [
            ("2.1.356 (Claude Code)", Some("2.1.356")),
            ("opencode v2.6.4", Some("2.6.4")),
            ("2026.12.15-99da7c2\n", Some("2026.12.15-99da7c2")),
            ("GitHub Copilot CLI 1.0.129.\n", Some("1.0.129")),
            ("command not found", None),
        ] {
            assert_eq!(parse_version(text).as_deref(), version);
        }
    }

    #[test]
    fn tool_ids_are_unique() {
        let mut ids: Vec<_> = KNOWN.iter().map(|known| known.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), KNOWN.len());
    }
}
