//! First run has no store, watcher or menu polling until the profile is saved.
use learnforge_core::{AppConfig, ConfigDir};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub fn location() -> anyhow::Result<(ConfigDir, Option<PathBuf>)> {
    let mut dir = ConfigDir::current()?;
    let mut args = std::env::args_os();
    let path = if args.any(|arg| arg == "--config") {
        let path = PathBuf::from(
            args.next()
                .ok_or_else(|| anyhow::anyhow!("missing config file"))?,
        );
        dir.dir = path.parent().unwrap_or(Path::new(".")).to_owned();
        Some(path)
    } else {
        None
    };
    Ok((dir, path))
}

pub fn configured() -> bool {
    location().is_ok_and(|(dir, path)| path.is_some() || dir.main_file().exists())
}

pub fn start(app: &AppHandle, cfg: &AppConfig) -> anyhow::Result<()> {
    learnforge_core::initialize_zone(cfg)?;
    if app.manage(crate::command_center::ControlState::new(Some(cfg))) {
        crate::menubar::setup(app)?;
        crate::radar_service::setup(app);
    }
    Ok(())
}

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Availability {
    Ready,
    NotSetUp,
    ToolMissing,
}

#[derive(Serialize)]
pub struct Setup {
    configured: bool,
    name: String,
    language: String,
    modules: Vec<(&'static str, Availability)>,
}

fn probe(
    cfg: &AppConfig,
    home: &Path,
    path: &std::ffi::OsStr,
    codexbar: &Path,
) -> Vec<(&'static str, Availability)> {
    use Availability::*;
    use std::os::unix::fs::PermissionsExt;
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let binary = |name: &str| {
        std::env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .any(|dir| executable(&dir.join(name)))
            || executable(&home.join(".local/bin").join(name))
    };
    let tool = |found| if found { Ready } else { ToolMissing };
    let data = |found| if found { Ready } else { NotSetUp };
    let t = &cfg.tools;
    let career = cfg
        .paths
        .job_search_dir
        .as_ref()
        .is_some_and(|dir| dir.is_dir());
    let market = t.market_dir.as_ref();
    let python = t
        .python
        .as_deref()
        .map(executable)
        .unwrap_or_else(|| binary("python3"));
    vec![
        ("Ollama", tool(binary("ollama"))),
        ("yt-dlp", tool(binary("yt-dlp"))),
        ("ffmpeg", tool(binary("ffmpeg"))),
        (
            "Mac Sentinel",
            data(hengentos_control::security::default_db(home).is_file()),
        ),
        ("codexbar", tool(executable(codexbar))),
        ("agentos-pm", tool(binary("agentos-pm"))),
        ("career", data(career)),
        (
            "market",
            data(
                career
                    && market.is_some_and(|p| p.join("market-review/agentos-jobs.json").is_file()),
            ),
        ),
        (
            "tailor",
            if !career || t.resume.is_none() || t.applications_dir.is_none() || market.is_none() {
                NotSetUp
            } else {
                tool(
                    python
                        && t.resume.as_ref().is_some_and(|p| p.is_file())
                        && t.tailor.as_ref().is_some_and(|p| p.is_file()),
                )
            },
        ),
        (
            "au",
            if career && cfg.profile.australian_scoring {
                tool(python)
            } else {
                NotSetUp
            },
        ),
    ]
}

#[tauri::command]
pub fn setup_status() -> Result<Setup, String> {
    let cfg = crate::load_config()?;
    let home = std::env::var_os("HOME").ok_or("HOME unavailable")?;
    let modules = probe(
        &cfg,
        Path::new(&home),
        &std::env::var_os("PATH").unwrap_or_default(),
        &hengentos_control::ai_usage::codexbar_binary(Path::new(&home)),
    );
    Ok(Setup {
        configured: configured(),
        name: cfg.profile.display_name,
        language: cfg.profile.language,
        modules,
    })
}

#[derive(Deserialize)]
pub struct Preferences {
    name: String,
    language: String,
    projects: Option<PathBuf>,
    courses: Option<PathBuf>,
    notes: Option<PathBuf>,
    data: Option<PathBuf>,
    jobs: Option<PathBuf>,
    au: bool,
    github: Option<String>,
    zone: Option<String>,
}

#[tauri::command]
pub fn finish_setup(app: AppHandle, preferences: Preferences) -> Result<Setup, String> {
    if configured() {
        return Err("already configured".into());
    }
    let dir = ConfigDir::current().map_err(|e| e.to_string())?;
    let mut cfg = dir.load(None).map_err(|e| e.to_string())?;
    let p = preferences;
    cfg.profile.display_name = p.name;
    cfg.profile.language = p.language;
    cfg.profile.github_user = p.github;
    cfg.profile.time_zone = p.zone;
    cfg.profile.australian_scoring = p.jobs.is_some() && p.au;
    cfg.paths.job_search_dir = p.jobs;
    if let Some(v) = p.projects {
        cfg.paths.projects_dir = v;
    }
    if let Some(v) = p.courses {
        cfg.paths.courses_dir = v;
    }
    if let Some(v) = p.notes {
        cfg.paths.brain_dir = v;
    }
    if let Some(v) = p.data {
        cfg.paths.data_dir = v;
    }
    dir.create(&cfg)
        .and_then(|_| start(&app, &cfg))
        .map_err(|e| e.to_string())?;
    setup_status()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probing_empty_home_never_writes_or_claims_ready() {
        let home = std::env::temp_dir().join(format!("empty-setup-{}", std::process::id()));
        let cfg = ConfigDir::new(home.clone()).load(None).unwrap();
        let states = probe(
            &cfg,
            &home,
            std::ffi::OsStr::new(""),
            &home.join("missing-codexbar"),
        );
        assert_eq!(states.len(), 10);
        assert!(states.iter().all(|(_, s)| *s != Availability::Ready));
        assert!(!home.exists());
    }
}
