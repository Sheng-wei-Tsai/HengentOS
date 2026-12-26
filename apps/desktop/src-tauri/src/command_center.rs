//! IPC for the HengentOS Command Center.
//!
//! These commands feed the local window only. Their data is deliberately not
//! part of `get_dashboard_state`, `agentos.json` or the CLI's web export.

use crate::{career_dir, career_tools, find_config_file, load_config};
use hengentos_control::actions::{
    ActionError, ActionGate, ActionOutcome, ActionPreview, AuditEntry,
};
use hengentos_control::ai_usage::{
    AgentQuota, AiUsageAdapter, best_agent, codexbar_binary, load_quotas, refresh_quotas,
};
use hengentos_control::attribution::{AttributionReport, AttributionSources};
use hengentos_control::budget::{self, BudgetStatus};
use hengentos_control::catalog::{ActionDescriptor, Catalog, LAUNCHCTL, Tools};
use hengentos_control::command::SystemRunner;
use hengentos_control::confirm::{Confirm, ConfirmRequest, Lang, confirm_text};
use hengentos_control::git::RepoDir;
use hengentos_control::health::{CacheWatch, watch_caches};
use hengentos_control::launch_agents::{self, LaunchAgent};
use hengentos_control::load::{Load, assess};
use hengentos_control::local_modules::{
    CareerCounts, LearningCounts, career, learning, probe_workstation, running_processes,
    workstation,
};
use hengentos_control::mission::{
    CourseTrack, DueReview, MissionControl, MissionPaths, MissionSources, Place,
};
use hengentos_control::open::{OpenError, OpenIn, open, open_settings, terminal};
use hengentos_control::security::{SecurityAdapter, default_db};
use hengentos_control::security_detail::{SecurityDetail, SettingsPane, read_detail};
use hengentos_control::services::{self, DevService};
use hengentos_control::spend_history::{self, SpendHistory};
use hengentos_control::subscriptions::{
    EditorError, EditorRow, EditorView, SpendSummary, SubscriptionsAdapter, load_editor,
    save_editor,
};
use hengentos_control::sync::{
    CONFIG_REPOS, RepoSync, SyncStatus, read_google_drive, read_icloud, read_repos,
};
use hengentos_control::today::{TodayItem, top_three};
use hengentos_control::updates::{UpdateStatus, read_updates};
use hengentos_control::{ModuleId, PlannedModule, Registry, SourceError, StatusCard};
use learnforge_core::{AppConfig, AppPaths, MemoryPressure, unix_seconds_now};
use learnforge_portfolio::{CoursesFile, job_hunt, load_job_hunt_summary};
use learnforge_storage::Store;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

const WEEKLY_APPLICATION_TARGET: usize = 10;
const RECENT_ACTIONS: usize = 5;

#[derive(Debug, Serialize)]
pub struct CommandCenter {
    generated_at: i64,
    cards: Vec<StatusCard>,
    today: Vec<TodayItem>,
    best_agent: Option<AgentQuota>,
    quotas: Vec<AgentQuota>,
    spend: Option<SpendSummary>,
    history: SpendHistory,
    budget: BudgetStatus,
    actions: Vec<ActionDescriptor>,
    recent: Vec<AuditEntry>,
}

#[derive(Debug, Serialize)]
pub struct MemoryNow {
    pressure: &'static str,
    used_gb: f64,
    total_gb: f64,
    swap_used_gb: f64,
}

pub struct ControlState {
    paths: AppPaths,
    /// `None` without a config.
    mission: Option<MissionPaths>,
    tools: Tools,
    gate: Arc<ActionGate>,
}

impl ControlState {
    pub(crate) fn switchable_agents(&self) -> &[String] {
        self.tools
            .agents
            .as_ref()
            .map_or(&[], |agents| agents.labels.as_slice())
    }

    /// Without a config the app still opens. Actions then show as unavailable.
    pub fn new(cfg: Option<&AppConfig>) -> Self {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let mission = cfg.map(|cfg| MissionPaths {
            home: home.clone(),
            pm_dir: cfg
                .tools
                .agentos_pm_dir
                .clone()
                .unwrap_or_else(|| AppPaths::new(&home).state_dir().join("agentos-pm")),
            projects_dir: cfg.paths.projects_dir.clone(),
            courses_dir: cfg.paths.courses_dir.clone(),
        });
        let tools = mission.as_ref().map(Tools::discover).unwrap_or_default();
        let paths = AppPaths::new(&home);
        let gate = ActionGate::new(
            Catalog::new(&tools),
            Box::new(SystemRunner::new(&home)),
            paths.action_audit(),
            home,
        );
        let limits = cfg.map(|cfg| cfg.guard.clone()).unwrap_or_default();
        let gate = gate.with_load_check(Box::new(move || -> Load {
            assess(&learnforge_guard::capture_snapshot(), &limits)
        }));
        Self {
            paths,
            mission,
            tools,
            gate: Arc::new(gate),
        }
    }
}

fn registry(paths: &AppPaths, tools: &Tools, spend: SubscriptionsAdapter) -> Registry {
    let sentinel = default_db(paths.home());
    let mut registry = Registry::default();
    registry.register(SecurityAdapter::new(sentinel.clone()));
    registry.register(AiUsageAdapter::new(paths.state_dir()));
    registry.register(spend);
    registry.register(learning(load_learning));
    if load_config().is_ok_and(|cfg| cfg.paths.job_search_dir.is_some_and(|d| d.is_dir())) {
        registry.register(career(load_career));
    }
    let home = paths.home().to_path_buf();
    let tools = tools.clone();
    registry.register(workstation(move || {
        let facts = probe_workstation(&home, &sentinel)?;
        let config = read_sync_repos(&tools, &home, |repo| {
            CONFIG_REPOS.contains(&repo.name.as_str())
        });
        Ok(if config.is_empty() {
            facts
        } else {
            facts.with_config(&config)
        })
    }));
    registry.register(PlannedModule(ModuleId::Mailroom));
    registry
}

fn load_learning() -> Result<LearningCounts, SourceError> {
    let cfg = load_config().map_err(|_| SourceError::Missing)?;
    let db = cfg.db_path();
    // Opening would create an empty store, which would look like a real one.
    if !db.is_file() {
        return Err(SourceError::Missing);
    }
    let store = Store::open(&db).map_err(|_| SourceError::Unreadable)?;
    let read = || -> anyhow::Result<LearningCounts> {
        let status = store.status_summary()?;
        Ok(LearningCounts {
            due_now: usize::try_from(status.due_now)?,
            due_in_7_days: usize::try_from(status.due_within_7_days)?,
            streak_days: usize::try_from(status.current_streak)?,
            open_hints: store
                .recent_project_hints(10)?
                .iter()
                .filter(|hint| hint.user_feedback.is_none())
                .count(),
            domains: store
                .skill_tree()?
                .into_iter()
                .map(|skill| (skill.domain, skill.xp))
                .collect(),
        })
    };
    read().map_err(|_| SourceError::Unreadable)
}

/// Applies the same follow-up rules as the Jobs tab, so both show one number.
fn load_career() -> Result<CareerCounts, SourceError> {
    let cfg = load_config().map_err(|_| SourceError::Missing)?;
    let mut jobs = load_job_hunt_summary(
        cfg.paths
            .job_search_dir
            .as_deref()
            .ok_or(SourceError::Missing)?,
        WEEKLY_APPLICATION_TARGET,
    );
    if let Ok(dir) = career_dir() {
        job_hunt::merge_career_pack(&mut jobs, &dir);
    }
    let acks = career_tools::default_store_path()
        .and_then(|path| career_tools::read_acks(&path))
        .unwrap_or_default();
    let today = career_tools::local_today(career_tools::unix_now());
    career_tools::align_job_followups(&mut jobs, &acks, today);
    if let Some(path) = &cfg.tools.job_funnel {
        career_tools::add_private_funnel(&mut jobs, path);
    }
    if !jobs.source_present {
        return Err(SourceError::Missing);
    }
    Ok(CareerCounts {
        applied_this_week: jobs.applied_this_week,
        weekly_target: jobs.weekly_target,
        followups_due: jobs.followups_due,
        interviews: jobs.interviews,
        resume_documents: resume_versions(
            &jobs.career_docs,
            cfg.tools.career_index.as_deref().unwrap_or(Path::new("")),
        ),
        missing_skills: jobs
            .shortlist
            .into_iter()
            .flat_map(|role| role.missing)
            .collect(),
    })
}

/// `CAREER_INDEX.md` decides. Without it, the documents in the Career folder count.
fn resume_versions(career_docs: &[String], index: &Path) -> usize {
    if let (Ok(text), Some(root)) = (std::fs::read_to_string(index), index.parent()) {
        return job_hunt::indexed_resumes(&text, root);
    }
    career_docs
        .iter()
        .filter(|alias| !alias.contains("letter"))
        .count()
}

#[tauri::command]
pub async fn get_command_center(state: State<'_, ControlState>) -> Result<CommandCenter, String> {
    let paths = state.paths.clone();
    let tools = state.tools.clone();
    let gate = state.gate.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let now = unix_seconds_now();
        let spend = SubscriptionsAdapter::new(&paths);
        let cards = registry(&paths, &tools, spend.clone()).collect(now);
        let quotas = load_quotas(&paths.state_dir(), now).unwrap_or_default();
        let summary = spend.summary(now).ok();
        if let Some(summary) = &summary {
            let _ = spend_history::record_month(&paths, summary, now);
        }
        let history = spend_history::load_history(&paths.spend_history()).unwrap_or_default();
        CommandCenter {
            generated_at: now,
            today: top_three(&cards),
            cards,
            best_agent: best_agent(&quotas).cloned(),
            quotas,
            budget: spend.budget_status(summary.as_ref()),
            spend: summary,
            history,
            actions: gate.actions(),
            recent: gate.recent(RECENT_ACTIONS),
        }
    })
    .await
    .map_err(|err| err.to_string())
}

/// CodexBar may contact enabled providers, so normal UI polling uses only the
/// last redacted reading. This command is bound to a separate refresh button.
#[tauri::command]
pub async fn refresh_codexbar(
    window: tauri::WebviewWindow,
    state: State<'_, ControlState>,
) -> Result<Vec<AgentQuota>, String> {
    crate::resource_commands::visible(&window)?;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.try_lock().map_err(|_| "busy".to_string())?;
        refresh_quotas(
            &SystemRunner::new(paths.home()),
            &codexbar_binary(paths.home()),
            &paths.state_dir(),
            unix_seconds_now(),
        )
        .map_err(|error| {
            match error {
                SourceError::TimedOut => "timed_out",
                SourceError::Missing => "missing",
                _ => "unreadable",
            }
            .to_string()
        })
    })
    .await
    .map_err(|_| "unreadable".to_string())?
}

#[tauri::command]
pub async fn get_usage_attribution(
    state: State<'_, ControlState>,
    days: u32,
) -> Result<AttributionReport, SourceError> {
    let paths = state.paths.clone();
    let days = if days == 30 { 30 } else { 7 };
    tauri::async_runtime::spawn_blocking(move || {
        AttributionSources {
            runner: &SystemRunner::new(paths.home()),
            codexbar: codexbar_binary(paths.home()),
            home: paths.home().to_path_buf(),
        }
        .collect(days, unix_seconds_now())
    })
    .await
    .unwrap_or(Err(SourceError::Unreadable))
}

#[tauri::command]
pub async fn list_dev_services(
    state: State<'_, ControlState>,
) -> Result<Vec<DevService>, SourceError> {
    let brew = state.tools.brew.clone().ok_or(SourceError::Missing)?;
    let runner = SystemRunner::new(state.paths.home());
    blocking(move || services::list_dev_services(&runner, &brew)).await
}

/// Empty without git.
fn read_sync_repos(tools: &Tools, home: &Path, keep: fn(&RepoDir) -> bool) -> Vec<RepoSync> {
    let Some(git) = &tools.git else {
        return Vec::new();
    };
    let repos: Vec<_> = tools
        .sync_repos
        .iter()
        .filter(|r| keep(r))
        .cloned()
        .collect();
    read_repos(&SystemRunner::new(home), git, &repos)
}

/// Compares with what git and iCloud already know. Contacts no server.
#[tauri::command]
pub async fn get_sync_status(state: State<'_, ControlState>) -> Result<SyncStatus, SourceError> {
    let (tools, paths) = (state.tools.clone(), state.paths.clone());
    blocking(move || {
        let home = paths.home();
        let career = load_config()
            .ok()
            .and_then(|cfg| cfg.tools.career_index)
            .unwrap_or_else(|| paths.legacy_dir().join("Career/CAREER_INDEX.md"));
        let career = career.parent().ok_or(SourceError::Missing)?;
        Ok(SyncStatus {
            folders: vec![
                read_icloud(&SystemRunner::new(home), career),
                read_google_drive(home, running_processes().contains("Google Drive")),
            ],
            repos: read_sync_repos(&tools, home, |_| true),
        })
    })
    .await
}

/// Folder sizes take a second or two, so the window asks for them separately.
#[tauri::command]
pub async fn get_cache_sizes(
    state: State<'_, ControlState>,
) -> Result<Vec<CacheWatch>, SourceError> {
    let home = state.paths.home().to_path_buf();
    blocking(move || Ok(watch_caches(&home))).await
}

/// Installed versions of AI agents and tools, and what Homebrew's saved list
/// says is newer. Downloads and changes nothing.
#[tauri::command]
pub async fn get_updates(state: State<'_, ControlState>) -> Result<UpdateStatus, SourceError> {
    let (tools, home) = (state.tools.clone(), state.paths.home().to_path_buf());
    blocking(move || {
        Ok(read_updates(
            &SystemRunner::new(&home),
            tools.brew.as_deref(),
            &tools.updatable,
            &home,
            Path::new("/Applications"),
        ))
    })
    .await
}

/// Cheap enough to ask every few seconds.
#[tauri::command]
pub async fn get_memory_now() -> Result<MemoryNow, SourceError> {
    blocking(|| {
        let snapshot = learnforge_guard::capture_snapshot();
        Ok(MemoryNow {
            pressure: match snapshot.memory_pressure {
                MemoryPressure::Normal => "normal",
                MemoryPressure::Warning => "warning",
                MemoryPressure::Critical => "critical",
                MemoryPressure::Unknown => "unknown",
            },
            used_gb: snapshot.ram_used_gb,
            total_gb: snapshot.ram_total_gb,
            swap_used_gb: snapshot.swap_used_gb,
        })
    })
    .await
}

/// Projects and courses. Holds text from private repos, so it must stay out of
/// every export.
#[tauri::command]
pub async fn get_mission_control(
    state: State<'_, ControlState>,
) -> Result<MissionControl, SourceError> {
    let (tools, home) = (state.tools.clone(), state.paths.home().to_path_buf());
    let paths = state.mission.clone().ok_or(SourceError::Missing)?;
    blocking(move || {
        Ok(MissionSources {
            runner: &SystemRunner::new(&home),
            git: tools.git.as_deref().ok_or(SourceError::Missing)?,
            orca: tools.orca.as_deref(),
            paths: &paths,
            // Courses still show without LearnForge's own data.
            reviews: &load_due_reviews().unwrap_or_default(),
            tracks: &load_course_tracks().unwrap_or_default(),
        }
        .collect(unix_seconds_now()))
    })
    .await
}

fn load_due_reviews() -> Option<Vec<DueReview>> {
    let db = load_config().ok()?.db_path();
    // Opening would create an empty store.
    let store = db.is_file().then(|| Store::open(&db).ok())??;
    let reviews = store.upcoming_reviews(7).ok()?.into_iter();
    Some(
        reviews
            .map(|review| DueReview {
                title: review.title,
                skill_domain: review.skill_domain,
            })
            .collect(),
    )
}

fn load_course_tracks() -> Option<Vec<CourseTrack>> {
    let file = CoursesFile::load(&find_config_file("courses.toml")?).ok()?;
    let tracks = file.courses.into_iter().map(|track| CourseTrack {
        id: track.id,
        skill_domain: track.skill_domain,
    });
    Some(tracks.collect())
}

/// Only opens folders that Mission Control shows.
#[tauri::command]
pub async fn open_place(
    state: State<'_, ControlState>,
    place: Place,
    app: OpenIn,
) -> Result<(), OpenError> {
    let (tools, home) = (state.tools.clone(), state.paths.home().to_path_buf());
    let paths = state.mission.clone().ok_or(OpenError::UnknownPlace)?;
    tauri::async_runtime::spawn_blocking(move || {
        let runner = SystemRunner::new(&home);
        let git = tools.git.as_deref().ok_or(OpenError::UnknownPlace)?;
        let folder = paths
            .resolve(&runner, git, &place)
            .ok_or(OpenError::UnknownPlace)?;
        open(&runner, tools.orca.as_deref(), &terminal(), &folder, app)
    })
    .await
    .unwrap_or(Err(OpenError::OpenFailed))
}

/// The findings behind the security card. Local window only, redacted.
#[tauri::command]
pub async fn get_security_detail(
    state: State<'_, ControlState>,
) -> Result<SecurityDetail, SourceError> {
    let home = state.paths.home().to_path_buf();
    blocking(move || read_detail(&default_db(&home), &home)).await
}

/// The subscription list for the editor. Takes no path.
#[tauri::command]
pub async fn get_subscription_editor(
    state: State<'_, ControlState>,
) -> Result<EditorView, EditorError> {
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || load_editor(&paths))
        .await
        .unwrap_or(Err(EditorError::Unreadable))
}

/// Writes only `subscriptions.json`. Takes no path and does not use the action gate.
#[tauri::command]
pub async fn save_subscriptions(
    state: State<'_, ControlState>,
    rows: Vec<EditorRow>,
    fingerprint: String,
    confirm_replace_ledger: Option<bool>,
) -> Result<EditorView, EditorError> {
    let paths = state.paths.clone();
    let confirm = confirm_replace_ledger.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || save_editor(&paths, rows, &fingerprint, confirm))
        .await
        .unwrap_or(Err(EditorError::WriteFailed))
}

/// Optional monthly limit in AUD. Other `settings.json` keys stay.
#[tauri::command]
pub async fn save_budget_limit(
    state: State<'_, ControlState>,
    limit_aud: Option<f64>,
) -> Result<(), SourceError> {
    let path = state.paths.settings();
    tauri::async_runtime::spawn_blocking(move || budget::save_limit(&path, limit_aud))
        .await
        .unwrap_or(Err(SourceError::Unreadable))
}

/// Opens a System Settings page from a fixed list. Changes nothing.
#[tauri::command]
pub async fn open_settings_page(
    state: State<'_, ControlState>,
    pane: SettingsPane,
) -> Result<(), OpenError> {
    let home = state.paths.home().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || open_settings(&SystemRunner::new(&home), pane))
        .await
        .unwrap_or(Err(OpenError::OpenFailed))
}

async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, SourceError> + Send + 'static,
) -> Result<T, SourceError> {
    tauri::async_runtime::spawn_blocking(read)
        .await
        .unwrap_or(Err(SourceError::Unreadable))
}

#[tauri::command]
pub async fn list_launch_agents(
    state: State<'_, ControlState>,
) -> Result<Vec<LaunchAgent>, SourceError> {
    let agents = state.tools.agents.clone().ok_or(SourceError::Missing)?;
    let runner = SystemRunner::new(state.paths.home());
    blocking(move || {
        let launchctl = Path::new(LAUNCHCTL);
        launch_agents::list_launch_agents(&runner, launchctl, &agents.home, &agents.labels)
    })
    .await
}

/// Dry run only. Returns the approval that `approve_action` needs.
#[tauri::command]
pub async fn preview_action(
    state: State<'_, ControlState>,
    action_id: String,
) -> Result<ActionPreview, ActionError> {
    let gate = state.gate.clone();
    tauri::async_runtime::spawn_blocking(move || gate.preview(&action_id, unix_seconds_now()))
        .await
        .unwrap_or(Err(ActionError::PreviewFailed))
}

/// Takes the approval and nothing that decides what runs. Before running,
/// Rust asks in a native macOS dialog that the web view can't click.
/// `lang` only picks the dialog's language.
#[tauri::command]
pub async fn approve_action(
    app: AppHandle,
    state: State<'_, ControlState>,
    token: String,
    lang: Option<String>,
) -> Result<ActionOutcome, ActionError> {
    let gate = state.gate.clone();
    let dialog = NativeDialog {
        app,
        lang: Lang::parse(lang.as_deref()),
    };
    tauri::async_runtime::spawn_blocking(move || gate.approve(&token, unix_seconds_now(), &dialog))
        .await
        .unwrap_or(Err(ActionError::NotStarted))
}

/// The macOS alert shown before an action runs. Closing it counts as "no".
struct NativeDialog {
    app: AppHandle,
    lang: Lang,
}

impl Confirm for NativeDialog {
    fn confirm(&self, request: &ConfirmRequest) -> bool {
        let text = confirm_text(request, self.lang);
        self.app
            .dialog()
            .message(text.body)
            .title(text.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(text.ok, text.cancel))
            .blocking_show()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_desktop_has_an_independent_identifier() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["productName"], learnforge_core::APP_NAME);
        assert_eq!(
            conf["app"]["windows"][0]["title"],
            learnforge_core::APP_NAME
        );
        // macOS stores the web view's localStorage under the identifier.
        assert_eq!(conf["identifier"], "org.hengentos.desktop");
    }

    #[test]
    fn web_view_runs_only_the_app_s_own_scripts() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = conf["app"]["security"]["csp"]
            .as_str()
            .expect("a content security policy");
        let directive = |name: &str| {
            csp.split(';')
                .map(str::trim)
                .find(|d| d.split_whitespace().next() == Some(name))
                .unwrap_or_else(|| panic!("{name} missing from {csp}"))
                .to_string()
        };
        assert_eq!(directive("default-src"), "default-src 'self'");
        assert_eq!(directive("script-src"), "script-src 'self'");
        assert_eq!(directive("object-src"), "object-src 'none'");
        assert_eq!(directive("base-uri"), "base-uri 'none'");
        assert_eq!(directive("frame-src"), "frame-src 'none'");
        assert_eq!(
            directive("connect-src"),
            "connect-src 'self' ipc: http://ipc.localhost"
        );
        // Narrated shorts play from a blob: URL made by the app itself.
        assert_eq!(directive("media-src"), "media-src 'self' blob: https:");
        assert!(!csp.contains("unsafe-eval"), "{csp}");
        // Tauri may add nonces to every directive but the one listed here.
        assert_eq!(
            conf["app"]["security"]["dangerousDisableAssetCspModification"],
            serde_json::json!(["style-src"])
        );
    }

    #[test]
    fn web_view_cannot_open_or_answer_native_dialogs() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let permissions = capability["permissions"].as_array().unwrap();
        assert!(
            permissions
                .iter()
                .all(|p| !p.to_string().contains("dialog")),
            "{permissions:?}"
        );
    }

    #[test]
    fn career_folder_stays_in_the_legacy_location() {
        let home = std::path::Path::new("/tmp/synthetic-home");
        assert_eq!(
            job_hunt::default_career_dir(home),
            AppPaths::new(home).legacy_dir().join("Career")
        );
    }

    #[test]
    fn resume_versions_leave_out_cover_letters() {
        let docs: Vec<String> = job_hunt::CAREER_DOC_ALIASES
            .iter()
            .map(|alias| alias.to_string())
            .collect();
        let none = Path::new("/tmp/synthetic-home/none.md");
        assert_eq!(
            resume_versions(&docs, none),
            3,
            "cv.docx, ai.pdf and backend.pdf"
        );
        assert_eq!(resume_versions(&[], none), 0);
    }

    #[test]
    fn career_index_decides_the_resume_count() {
        let dir = std::env::temp_dir().join(format!("hengentos-index-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("01-Resumes")).unwrap();
        std::fs::write(dir.join("01-Resumes/a.pdf"), "").unwrap();
        let index = dir.join("CAREER_INDEX.md");
        std::fs::write(&index, "| A | `01-Resumes/a.pdf` |\n").unwrap();
        let docs = ["cv.docx", "ai.pdf"].map(String::from);
        assert_eq!(resume_versions(&docs, &index), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_without_a_config_offers_no_runnable_action() {
        let state = ControlState::new(None);
        assert!(!state.gate.actions().is_empty());
        assert!(state.gate.actions().iter().all(|a| !a.available));
        assert!(state.mission.is_none() && state.tools.git.is_none());
    }
}

#[tauri::command]
pub async fn paid_invoices(
    window: tauri::WebviewWindow,
    state: State<'_, ControlState>,
) -> Result<Vec<hengentos_control::billing::Invoice>, String> {
    crate::resource_commands::visible(&window)?;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || hengentos_control::billing::invoices(&paths))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| "unavailable".to_owned())
}

#[tauri::command]
pub async fn subscription_directory(
    window: tauri::WebviewWindow,
    state: State<'_, ControlState>,
) -> Result<hengentos_control::renewals::Directory, String> {
    crate::resource_commands::visible(&window)?;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || hengentos_control::renewals::directory(&paths))
        .await
        .map_err(|_| "unavailable".to_owned())
}

#[tauri::command]
pub async fn open_subscription(
    window: tauri::WebviewWindow,
    provider: String,
) -> Result<(), String> {
    crate::resource_commands::visible(&window)?;
    let url = hengentos_control::renewals::management(&provider)
        .ok_or_else(|| "unknown_provider".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || open_management_page(&window, url))
        .await
        .map_err(|_| "unavailable".to_owned())?
}

fn open_management_page(window: &tauri::WebviewWindow, url: &'static str) -> Result<(), String> {
    crate::resource_commands::visible(window)?;
    if std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err("open_failed".to_owned())
    }
}

#[tauri::command]
pub async fn renewal_watch(
    window: tauri::WebviewWindow,
    state: State<'_, ControlState>,
) -> Result<Vec<hengentos_control::renewals::Reminder>, String> {
    crate::resource_commands::visible(&window)?;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        hengentos_control::renewals::watch(&paths, unix_seconds_now())
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(|| "unavailable".to_owned())
}

#[tauri::command]
pub async fn renewal_action(
    window: tauri::WebviewWindow,
    state: State<'_, ControlState>,
    key: String,
    action: hengentos_control::renewals::Action,
) -> Result<(), String> {
    crate::resource_commands::visible(&window)?;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let url = hengentos_control::renewals::apply(&paths, unix_seconds_now(), &key, action)
            .map_err(|_| "unavailable".to_owned())?;
        if let Some(url) = url {
            open_management_page(&window, url)?;
        }
        Ok(())
    })
    .await
    .map_err(|_| "unavailable".to_owned())?
}
