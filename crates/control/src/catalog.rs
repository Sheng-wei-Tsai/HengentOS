//! The fixed list of things HengentOS can do.

use crate::ModuleId;
use crate::actions::ActionError;
use crate::command::CommandSpec;
use crate::git::RepoDir;
use crate::launch_agents::switchable;
use crate::mission::MissionPaths;
use crate::plan::{Plan, QUICK_TIMEOUT_SECS, UndoKind};
use crate::project_tests::TestTools;
use crate::security::{default_db, latest_scan, open_read_only};
use crate::security_detail::package_from_action_id;
use crate::sync::CONFIG_REPOS;
use crate::updates::{self, ToolKind, UpdateTool};
use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const LONG_TIMEOUT_SECS: u64 = 30 * 60;

pub const LAUNCHCTL: &str = "/bin/launchctl";

/// Homebrew services that may be started and stopped from HengentOS.
pub const DEV_SERVICES: &[&str] = &[
    "mysql",
    "mysql@8.0",
    "postgresql@14",
    "postgresql@15",
    "postgresql@16",
    "postgresql@17",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Reads, and at most stores what it read.
    RefreshesData,
    ChangesSoftware,
    DeletesCache,
    /// Deletes files for good.
    DeletesFiles,
    ChangesService,
    SendsToRemote,
    ChangesRepo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Action {
    pub id: String,
    pub module: ModuleId,
    pub effect: Effect,
    /// `None` when a required tool is missing.
    pub plan: Option<Plan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActionDescriptor {
    pub id: String,
    pub module: ModuleId,
    pub effect: Effect,
    pub available: bool,
}

/// Where the tools behind the actions are installed, and what they may act on.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub brew: Option<PathBuf>,
    pub uv: Option<PathBuf>,
    pub npm: Option<PathBuf>,
    pub pnpm: Option<PathBuf>,
    pub watchman: Option<PathBuf>,
    pub git: Option<PathBuf>,
    pub orca: Option<PathBuf>,
    pub agentos_pm: Option<PathBuf>,
    pub sentinel_project: Option<PathBuf>,
    /// mac-sentinel's scan database, which decides what may be upgraded alone.
    pub sentinel_db: Option<PathBuf>,
    pub google_drive: Option<PathBuf>,
    /// Repos with a sync light: this Mac's configuration and the key projects.
    pub sync_repos: Vec<RepoDir>,
    /// Repos whose child worktrees may be merged.
    pub projects: Vec<RepoDir>,
    pub board: PathBuf,
    pub agents: Option<AgentTools>,
    /// AI agents and tool managers, with how each one updates.
    pub updatable: Vec<UpdateTool>,
    pub tests: TestTools,
}

/// What switching LaunchAgents needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTools {
    pub home: PathBuf,
    pub uid: u32,
    /// From `launch_agents::switchable`.
    pub labels: Vec<String>,
}

impl Tools {
    pub fn discover(paths: &MissionPaths) -> Self {
        let installed = |path: &str| Some(PathBuf::from(path)).filter(|p| p.exists());
        let home = &paths.home;
        let linked = |name: &str| Some(home.join(".local/bin").join(name)).filter(|p| p.is_file());
        let config = [
            home.join(CONFIG_REPOS[0]),
            paths.projects_dir.join(CONFIG_REPOS[1]),
        ];
        let mut sync_repos: Vec<RepoDir> = CONFIG_REPOS
            .iter()
            .zip(config)
            .filter(|(_, path)| path.join(".git").exists())
            .map(|(name, path)| RepoDir {
                name: name.to_string(),
                path,
            })
            .collect();
        for repo in paths.key_projects() {
            if !sync_repos.contains(&repo) {
                sync_repos.push(repo);
            }
        }
        Self {
            brew: installed("/opt/homebrew/bin/brew"),
            uv: installed("/opt/homebrew/bin/uv"),
            npm: installed("/opt/homebrew/bin/npm"),
            pnpm: installed("/opt/homebrew/bin/pnpm"),
            watchman: installed("/opt/homebrew/bin/watchman"),
            git: installed("/opt/homebrew/bin/git").or_else(|| installed("/usr/bin/git")),
            orca: linked("orca"),
            agentos_pm: linked("agentos-pm"),
            sentinel_project: Some(paths.projects_dir.join("mac-sentinel"))
                .filter(|p| p.join("pyproject.toml").is_file()),
            sentinel_db: Some(default_db(home)).filter(|p| p.is_file()),
            google_drive: installed("/Applications/Google Drive.app"),
            updatable: updates::discover(home),
            tests: TestTools {
                cargo: Some(home.join(".cargo/bin/cargo")).filter(|p| p.is_file()),
                mise: linked("mise").or_else(|| installed("/opt/homebrew/bin/mise")),
                uv: installed("/opt/homebrew/bin/uv").or_else(|| linked("uv")),
                go: installed("/opt/homebrew/bin/go"),
            },
            sync_repos,
            projects: paths.projects(),
            board: paths.board(),
            agents: std::fs::metadata(home).ok().map(|meta| AgentTools {
                home: home.clone(),
                uid: meta.uid(),
                labels: switchable(home),
            }),
        }
    }
}

pub struct Catalog {
    actions: Vec<Action>,
    tools: Tools,
}

impl Catalog {
    pub fn new(tools: &Tools) -> Self {
        Self {
            actions: fixed_actions(tools),
            tools: tools.clone(),
        }
    }

    /// Looks an id up. Nothing in an id is ever used as a path or a command.
    pub(crate) fn find(&self, id: &str) -> Result<(Effect, Plan), ActionError> {
        let action = match self.actions.iter().find(|action| action.id == id) {
            Some(action) => action.clone(),
            None => self
                .merge_action(id)
                .or_else(|| self.package_action(id))
                .ok_or(ActionError::UnknownAction)?,
        };
        Ok((action.effect, action.plan.ok_or(ActionError::Unavailable)?))
    }

    /// Child worktrees come and go while the app runs, so these aren't listed.
    /// The preview refuses a child that git doesn't list for that repo.
    fn merge_action(&self, id: &str) -> Option<Action> {
        let (repo, child) = self.tools.projects.iter().find_map(|repo| {
            let child = id.strip_prefix(&merge_action_id(&repo.name, ""))?;
            (!child.is_empty()).then_some((repo, child))
        })?;
        let tools = self.tools.git.as_ref().zip(self.tools.agentos_pm.as_ref());
        Some(Action {
            id: id.to_string(),
            module: ModuleId::Workstation,
            effect: Effect::ChangesRepo,
            plan: tools.map(|(git, agentos_pm)| Plan::Merge {
                git: git.clone(),
                agentos_pm: agentos_pm.clone(),
                board: self.tools.board.clone(),
                repo: repo.clone(),
                child: child.to_string(),
                tests: self.tools.tests.clone(),
            }),
        })
    }

    /// Upgrades one Homebrew formula. Only a formula that mac-sentinel's latest
    /// scan found outdated has this action, so the id can't name anything else.
    fn package_action(&self, id: &str) -> Option<Action> {
        let name = package_from_action_id(id)?;
        let db = open_read_only(self.tools.sentinel_db.as_ref()?).ok()?;
        let (_, scan) = latest_scan(&db).ok()?;
        if !scan.has_outdated_formula(name) {
            return None;
        }
        let brew = |args: &[&str]| {
            let brew = self.tools.brew.as_ref()?;
            Some(CommandSpec::new(brew, args, LONG_TIMEOUT_SECS))
        };
        let policy = upgrade_policy(&self.tools);
        Some(Action {
            id: id.to_string(),
            module: ModuleId::Security,
            effect: Effect::ChangesSoftware,
            plan: brew(&["upgrade", "--formula", "--dry-run", name])
                .zip(brew(&["upgrade", "--formula", name]))
                .map(|(dry_run, apply)| Plan::UpgradeFormula {
                    dry_run,
                    apply,
                    name: name.to_string(),
                    policy,
                }),
        })
    }

    pub fn descriptors(&self) -> Vec<ActionDescriptor> {
        self.actions
            .iter()
            .map(|action| ActionDescriptor {
                id: action.id.clone(),
                module: action.module,
                effect: action.effect,
                available: action.plan.is_some(),
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn plans(&self) -> impl Iterator<Item = (&str, &Plan)> {
        self.actions
            .iter()
            .filter_map(|action| Some((action.id.as_str(), action.plan.as_ref()?)))
    }
}

/// mac-sentinel's list of packages to leave alone.
fn upgrade_policy(tools: &Tools) -> Option<PathBuf> {
    let project = tools.sentinel_project.as_ref()?;
    Some(project.join("config/upgrade_policy.toml"))
}

pub(crate) fn merge_action_id(repo: &str, child: &str) -> String {
    format!("project.{repo}.merge.{child}")
}

fn fixed_actions(tools: &Tools) -> Vec<Action> {
    use Effect::*;
    use ModuleId::{Security, Workstation};

    let command = |program: &Option<PathBuf>, args: &[&str], timeout| {
        Some(CommandSpec::new(program.as_ref()?, args, timeout))
    };
    let show = |program: &Option<PathBuf>, args: &[&str], undo, measure: Option<PathBuf>| {
        Some(Plan::ShowCommand {
            apply: command(program, args, LONG_TIMEOUT_SECS)?,
            measure,
            undo,
        })
    };
    let sentinel = |args: &[&str]| {
        let project = tools.sentinel_project.as_ref()?.to_str()?;
        let base = ["run", "--project", project, "mac-sentinel"];
        command(&tools.uv, &[&base, args].concat(), LONG_TIMEOUT_SECS)
    };
    let sentinel_upgrade = |flags: &[&str]| {
        let apply = [&["upgrade"], flags].concat();
        let dry_run = [apply.as_slice(), &["--dry-run"]].concat();
        Some(Plan::SentinelUpgrade {
            dry_run: sentinel(&dry_run)?,
            apply: sentinel(&apply)?,
        })
    };
    let brew = |args: &[&str]| command(&tools.brew, args, LONG_TIMEOUT_SECS);
    let in_home = |path: &str| tools.agents.as_ref().map(|agents| agents.home.join(path));
    let finder = |script: &str| {
        CommandSpec::new(
            Path::new("/usr/bin/osascript"),
            &["-e", &format!("tell application \"Finder\" to {script}")],
            QUICK_TIMEOUT_SECS,
        )
    };

    let mut actions = Vec::new();
    let mut add = |id: &str, module, effect, plan| {
        actions.push(Action {
            id: id.to_string(),
            module,
            effect,
            plan,
        });
    };

    add(
        "security.rescan",
        Security,
        RefreshesData,
        sentinel(&["scan", "--offline"]).map(|apply| Plan::ShowCommand {
            apply,
            measure: None,
            undo: UndoKind::NotNeeded,
        }),
    );
    add(
        "security.patch",
        Security,
        ChangesSoftware,
        sentinel_upgrade(&["--security-only"]),
    );
    add(
        "workstation.upgrade",
        Workstation,
        ChangesSoftware,
        sentinel_upgrade(&[]),
    );
    let update = |tools_to_update: Vec<UpdateTool>, others| Plan::Update {
        brew: tools.brew.clone(),
        tools: tools_to_update,
        others,
        policy: upgrade_policy(tools),
    };
    let updatable = || tools.updatable.iter().filter(|tool| tool.can_update());
    let agents: Vec<_> = updatable()
        .filter(|tool| tool.kind == ToolKind::Agent)
        .cloned()
        .collect();
    let others = sentinel(&["upgrade", "--dry-run"]).zip(sentinel(&["upgrade"]));
    add(
        updates::CHECK,
        Workstation,
        RefreshesData,
        show(&tools.brew, &["update"], UndoKind::NotNeeded, None),
    );
    add(
        updates::ALL,
        Workstation,
        ChangesSoftware,
        others.map(|others| update(updatable().cloned().collect(), Some(others))),
    );
    add(
        updates::AGENTS,
        Workstation,
        ChangesSoftware,
        (!agents.is_empty()).then(|| update(agents, None)),
    );
    for tool in updatable() {
        let plan = update(vec![tool.clone()], None);
        let id = updates::action_id(tool.id);
        add(&id, Workstation, ChangesSoftware, Some(plan));
    }
    add(
        "workstation.brew_cleanup",
        Workstation,
        DeletesCache,
        brew(&["cleanup", "--dry-run"])
            .zip(brew(&["cleanup"]))
            .map(|(dry_run, apply)| Plan::Lines { dry_run, apply }),
    );
    for (id, program, args, folder) in [
        (
            "workstation.npm_cache_clean",
            &tools.npm,
            &["cache", "clean", "--force"][..],
            Some(".npm/_cacache"),
        ),
        (
            "workstation.uv_cache_prune",
            &tools.uv,
            &["cache", "prune"],
            Some(".cache/uv"),
        ),
        (
            "workstation.pnpm_store_prune",
            &tools.pnpm,
            &["store", "prune"],
            None,
        ),
    ] {
        let folder = folder.and_then(in_home);
        let plan = show(program, args, UndoKind::DownloadsAgain, folder);
        add(id, Workstation, DeletesCache, plan);
    }
    add(
        "workstation.trash_empty",
        Workstation,
        DeletesFiles,
        tools.agents.as_ref().map(|_| Plan::Trash {
            count: finder("count items of trash"),
            empty: finder("empty trash"),
        }),
    );
    add(
        "workstation.service.watchman.stop",
        Workstation,
        ChangesService,
        show(
            &tools.watchman,
            &["shutdown-server"],
            UndoKind::NotNeeded,
            None,
        ),
    );
    add(
        "sync.google_drive.start",
        Workstation,
        ChangesService,
        tools.google_drive.as_ref().and_then(|app| {
            let open = Some(PathBuf::from("/usr/bin/open"));
            show(&open, &["-a", app.to_str()?], UndoKind::NotNeeded, None)
        }),
    );
    for service in DEV_SERVICES {
        // `run` starts a service without registering it to open at login.
        for (verb, run, opposite) in [("run", true, "stop"), ("stop", false, "run")] {
            let plan = || {
                Some(Plan::Service {
                    info: brew(&["services", "info", service, "--json"])?,
                    run,
                    apply: brew(&["services", verb, service])?,
                    undo: brew(&["services", opposite, service])?,
                })
            };
            let id = format!("workstation.service.{service}.{verb}");
            add(&id, Workstation, ChangesService, plan());
        }
    }
    for repo in &tools.sync_repos {
        // Downloads what is new without touching any file in use.
        let check = repo.path.to_str().and_then(|path| {
            let args = ["-C", path, "fetch", "origin"];
            show(&tools.git, &args, UndoKind::NotNeeded, None)
        });
        add(
            &format!("sync.{}.check", repo.name),
            Workstation,
            RefreshesData,
            check,
        );
        let push = tools.git.as_ref().map(|git| Plan::Push {
            git: git.clone(),
            repo: repo.clone(),
        });
        add(
            &format!("sync.{}.push", repo.name),
            Workstation,
            SendsToRemote,
            push,
        );
    }
    if let Some(agents) = &tools.agents {
        for label in &agents.labels {
            for (verb, on) in [("on", true), ("off", false)] {
                let plan = Plan::SwitchAgent {
                    tools: agents.clone(),
                    label: label.clone(),
                    on,
                };
                let id = format!("workstation.agent.{label}.{verb}");
                add(&id, Workstation, ChangesService, Some(plan));
            }
        }
    }
    actions
}
