//! Works out what an action would do, without doing it.

use crate::SourceError;
use crate::actions::ActionError;
use crate::catalog::{AgentTools, LAUNCHCTL};
use crate::command::{CommandError, CommandOutput, CommandRunner, CommandSpec, MAX_OUTPUT_BYTES};
use crate::git::{Git, RepoDir};
use crate::health::folder_size;
use crate::launch_agents::{is_loaded, plist_path};
use crate::mission::{board_title, commit_subject};
use crate::project_tests::{TestTools, test_commands};
use crate::redact::count_keys;
use crate::updates::{UpdateTool, Via, installed_versions, outdated};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) const QUICK_TIMEOUT_SECS: u64 = 120;

/// One thing an approved action does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Run(CommandSpec),
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Goes on only if the command still prints `output`.
    Expect {
        command: CommandSpec,
        output: String,
    },
}

impl Step {
    /// As text, for showing to a person. Never executed.
    pub fn display(&self) -> String {
        match self {
            Self::Run(command) => command.display(),
            Self::Move { from, to } => format!("mv {} {}", from.display(), to.display()),
            Self::Expect { command, output } => {
                let output = if output.is_empty() { "nothing" } else { output };
                format!("{}  # must still print {output}", command.display())
            }
        }
    }

    pub fn run(&self, runner: &dyn CommandRunner) -> Result<CommandOutput, CommandError> {
        match self {
            Self::Run(command) => runner.run(command),
            Self::Move { from, to } => {
                let moved = move_file(from, to);
                Ok(CommandOutput {
                    exit_code: Some(i32::from(moved.is_err())),
                    stdout: String::new(),
                    stderr: moved.map_or_else(
                        |err| format!("{}: {err}", self.display()),
                        |()| String::new(),
                    ),
                })
            }
            Self::Expect { command, output } => {
                let found = runner.run(command)?;
                let is_same = found.success() && found.stdout.trim() == output;
                Ok(CommandOutput {
                    exit_code: Some(i32::from(!is_same)),
                    stdout: String::new(),
                    stderr: if is_same {
                        String::new()
                    } else {
                        format!("Changed in the meantime: {}\n", command.display())
                    },
                })
            }
        }
    }

    pub fn hash_into(&self, hash: &mut Sha256) {
        match self {
            Self::Run(command) => hash_command(command, hash),
            Self::Expect { command, output } => {
                hash_command(command, hash);
                hash.update([2]);
                hash.update(output);
            }
            Self::Move { from, to } => {
                for path in [from, to] {
                    hash.update([1]);
                    hash.update(path.as_os_str().as_encoded_bytes());
                }
            }
        }
        hash.update([0, 0]);
    }
}

fn hash_command(command: &CommandSpec, hash: &mut Sha256) {
    hash.update(command.program.as_os_str().as_encoded_bytes());
    for arg in &command.args {
        hash.update([0]);
        hash.update(arg);
    }
    if let Some(dir) = &command.dir {
        hash.update([3]);
        hash.update(dir.as_os_str().as_encoded_bytes());
    }
}

/// Never replaces a file that is already at `to`.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // A hard link fails if `to` exists, where a rename would replace it.
    std::fs::hard_link(from, to)?;
    std::fs::remove_file(from)
}

/// Why an action can't be approved until something else is sorted out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    NoBranch,
    NoRemote,
    /// Without one `git fetch`, every commit would look unpushed.
    NeverCompared,
    LooksLikeKeys,
    TooLargeToCheck,
    MainOnOtherBranch,
    MainHasChanges,
    ChildHasChanges,
    Conflicts,
    InBothFolders,
    /// mac-sentinel's upgrade policy leaves this package alone.
    SkippedByPolicy,
    /// Memory, heat or battery. Heavy work has to wait.
    MacTooBusy,
    /// The project has tests, but the tool that runs them isn't installed.
    TestToolMissing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoKind {
    /// Nothing was changed.
    NotNeeded,
    /// `Undo::command` reverses it.
    RunCommand,
    /// Tools download what was deleted when they need it.
    DownloadsAgain,
    /// The older version must be installed again by hand.
    ReinstallOlder,
    /// Others may already have what was sent.
    Published,
    Permanent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    pub kind: UndoKind,
    pub command: Option<String>,
}

impl From<UndoKind> for Undo {
    fn from(kind: UndoKind) -> Self {
        Self {
            kind,
            command: None,
        }
    }
}

impl Undo {
    fn run(command: String) -> Self {
        Self {
            kind: UndoKind::RunCommand,
            command: Some(command),
        }
    }
}

/// How to tell what an action would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// The tool has no dry run, so the command itself is the preview.
    ShowCommand {
        apply: CommandSpec,
        /// Folder whose size shows how much there is to gain.
        measure: Option<PathBuf>,
        undo: UndoKind,
    },
    /// `mac-sentinel upgrade --dry-run`: lists one `command:` line per change.
    SentinelUpgrade {
        dry_run: CommandSpec,
        apply: CommandSpec,
    },
    /// `brew upgrade --formula --dry-run <name>`, after checking that
    /// mac-sentinel's upgrade policy doesn't skip the formula.
    UpgradeFormula {
        dry_run: CommandSpec,
        apply: CommandSpec,
        name: String,
        /// mac-sentinel's `config/upgrade_policy.toml`.
        policy: Option<PathBuf>,
    },
    /// Prints one line per deletion and nothing when there is nothing to do.
    Lines {
        dry_run: CommandSpec,
        apply: CommandSpec,
    },
    /// `brew services info --json`, for a service that should end up running or not.
    Service {
        info: CommandSpec,
        run: bool,
        apply: CommandSpec,
        undo: CommandSpec,
    },
    /// Finder's own count and command, so no extra disk access is needed.
    Trash {
        count: CommandSpec,
        empty: CommandSpec,
    },
    SwitchAgent {
        tools: AgentTools,
        label: String,
        on: bool,
    },
    /// Sends commits the remote doesn't have yet.
    Push { git: PathBuf, repo: RepoDir },
    /// Merges a finished child worktree through agentos-pm, which also
    /// archives the worktree and updates the board.
    Merge {
        git: PathBuf,
        agentos_pm: PathBuf,
        board: PathBuf,
        repo: RepoDir,
        child: String,
        tests: TestTools,
    },
    /// Updates each tool in its own way, then everything else that
    /// mac-sentinel covers. One failure doesn't stop the rest.
    Update {
        brew: Option<PathBuf>,
        tools: Vec<UpdateTool>,
        /// mac-sentinel's dry run and command, for the other packages.
        others: Option<(CommandSpec, CommandSpec)>,
        policy: Option<PathBuf>,
    },
}

/// What a plan step found, before redaction.
pub(crate) struct Found {
    pub steps: Vec<Step>,
    /// Shown, and tied to the approval: if it changes, the approval is void.
    pub text: String,
    /// Shown only, because it may change by itself, such as a folder's size.
    pub notes: Vec<String>,
    pub has_work: bool,
    pub blocked: Option<Blocked>,
    pub is_dry_run: bool,
    pub undo: Undo,
    /// Runs the remaining steps even if one fails.
    pub keep_going: bool,
    /// Needs a Mac with room to spare.
    pub is_heavy: bool,
}

impl Found {
    fn new(steps: Vec<Step>, text: String, has_work: bool, undo: impl Into<Undo>) -> Self {
        Self {
            steps,
            text,
            notes: Vec::new(),
            has_work,
            blocked: None,
            is_dry_run: true,
            undo: undo.into(),
            keep_going: false,
            is_heavy: false,
        }
    }

    fn blocked(reason: Blocked, text: String) -> Self {
        Self {
            blocked: Some(reason),
            ..Self::new(Vec::new(), text, true, UndoKind::NotNeeded)
        }
    }
}

impl From<SourceError> for ActionError {
    fn from(err: SourceError) -> Self {
        match err {
            SourceError::Missing => Self::NotStarted,
            SourceError::TimedOut => Self::TimedOut,
            SourceError::Unreadable | SourceError::Planned => Self::PreviewFailed,
        }
    }
}

impl Plan {
    pub fn work_out(&self, runner: &dyn CommandRunner) -> Result<Found, ActionError> {
        let run = |spec: &CommandSpec| {
            let output = runner.run(spec)?;
            if output.success() {
                Ok(output.stdout)
            } else {
                Err(ActionError::PreviewFailed)
            }
        };
        let step = |spec: &CommandSpec| vec![Step::Run(spec.clone())];
        match self {
            Self::ShowCommand {
                apply,
                measure,
                undo,
            } => {
                let size = measure
                    .as_deref()
                    .and_then(|path| Some((path, folder_size(path).ok()?)));
                Ok(Found {
                    notes: size
                        .map(|(path, bytes)| {
                            format!("{}: {:.1} GB", path.display(), bytes as f64 / 1e9)
                        })
                        .into_iter()
                        .collect(),
                    is_dry_run: false,
                    ..Found::new(step(apply), String::new(), true, *undo)
                })
            }
            Self::SentinelUpgrade { dry_run, apply } => {
                let text = run(dry_run)?;
                let has_work = text.lines().any(|line| line.starts_with("command: "));
                Ok(Found::new(
                    step(apply),
                    text,
                    has_work,
                    UndoKind::ReinstallOlder,
                ))
            }
            Self::UpgradeFormula {
                dry_run,
                apply,
                name,
                policy,
            } => {
                if skipped_by_policy(policy.as_deref(), name)? {
                    let text = format!("{name}: skipped by mac-sentinel's upgrade policy");
                    return Ok(Found::blocked(Blocked::SkippedByPolicy, text));
                }
                let text = run(dry_run)?;
                let has_work = !text.trim().is_empty();
                Ok(Found::new(
                    step(apply),
                    text,
                    has_work,
                    UndoKind::ReinstallOlder,
                ))
            }
            Self::Lines { dry_run, apply } => {
                let text = run(dry_run)?;
                let has_work = !text.trim().is_empty();
                Ok(Found::new(
                    step(apply),
                    text,
                    has_work,
                    UndoKind::DownloadsAgain,
                ))
            }
            Self::Service {
                info,
                run: wanted,
                apply,
                undo,
            } => {
                let services: Vec<ServiceInfo> =
                    serde_json::from_str(&run(info)?).map_err(|_| ActionError::PreviewFailed)?;
                let service = services.first().ok_or(ActionError::PreviewFailed)?;
                let state = if service.running {
                    "running"
                } else {
                    "stopped"
                };
                Ok(Found::new(
                    step(apply),
                    format!("{}: {state}", service.name),
                    service.running != *wanted,
                    Undo::run(undo.display()),
                ))
            }
            Self::Trash { count, empty } => {
                let items: usize = run(count)?
                    .trim()
                    .parse()
                    .map_err(|_| ActionError::PreviewFailed)?;
                Ok(Found::new(
                    step(empty),
                    format!("Trash: {items} items"),
                    items > 0,
                    UndoKind::Permanent,
                ))
            }
            Self::SwitchAgent { tools, label, on } => switch_agent(runner, tools, label, *on),
            Self::Push { git, repo } => push(runner, git, repo),
            Self::Merge {
                git,
                agentos_pm,
                board,
                repo,
                child,
                tests,
            } => merge(runner, git, agentos_pm, board, repo, child, tests),
            Self::Update {
                brew,
                tools,
                others,
                policy,
            } => update(
                runner,
                brew.as_deref(),
                tools,
                others.as_ref(),
                policy.as_deref(),
            ),
        }
    }
}

#[derive(Deserialize)]
struct ServiceInfo {
    name: String,
    #[serde(default)]
    running: bool,
}

#[derive(Deserialize)]
struct AgentDefinition {
    #[serde(rename = "Label")]
    label: String,
    #[serde(default, rename = "Program")]
    program: Option<String>,
    #[serde(default, rename = "ProgramArguments")]
    arguments: Vec<String>,
}

/// Moves the agent's file in or out of the folder macOS starts agents from,
/// and starts or stops it now.
fn switch_agent(
    runner: &dyn CommandRunner,
    tools: &AgentTools,
    label: &str,
    on: bool,
) -> Result<Found, ActionError> {
    let run = |program: &str, args: &[&str]| {
        let output = runner.run(&CommandSpec::new(
            Path::new(program),
            args,
            QUICK_TIMEOUT_SECS,
        ))?;
        if output.success() {
            Ok(output.stdout)
        } else {
            Err(ActionError::PreviewFailed)
        }
    };
    let file_in = |on| {
        let path = plist_path(&tools.home, label, on);
        // Not a symlink: its target could change after the preview.
        let is_file = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
        is_file.then_some(path)
    };
    let (is_on, file) = match (file_in(true), file_in(false)) {
        (Some(_), Some(_)) => {
            return Ok(Found::blocked(Blocked::InBothFolders, label.to_string()));
        }
        (Some(file), None) => (true, file),
        (None, Some(file)) => (false, file),
        (None, None) => return Err(ActionError::PreviewFailed),
    };
    let is_running = is_loaded(&run(LAUNCHCTL, &["list"])?, label);
    let path = file.to_str().ok_or(ActionError::PreviewFailed)?;
    let json = run("/usr/bin/plutil", &["-convert", "json", "-o", "-", path])?;
    let agent: AgentDefinition =
        serde_json::from_str(&json).map_err(|_| ActionError::PreviewFailed)?;
    if agent.label != label {
        return Err(ActionError::PreviewFailed);
    }

    let wanted = plist_path(&tools.home, label, on);
    let wanted_path = wanted.to_str().ok_or(ActionError::PreviewFailed)?;
    let domain = format!("gui/{}", tools.uid);
    let target = format!("{domain}/{label}");
    let launchctl = |args: &[&str]| {
        Step::Run(CommandSpec::new(
            Path::new(LAUNCHCTL),
            args,
            QUICK_TIMEOUT_SECS,
        ))
    };
    let move_file = (is_on != on).then(|| Step::Move {
        from: file.clone(),
        to: wanted.clone(),
    });
    let mut steps = Vec::new();
    if on {
        steps.extend(move_file);
        if !is_running {
            // An agent that was ever disabled refuses to start without this.
            steps.push(launchctl(&["enable", &target]));
            steps.push(launchctl(&["bootstrap", &domain, wanted_path]));
        }
    } else {
        if is_running {
            steps.push(launchctl(&["bootout", &target]));
        }
        steps.extend(move_file);
    }

    let state = match (is_on, is_running) {
        (true, true) => "on, running",
        (true, false) => "on, not running",
        (false, true) => "off, still running",
        (false, false) => "off",
    };
    let starts = agent.program.into_iter().chain(agent.arguments);
    // The hash makes any edit to the file void the approval.
    let text = format!(
        "{label}: {state}\nstarts: {}\nfile sha256: {:x}",
        starts.collect::<Vec<_>>().join(" "),
        Sha256::digest(&json)
    );
    let (from, to) = (wanted.display(), plist_path(&tools.home, label, !on));
    let undo = if on {
        format!("launchctl bootout {target}\nmv {from} {}", to.display())
    } else {
        let to = to.display();
        format!("mv {from} {to}\nlaunchctl bootstrap {domain} {to}")
    };
    let has_work = !steps.is_empty();
    Ok(Found::new(steps, text, has_work, Undo::run(undo)))
}

fn push(runner: &dyn CommandRunner, program: &Path, repo: &RepoDir) -> Result<Found, ActionError> {
    const OUTGOING: [&str; 3] = ["HEAD", "--not", "--remotes=origin"];
    let git = Git {
        runner,
        program,
        dir: &repo.path,
    };
    let ask = |args: &[&str]| git.read(args)?.ok_or(ActionError::PreviewFailed);

    let head = ask(&["rev-parse", "--abbrev-ref", "HEAD"])?;
    let branch = head.trim();
    if branch == "HEAD" {
        return Ok(Found::blocked(Blocked::NoBranch, String::new()));
    }
    if !ask(&["remote"])?.lines().any(|remote| remote == "origin") {
        return Ok(Found::blocked(Blocked::NoRemote, String::new()));
    }
    let known = ask(&[
        "for-each-ref",
        "--count=1",
        "--format=%(refname)",
        "refs/remotes/origin",
    ])?;
    if known.trim().is_empty() {
        return Ok(Found::blocked(Blocked::NeverCompared, String::new()));
    }

    // Sent under another name, so a backup never changes the branch that
    // others use or that a website is built from.
    let remote_head = git.read(&["rev-parse", "--abbrev-ref", "origin/HEAD"])?;
    let is_default = matches!(branch, "main" | "master")
        || remote_head.is_some_and(|head| head.trim().strip_prefix("origin/") == Some(branch));
    let target = if is_default {
        format!("backup/{branch}")
    } else {
        branch.to_string()
    };

    let commits = ask(&[&["log", "--format=%h %s"], &OUTGOING[..]].concat())?;
    let count = commits.lines().count();
    let text = format!("{branch} → origin/{target} ({count} commits)\n{commits}");
    let refspec = format!("HEAD:refs/heads/{target}");
    let dir = repo.path.to_str().ok_or(ActionError::PreviewFailed)?;
    if count > 0 {
        let patch = ask(&[
            &[
                "log",
                "-p",
                "--format=",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--diff-merges=first-parent",
            ],
            &OUTGOING[..],
        ]
        .concat())?;
        if patch.len() as u64 >= MAX_OUTPUT_BYTES {
            return Ok(Found::blocked(Blocked::TooLargeToCheck, text));
        }
        if count_keys(&patch) > 0 {
            return Ok(Found::blocked(Blocked::LooksLikeKeys, text));
        }
        // Skips the repo's own hooks, which may do more than check.
        ask(&["push", "--dry-run", "--no-verify", "origin", &refspec])?;
    }
    let uncommitted = git.uncommitted()?.unwrap_or(0);
    let apply = CommandSpec::new(
        program,
        &["-C", dir, "push", "origin", &refspec],
        QUICK_TIMEOUT_SECS,
    );
    Ok(Found {
        notes: (uncommitted > 0)
            .then(|| format!("Not included: {uncommitted} uncommitted files"))
            .into_iter()
            .collect(),
        ..Found::new(vec![Step::Run(apply)], text, count > 0, UndoKind::Published)
    })
}

fn merge(
    runner: &dyn CommandRunner,
    program: &Path,
    agentos_pm: &Path,
    board: &Path,
    repo: &RepoDir,
    child: &str,
    tests: &TestTools,
) -> Result<Found, ActionError> {
    let git = Git {
        runner,
        program,
        dir: &repo.path,
    };
    let ask = |args: &[&str]| git.read(args)?.ok_or(ActionError::PreviewFailed);

    let mut named = git
        .child_worktrees()?
        .into_iter()
        .filter(|w| w.name == child);
    let (Some(worktree), None) = (named.next(), named.next()) else {
        return Err(ActionError::UnknownAction);
    };
    let base = git.base_branch()?;
    let branch = worktree.branch.as_str();
    let range = format!("{base}..{branch}");
    let tip = |name: &str| ask(&["rev-parse", "--short", name]);
    let (child_tip, base_tip) = (tip(branch)?, tip(base)?);
    let commits = ask(&["log", "--format=%h %s", &range])?;
    let files = ask(&["diff", "--stat=100", &format!("{base}...{branch}")])?;
    let count = commits.lines().count();
    // Naming both tips voids the approval if either side gets a new commit.
    let text = format!(
        "{branch} → {base} ({count} commits, {} into {})\n{commits}{files}",
        child_tip.trim(),
        base_tip.trim()
    );

    let in_child = Git {
        dir: &worktree.path,
        ..git
    };
    let current = ask(&["rev-parse", "--abbrev-ref", "HEAD"])?;
    let changes = ask(&["status", "--porcelain", "--untracked-files=no"])?;
    let blocked = if current.trim() != base {
        Some(Blocked::MainOnOtherBranch)
    } else if !changes.trim().is_empty() {
        Some(Blocked::MainHasChanges)
    } else if in_child.uncommitted()?.ok_or(ActionError::PreviewFailed)? > 0 {
        Some(Blocked::ChildHasChanges)
    } else {
        // Merges in memory only. Exit code 1 means conflicts.
        let trial = git.output(&["merge-tree", "--write-tree", "--name-only", base, branch])?;
        match trial.exit_code {
            Some(0) => None,
            Some(1) => Some(Blocked::Conflicts),
            _ => return Err(ActionError::PreviewFailed),
        }
    };
    if let Some(reason) = blocked {
        return Ok(Found::blocked(reason, text));
    }

    let Ok(test_runs) = test_commands(tests, &worktree.path) else {
        return Ok(Found::blocked(Blocked::TestToolMissing, text));
    };
    let missing = git.count(&["rev-list", "--count", &format!("{branch}..{base}")])?;
    let mut notes = Vec::new();
    if test_runs.is_empty() {
        notes.push("No tests found, so nothing is tested before the merge".to_string());
    } else if let Some(missing @ 1..) = missing {
        notes.push(format!(
            "{base} has {missing} commits that {branch} doesn't. The tests run without them"
        ));
    }

    // agentos-pm finds the card by this exact title.
    let title = board_title(board, &repo.name, child).unwrap_or_else(|| {
        let latest = commits.lines().next().unwrap_or_default();
        let subject = latest
            .split_once(' ')
            .map_or(latest, |(_, subject)| subject);
        commit_subject(subject).to_string()
    });
    let apply = CommandSpec::new(
        agentos_pm,
        &[
            "approve",
            &format!("--repo={}", repo.name),
            &format!("--child={child}"),
            &format!("--feature={title}"),
            // Never starts another agent, which could use up paid quota.
            "--no-launch",
            "--no-notify",
        ],
        QUICK_TIMEOUT_SECS,
    );
    let is_tested = !test_runs.is_empty();
    let mut steps: Vec<Step> = test_runs.into_iter().map(Step::Run).collect();
    if is_tested {
        // Tests take minutes. Work added since then was not tested.
        let expect = |dir: &Path, args: &[&str], output: &str| {
            let dir = dir.to_str().ok_or(ActionError::PreviewFailed)?;
            let args = [&["--no-optional-locks", "-C", dir], args].concat();
            Ok::<_, ActionError>(Step::Expect {
                command: CommandSpec::new(program, &args, QUICK_TIMEOUT_SECS),
                output: output.trim().to_string(),
            })
        };
        let rev = |name| ["rev-parse", "--short", name];
        let changes = ["status", "--porcelain", "--untracked-files=no"];
        steps.push(expect(&repo.path, &rev(branch), &child_tip)?);
        steps.push(expect(&repo.path, &rev(base), &base_tip)?);
        steps.push(expect(&worktree.path, &changes, "")?);
    }
    steps.push(Step::Run(apply));
    let undo = format!("git -C {} revert -m 1 <merge commit>", repo.path.display());
    Ok(Found {
        notes,
        is_heavy: is_tested,
        ..Found::new(steps, text, count > 0, Undo::run(undo))
    })
}

fn update(
    runner: &dyn CommandRunner,
    brew: Option<&Path>,
    tools: &[UpdateTool],
    others: Option<&(CommandSpec, CommandSpec)>,
    policy: Option<&Path>,
) -> Result<Found, ActionError> {
    let uses_brew = tools.iter().any(|tool| tool.package().is_some());
    let newer = match brew.filter(|_| uses_brew) {
        Some(brew) => outdated(runner, brew)?,
        None => Vec::new(),
    };
    let mut steps = Vec::new();
    let mut lines = Vec::new();
    for (tool, version) in tools.iter().zip(installed_versions(runner, tools)) {
        let name = tool.name;
        let is_skipped = match tool.package() {
            Some(package) => skipped_by_policy(policy, package)?,
            None => false,
        };
        let entry = newer
            .iter()
            .find(|e| Some(e.name.as_str()) == tool.package());
        let line = match (&tool.via, entry) {
            (Via::Elsewhere, _) => continue,
            _ if is_skipped => format!("{name}: skipped by mac-sentinel's upgrade policy"),
            (Via::Itself(_), _) => {
                steps.extend(tool.command(brew).map(Step::Run));
                let version = version.as_deref().unwrap_or("unknown version");
                format!("{name}: {version} → newest, if there is one")
            }
            (_, Some(entry)) => {
                steps.extend(tool.command(brew).map(Step::Run));
                format!("{name}: {} → {}", entry.installed, entry.latest)
            }
            (_, None) => format!("{name}: up to date"),
        };
        lines.push(line);
    }
    if let Some((dry_run, apply)) = others {
        let output = runner.run(dry_run)?;
        if !output.success() {
            return Err(ActionError::PreviewFailed);
        }
        if output.stdout.lines().any(|l| l.starts_with("command: ")) {
            steps.push(Step::Run(apply.clone()));
        }
        lines.push("Homebrew and mise packages:".to_string());
        lines.extend(output.stdout.lines().map(String::from));
    }
    let has_work = !steps.is_empty();
    Ok(Found {
        notes: running_note(runner, tools).into_iter().collect(),
        keep_going: true,
        ..Found::new(steps, lines.join("\n"), has_work, UndoKind::ReinstallOlder)
    })
}

/// Names the tools that are open now, since they keep running the old version.
fn running_note(runner: &dyn CommandRunner, tools: &[UpdateTool]) -> Option<String> {
    let ask = CommandSpec::new(Path::new("/bin/ps"), &["-Axo", "comm="], QUICK_TIMEOUT_SECS);
    let list = runner.run(&ask).ok()?.stdout;
    let is_running = |tool: &&UpdateTool| {
        let program = tool.program.file_name();
        list.lines()
            .any(|line| Path::new(line.trim()).file_name() == program)
    };
    let names: Vec<_> = tools.iter().filter(is_running).map(|t| t.name).collect();
    (!names.is_empty()).then(|| {
        format!(
            "Open now: {}. Let running work finish first, and restart them after the update",
            names.join(", ")
        )
    })
}

/// Reads mac-sentinel's skip list the way mac-sentinel does: no file means
/// "skip rust", and a list in the file replaces that default. A file that
/// can't be read or parsed stops the preview.
fn skipped_by_policy(policy: Option<&Path>, name: &str) -> Result<bool, ActionError> {
    #[derive(Deserialize)]
    struct Policy {
        skip_packages: Option<Vec<String>>,
    }
    let default = || vec!["rust".to_string()];
    let skip = match policy.map(std::fs::read_to_string) {
        None => default(),
        Some(Err(err)) if err.kind() == io::ErrorKind::NotFound => default(),
        Some(Err(_)) => return Err(ActionError::PreviewFailed),
        Some(Ok(text)) => toml::from_str::<Policy>(&text)
            .map_err(|_| ActionError::PreviewFailed)?
            .skip_packages
            .unwrap_or_else(default),
    };
    Ok(skip
        .iter()
        .any(|skipped| skipped.trim().eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn moving_never_replaces_a_file() {
        let dir = TempDir::new("move");
        let (from, to) = (dir.path().join("a"), dir.path().join("new/b"));
        std::fs::write(&from, "first").unwrap();
        move_file(&from, &to).unwrap();
        assert!(!from.exists());
        std::fs::write(&from, "second").unwrap();
        assert!(move_file(&from, &to).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "first");
        assert!(from.exists());
    }
}
