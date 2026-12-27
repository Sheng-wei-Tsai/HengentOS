#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod career_tools;
mod command_center;
mod context_health;
mod creator_daily;
mod generate_application;
mod local_apps;
mod browser_hub;
mod chrome_library;
mod mac_center;
mod market_panel;
mod menubar;
mod network;
mod ports;
mod radar_service;
mod resource_commands;
mod resources;
mod setup;

use command_center::{
    approve_action, get_cache_sizes, get_command_center, get_memory_now, get_mission_control,
    get_security_detail, get_subscription_editor, get_sync_status, get_updates,
    get_usage_attribution, list_dev_services, list_launch_agents, open_place, open_settings_page,
    preview_action, save_budget_limit, save_subscriptions,
};
use generate_application::{generate_application, reveal_path};
use market_panel::{
    market_review, open_market_index, open_market_url, read_market_region, write_market_region,
};

use learnforge_core::{
    AgentOsJobCounts, AgentOsSnapshot, AppConfig, GuardDecision, SystemSnapshot, agentos_json_path,
    unix_seconds_now, write_agentos_file,
};
use learnforge_game::{FlameAction, ReviewRating, SkillLevel};
use learnforge_guard::{capture_snapshot, evaluate_local_guard};
use learnforge_media::{ShortOptions, ShortSource, ShortStage, generate_narrated_short};
use learnforge_portfolio::job_hunt::{self, CareerBrief};
use learnforge_portfolio::{
    CourseProgressView, CoursesFile, JobHuntSummary, PortfolioFile, ProjectReadinessReport,
    load_job_hunt_summary, scan_portfolio,
};
use learnforge_storage::{
    ConceptSummary, HintRatingOutcome, ProjectHintRecord, RepoApplyOutcome, ReviewItem, SearchHit,
    SlopBlockedRecord, StatusSummary, Store, StoredQuiz, TelemetrySummary,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, WindowEvent};

#[derive(Debug, Serialize)]
struct DashboardPayload {
    status: StatusSummary,
    skill_tree: Vec<SkillLevel>,
    concepts: Vec<ConceptSummary>,
    quizzes: Vec<StoredQuiz>,
    reviews: Vec<ReviewItem>,
    hints: Vec<ProjectHintRecord>,
    slop_log: Vec<SlopBlockedRecord>,
    projects: Vec<ProjectReadinessReport>,
    courses: Vec<CourseProgressView>,
    job_hunt: JobHuntSummary,
    health: SystemSnapshot,
    guard_public: String,
    guard_private: String,
    telemetry: TelemetrySummary,
    /// Local shortlist buckets from au_score.py. Absent when scoring did not succeed.
    au_counts: Option<AuCounts>,
    /// Set when AU scoring did not succeed. Score fields are cleared in that case.
    au_score_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct AuCounts {
    au_count: i64,
    uncertain_count: i64,
    excluded_count: i64,
}

#[derive(Debug, Deserialize)]
struct AuScoreFile {
    resume: Option<f64>,
    linkedin: Option<f64>,
    github: Option<f64>,
    au_count: i64,
    uncertain_count: i64,
    excluded_count: i64,
}

fn find_config_file(filename: &str) -> Option<PathBuf> {
    Some(setup::location().ok()?.0.dir.join(filename))
}

pub(crate) fn load_config() -> Result<AppConfig, String> {
    setup::location()
        .and_then(|(dir, path)| dir.load(path.as_deref()))
        .map_err(|e| e.to_string())
}

fn career_dir() -> Result<PathBuf, String> {
    if !load_config()?
        .paths
        .job_search_dir
        .is_some_and(|dir| dir.is_dir())
    {
        return Err("Career is not set up".into());
    }
    let home = std::env::var_os("HOME").ok_or_else(|| "home unavailable".to_string())?;
    Ok(job_hunt::default_career_dir(std::path::Path::new(&home)))
}

fn count_as_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Best-effort companion export. Failures stay local and never block refresh.
fn publish_agentos_snapshot(
    health: &SystemSnapshot,
    overloaded_events: i64,
    cloud_runs: i64,
    local_runs: i64,
    radar_count: usize,
    guard_public: &GuardDecision,
    guard_private: &GuardDecision,
    job_hunt: &JobHuntSummary,
) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let path = agentos_json_path(std::path::Path::new(&home));
    let job = job_hunt.source_present.then_some(AgentOsJobCounts {
        applied_this_week: count_as_i64(job_hunt.applied_this_week),
        weekly_target: count_as_i64(job_hunt.weekly_target),
        interviews: count_as_i64(job_hunt.interviews),
        followups_due: count_as_i64(job_hunt.followups_due),
    });
    let snapshot = AgentOsSnapshot::build(
        health,
        overloaded_events,
        cloud_runs,
        local_runs,
        count_as_i64(radar_count),
        guard_public,
        guard_private,
        job,
        unix_seconds_now(),
    );
    let _ = write_agentos_file(&path, &snapshot);
}

fn round_score(value: Option<f64>) -> Result<Option<i64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if !value.is_finite() {
        return Err("au score is not a finite number".into());
    }
    let rounded = value.round();
    if !(0.0..=100.0).contains(&rounded) {
        return Err("au score is outside 0–100".into());
    }
    Ok(Some(rounded as i64))
}

fn clear_legacy_scores(job_hunt: &mut JobHuntSummary) {
    job_hunt.resume_score = None;
    job_hunt.linkedin_score = None;
    job_hunt.github_score = None;
    job_hunt.market_postings = 0;
}

/// Runs the sibling `au_score.py` (supplied at build) with isolated stdlib python.
fn run_au_score(dir: &Path) -> Result<AuScoreFile, String> {
    let script = include_str!("au_score.py");
    let output = std::process::Command::new(
        load_config()?
            .tools
            .python
            .unwrap_or_else(|| "python3".into()),
    )
    .arg("-I")
    .arg("-c")
    .arg(script)
    .arg(dir)
    .arg("--json")
    .output()
    .map_err(|e| format!("au score failed to start: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let line = err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("non-zero exit");
        let code = output.status.code().unwrap_or(-1);
        return Err(format!("au score exited {code}: {line}"));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| "au score stdout was not utf-8".to_string())?;
    let parsed: AuScoreFile = serde_json::from_str(stdout.trim())
        .map_err(|_| "au score stdout was not the expected json".to_string())?;
    if parsed.au_count < 0 || parsed.uncertain_count < 0 || parsed.excluded_count < 0 {
        return Err("au score counts must be non-negative".into());
    }
    Ok(parsed)
}

fn apply_au_score(job_hunt: &mut JobHuntSummary, dir: &Path) -> Result<AuCounts, String> {
    let parsed = run_au_score(dir)?;
    job_hunt.resume_score = round_score(parsed.resume)?;
    job_hunt.linkedin_score = round_score(parsed.linkedin)?;
    job_hunt.github_score = round_score(parsed.github)?;
    job_hunt.market_postings = parsed.au_count;
    Ok(AuCounts {
        au_count: parsed.au_count,
        uncertain_count: parsed.uncertain_count,
        excluded_count: parsed.excluded_count,
    })
}

fn fmt_decision(decision: &GuardDecision) -> String {
    match decision {
        GuardDecision::AllowLocal => "OK — Safe for local Ollama".into(),
        GuardDecision::FallbackCloud { reason } => format!("Throttled -> Gemini ({reason})"),
        GuardDecision::Defer { reason } => format!("Deferred ({reason})"),
    }
}

#[tauri::command]
async fn career_tools(op: career_tools::CareerOp) -> Result<career_tools::CareerToolsView, String> {
    career_dir()?;
    if let career_tools::CareerOp::RefreshRadar { applications } = op {
        let fetched = tauri::async_runtime::spawn_blocking(career_tools::fetch_public_repos)
            .await
            .map_err(|err| err.to_string())?;
        return tauri::async_runtime::spawn_blocking(move || {
            career_tools::apply_radar_fetch(fetched, applications)
        })
        .await
        .map_err(|err| err.to_string())?;
    }
    tauri::async_runtime::spawn_blocking(move || career_tools::handle(op))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
fn get_dashboard_state() -> Result<DashboardPayload, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let health = capture_snapshot();
    let guard_public = evaluate_local_guard(&health, &cfg.guard, false);
    let guard_private = evaluate_local_guard(&health, &cfg.guard, true);

    let projects = find_config_file("portfolio.toml")
        .and_then(|p| PortfolioFile::load(&p).ok())
        .map(|p| scan_portfolio(&p))
        .unwrap_or_default();
    let courses = find_config_file("courses.toml")
        .and_then(|p| CoursesFile::load(&p).ok())
        .map(|c| c.views())
        .unwrap_or_default();
    let mut job_hunt = cfg
        .paths
        .job_search_dir
        .as_deref()
        .map(|dir| load_job_hunt_summary(dir, 10))
        .unwrap_or_default();
    let (au_counts, au_score_error) = match career_dir() {
        Ok(dir) => {
            job_hunt::merge_career_pack(&mut job_hunt, &dir);
            let acks = career_tools::default_store_path()
                .and_then(|path| career_tools::read_acks(&path))
                .unwrap_or_default();
            career_tools::align_job_followups(
                &mut job_hunt,
                &acks,
                career_tools::local_today(career_tools::unix_now()),
            );
            if let Some(path) = &cfg.tools.job_funnel {
                career_tools::add_private_funnel(&mut job_hunt, path);
            }
            if cfg.profile.australian_scoring && dir.join("shortlist.json").is_file() {
                match apply_au_score(&mut job_hunt, &dir) {
                    Ok(counts) => (Some(counts), None),
                    Err(_) => {
                        clear_legacy_scores(&mut job_hunt);
                        (None, None)
                    }
                }
            } else {
                (None, None)
            }
        }
        Err(_) => (None, None),
    };
    let status = store.status_summary().map_err(|e| e.to_string())?;
    let skill_tree = store.skill_tree().map_err(|e| e.to_string())?;
    let concepts = store.list_concepts(40).map_err(|e| e.to_string())?;
    let quizzes = store.list_recent_quizzes(24).map_err(|e| e.to_string())?;
    let reviews = store.upcoming_reviews(7).map_err(|e| e.to_string())?;
    let hints = store.recent_project_hints(10).map_err(|e| e.to_string())?;
    let slop_log = store.recent_slop_blocks(20).map_err(|e| e.to_string())?;
    let telemetry = store.telemetry_summary(7).map_err(|e| e.to_string())?;
    // Active radar hints are the ones still waiting for feedback.
    let radar_count = hints.iter().filter(|h| h.user_feedback.is_none()).count();
    publish_agentos_snapshot(
        &health,
        telemetry.overloaded_events,
        telemetry.cloud_runs,
        telemetry.local_runs,
        radar_count,
        &guard_public,
        &guard_private,
        &job_hunt,
    );

    Ok(DashboardPayload {
        status,
        skill_tree,
        concepts,
        quizzes,
        reviews,
        hints,
        slop_log,
        projects,
        courses,
        job_hunt,
        health,
        guard_public: fmt_decision(&guard_public),
        guard_private: fmt_decision(&guard_private),
        telemetry,
        au_counts,
        au_score_error,
    })
}

#[tauri::command]
fn open_au_rubric() -> Result<(), String> {
    let path = career_dir()?.join("RUBRIC.md");
    if !path.is_file() {
        return Err("RUBRIC.md is not in the career folder".into());
    }
    let status = std::process::Command::new("/usr/bin/open")
        .arg(&path)
        .status()
        .map_err(|e| format!("could not open rubric: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "open rubric exited {}",
            status.code().unwrap_or(-1)
        ))
    }
}

#[tauri::command]
fn save_job_application(file_name: String, status: String, next: String) -> Result<(), String> {
    let cfg = load_config()?;
    let next = {
        let trimmed = next.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    job_hunt::save_application_status(
        cfg.paths
            .job_search_dir
            .as_deref()
            .ok_or("Career is not set up")?,
        &file_name,
        status.trim(),
        next.as_deref(),
    )
}

#[tauri::command]
fn open_career_doc(alias: String) -> Result<(), String> {
    job_hunt::open_career_doc(&career_dir()?, alias.trim())
}

#[tauri::command]
fn career_brief(index: usize, track: String) -> Result<CareerBrief, String> {
    job_hunt::shortlist_brief(&career_dir()?, index, track.trim())
}

#[tauri::command]
fn search_wiki(query: String) -> Result<Vec<SearchHit>, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    store.search_concepts(&query, 12).map_err(|e| e.to_string())
}

#[tauri::command]
fn complete_quiz(
    app: AppHandle,
    skill_domain: String,
    xp: i64,
    increment_stage: bool,
) -> Result<i64, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let quest = store
        .award_xp(xp, Some(&skill_domain), increment_stage)
        .map_err(|e| e.to_string())?;
    store
        .light_flame(FlameAction::FrontierQuiz)
        .map_err(|e| e.to_string())?;
    menubar::refresh_tray(&app);
    Ok(quest.xp_earned)
}

#[tauri::command]
fn apply_to_repo(
    app: AppHandle,
    slug: String,
    project: Option<String>,
) -> Result<RepoApplyOutcome, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let outcome = store
        .apply_concept_to_repo(&slug, project.as_deref())
        .map_err(|e| e.to_string())?;
    menubar::refresh_tray(&app);
    Ok(outcome)
}

#[tauri::command]
fn submit_review(app: AppHandle, slug: String, rating: String) -> Result<String, String> {
    let cfg = load_config()?;
    let mut store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let parsed = match rating.as_str() {
        "again" => ReviewRating::Again,
        "hard" => ReviewRating::Hard,
        "good" => ReviewRating::Good,
        "easy" => ReviewRating::Easy,
        _ => return Err("invalid rating".into()),
    };
    let next = store
        .submit_review(&slug, parsed)
        .map_err(|e| e.to_string())?;
    menubar::refresh_tray(&app);
    Ok(next.due_at.format("%Y-%m-%d").to_string())
}

/// Radar hint feedback: `helpful` (+30 XP, once per hint) or `dismissed`
/// (lowers future scores for that concept's domain/tags).
#[tauri::command]
fn rate_hint(
    app: AppHandle,
    hint_id: String,
    feedback: String,
) -> Result<HintRatingOutcome, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let outcome = store
        .rate_project_hint(&hint_id, &feedback)
        .map_err(|e| e.to_string())?;
    menubar::refresh_tray(&app);
    Ok(outcome)
}

/// Opens the hint's concept card (Markdown under `brain_dir`) in the default app.
#[tauri::command]
fn open_hint_card(hint_id: String) -> Result<(), String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let hint = store
        .recent_project_hints(200)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|h| h.id == hint_id)
        .ok_or_else(|| "hint not found".to_string())?;
    let card = resolve_card_path(&cfg.paths.brain_dir, &hint.wiki_path)?;
    let status = std::process::Command::new("/usr/bin/open")
        .arg(&card)
        .status()
        .map_err(|_| "could not open the concept card".to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("could not open the concept card".into())
    }
}

/// `wiki_path` is relative to `brain_dir`; refuse anything that escapes it.
fn resolve_card_path(brain_dir: &Path, wiki_path: &str) -> Result<PathBuf, String> {
    let brain = brain_dir
        .canonicalize()
        .map_err(|_| "brain directory not found".to_string())?;
    let candidate = if Path::new(wiki_path).is_absolute() {
        PathBuf::from(wiki_path)
    } else {
        brain.join(wiki_path)
    };
    let card = candidate
        .canonicalize()
        .map_err(|_| format!("concept card not found: {wiki_path}"))?;
    if !card.starts_with(&brain) {
        return Err("concept card is outside the brain directory".into());
    }
    Ok(card)
}

#[derive(Debug, Serialize)]
struct RadarSnooze {
    /// RFC 3339 UTC deadline, or None when the radar is active.
    snoozed_until: Option<String>,
}

#[tauri::command]
fn snooze_radar(app: AppHandle, hours: f64) -> Result<RadarSnooze, String> {
    let out = menubar::set_radar_snooze(Some(hours))?;
    menubar::refresh_tray(&app);
    Ok(RadarSnooze {
        snoozed_until: out.map(|d| d.to_rfc3339()),
    })
}

#[tauri::command]
fn resume_radar(app: AppHandle) -> Result<RadarSnooze, String> {
    menubar::set_radar_snooze(None)?;
    menubar::refresh_tray(&app);
    Ok(RadarSnooze {
        snoozed_until: None,
    })
}

#[tauri::command]
fn radar_snooze_state() -> Result<RadarSnooze, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let until = store
        .radar_snoozed_until(chrono::Utc::now())
        .map_err(|e| e.to_string())?;
    Ok(RadarSnooze {
        snoozed_until: until.map(|d| d.to_rfc3339()),
    })
}

#[tauri::command]
fn radar_status(app: AppHandle) -> Result<radar_service::RadarStatus, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    radar_service::current_status(&app, &store)
}

#[tauri::command]
fn set_radar_enabled(app: AppHandle, enabled: bool) -> Result<radar_service::RadarStatus, String> {
    radar_service::set_enabled(&app, enabled)?;
    radar_status(app)
}

/// Renders the short to `brain/media/<slug>-short.mp4` and returns the mp4 bytes, so
/// the window can play it without any file-system access. Runs off the main thread
/// and emits `short-progress` as each stage starts.
#[tauri::command(async)]
fn generate_short(app: AppHandle, slug: String) -> Result<tauri::ipc::Response, String> {
    let cfg = load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let concept = store
        .get_concept_by_slug(&slug)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("concept '{slug}' not found"))?;
    let source = ShortSource {
        recall_question: store.first_quiz_prompt(&slug).map_err(|e| e.to_string())?,
        slug: concept.slug,
        title: concept.title,
        skill_domain: concept.skill_domain,
        tldr: concept.tldr,
        mental_model: concept.mental_model,
        mermaid_diagram: concept.mermaid_diagram,
        key_takeaways: concept.key_takeaways,
        real_world_cases: concept.real_world_cases,
    };
    let on_stage = |stage| {
        let step = match stage {
            ShortStage::Narration => 1,
            ShortStage::Slides => 2,
            ShortStage::Encoding => 3,
        };
        let _ = app.emit("short-progress", (&slug, step));
    };
    let options = ShortOptions::default();
    let video = generate_narrated_short(&source, &cfg.paths.brain_dir, &options, on_stage)
        .map_err(|e| format!("{e:#}"))?;
    let bytes = std::fs::read(&video.path).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if setup::configured()
                && let Ok(cfg) = load_config()
            {
                setup::start(app.handle(), &cfg)?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Stay resident in the menu bar: closing the window hides it so
            // tray status and review/quest notifications keep working.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
                && setup::configured()
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            setup::setup_status,
            setup::finish_setup,
            get_dashboard_state,
            career_tools,
            market_review,
            generate_application,
            reveal_path,
            open_market_url,
            open_market_index,
            read_market_region,
            write_market_region,
            save_job_application,
            open_au_rubric,
            open_career_doc,
            career_brief,
            search_wiki,
            complete_quiz,
            apply_to_repo,
            submit_review,
            rate_hint,
            open_hint_card,
            snooze_radar,
            resume_radar,
            radar_snooze_state,
            radar_status,
            set_radar_enabled,
            generate_short,
            get_command_center,
            get_usage_attribution,
            list_dev_services,
            get_sync_status,
            get_cache_sizes,
            get_memory_now,
            resource_commands::resource_snapshot,
            local_apps::local_app_inventory,
            local_apps::app_action,
            browser_hub::browser_hub,
            chrome_library::chrome_library,
            mac_center::mac_snapshot,
            mac_center::startup_action,
            mac_center::open_login_items,
            resource_commands::confirm_resource_stop,
            resource_commands::open_activity_monitor,
            network::network_local,
            ports::local_servers,
            ports::server_action,
            network::network_speed,
            network::network_router_latency,
            get_mission_control,
            context_health::get_context_health,
            creator_daily::get_creator_daily,
            open_place,
            list_launch_agents,
            preview_action,
            approve_action,
            get_security_detail,
            get_updates,
            open_settings_page,
            get_subscription_editor,
            command_center::refresh_codexbar,
            command_center::paid_invoices,
            command_center::renewal_watch,
            command_center::renewal_action,
            command_center::subscription_directory,
            command_center::open_subscription,
            save_subscriptions,
            save_budget_limit
        ])
        .run(tauri::generate_context!())
        .expect("error while running HengentOS desktop app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_card_paths_stay_inside_brain_dir() {
        let root = std::env::temp_dir().join(format!("learnforge-card-{}", std::process::id()));
        let brain = root.join("brain");
        std::fs::create_dir_all(brain.join("topics")).unwrap();
        std::fs::write(brain.join("topics/outbox.md"), "# Outbox").unwrap();
        std::fs::write(root.join("secret.md"), "nope").unwrap();

        let ok = resolve_card_path(&brain, "topics/outbox.md").unwrap();
        assert!(ok.ends_with("topics/outbox.md"));
        assert!(resolve_card_path(&brain, "../secret.md").is_err());
        assert!(resolve_card_path(&brain, root.join("secret.md").to_str().unwrap()).is_err());
        assert!(resolve_card_path(&brain, "topics/missing.md").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
