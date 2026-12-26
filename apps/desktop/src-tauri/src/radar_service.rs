//! Runs the Project Radar watcher inside the resident menu bar app.
//!
//! One supervisor thread checks the persisted toggle and the resource guard, and
//! starts, pauses or stops a single watcher thread accordingly. The watcher holds
//! [`WatcherLock`], so it never runs next to a CLI `learnforge watch`.

use chrono::{DateTime, Local, Utc};
use learnforge_core::{AppConfig, GuardDecision};
use learnforge_guard::{capture_snapshot, evaluate_local_guard};
use learnforge_radar::{
    Embedder, HintMatch, LockAttempt, OllamaEmbedder, RadarOptions, RadarOutcome, WatchControl,
    WatchOptions, WatcherLock, run_watch,
};
use learnforge_storage::Store;
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt as _;

/// How often the guard and toggle are re-checked (a toggle also wakes it at once).
const CHECK_EVERY: Duration = Duration::from_secs(60);

/// Tells the frontend to re-read `radar_status`.
pub const CHANGED_EVENT: &str = "radar-changed";

/// What the watcher is actually doing right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Runtime {
    Stopped,
    Watching,
    /// The guard says the Mac is overloaded (reason).
    Paused(String),
    /// Another process already watches (holder).
    External(String),
    Failed(String),
}

/// User-facing radar status: persisted switches combined with [`Runtime`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RadarStatus {
    /// `off` | `snoozed` | `on` | `paused` | `external` | `starting` | `error`
    pub state: &'static str,
    pub detail: Option<String>,
    pub snoozed_until: Option<DateTime<Utc>>,
}

pub fn status(enabled: bool, snoozed: Option<DateTime<Utc>>, runtime: &Runtime) -> RadarStatus {
    let (state, detail) = match runtime {
        _ if !enabled => ("off", None),
        _ if snoozed.is_some() => ("snoozed", None),
        Runtime::Stopped => ("starting", None),
        Runtime::Watching => ("on", None),
        Runtime::Paused(why) => ("paused", Some(why.clone())),
        Runtime::External(holder) => ("external", Some(holder.clone())),
        Runtime::Failed(why) => ("error", Some(why.clone())),
    };
    RadarStatus {
        state,
        detail,
        snoozed_until: snoozed.filter(|_| enabled),
    }
}

impl RadarStatus {
    pub fn tray_line(&self) -> String {
        let detail = self.detail.as_deref().unwrap_or_default();
        let text = match self.state {
            "snoozed" => match self.snoozed_until {
                Some(t) => format!("snoozed until {}", t.with_timezone(&Local).format("%H:%M")),
                None => "snoozed".into(),
            },
            // First reason only: the menu would get very wide with all of them.
            "paused" => format!(
                "on · paused, Mac busy ({})",
                detail.split("; ").next().unwrap_or_default()
            ),
            "external" => format!("on · via {detail}"),
            "error" => format!("error · {detail}"),
            other => other.into(),
        };
        format!("📡 Radar: {text}")
    }
}

type OnHint = Arc<dyn Fn(&HintMatch) + Send + Sync>;

struct Worker {
    control: Arc<WatchControl>,
    thread: JoinHandle<Result<(), String>>,
}

/// Owns at most one watcher thread and moves it to the wanted state.
struct Supervisor {
    worker: Option<Worker>,
    on_hint: OnHint,
}

impl Supervisor {
    fn new(on_hint: OnHint) -> Self {
        Self {
            worker: None,
            on_hint,
        }
    }

    fn step(&mut self, cfg: &AppConfig, enabled: bool, overload: Option<String>) -> Runtime {
        if !enabled {
            if let Some(w) = self.worker.take() {
                w.control.stop.store(true, Ordering::Relaxed);
                let _ = w.thread.join();
            }
            return Runtime::Stopped;
        }
        if let Some(w) = self.worker.take_if(|w| w.thread.is_finished()) {
            // Report the failure now; the next step starts a fresh watcher.
            return Runtime::Failed(match w.thread.join() {
                Ok(Ok(())) => "watcher stopped".into(),
                Ok(Err(e)) => e,
                Err(_) => "watcher crashed".into(),
            });
        }
        if self.worker.is_none() {
            let lock = match WatcherLock::acquire(&cfg.paths.data_dir, "desktop app") {
                Ok(LockAttempt::Acquired(lock)) => lock,
                Ok(LockAttempt::HeldBy(holder)) => return Runtime::External(holder),
                Err(e) => return Runtime::Failed(format!("{e:#}")),
            };
            self.worker = Some(self.spawn(cfg.clone(), lock, overload.is_some()));
        }
        if let Some(w) = &self.worker {
            w.control
                .paused
                .store(overload.is_some(), Ordering::Relaxed);
        }
        overload.map_or(Runtime::Watching, Runtime::Paused)
    }

    fn spawn(&self, cfg: AppConfig, lock: WatcherLock, paused: bool) -> Worker {
        let control = Arc::new(WatchControl::default());
        control.paused.store(paused, Ordering::Relaxed);
        let shared = control.clone();
        let on_hint = self.on_hint.clone();
        let thread = std::thread::spawn(move || {
            let _lock = lock; // released when this thread ends
            watch(&cfg, &shared, &*on_hint).map_err(|e| format!("{e:#}"))
        });
        Worker { control, thread }
    }

    #[cfg(test)]
    fn worker_id(&self) -> Option<std::thread::ThreadId> {
        self.worker.as_ref().map(|w| w.thread.thread().id())
    }
}

fn watch(
    cfg: &AppConfig,
    control: &WatchControl,
    on_hint: &(dyn Fn(&HintMatch) + Send + Sync),
) -> anyhow::Result<()> {
    let store = Store::open(&cfg.db_path())?;
    let embedder = OllamaEmbedder::from_config(cfg)?;
    let opts = WatchOptions {
        radar: RadarOptions {
            // Notifications go through tauri-plugin-notification instead of osascript.
            send_notification: false,
            ..RadarOptions::default()
        },
        tick: Duration::from_secs(1),
        ..WatchOptions::default()
    };
    run_watch(
        &cfg.paths.projects_dir,
        &store,
        Some(&embedder as &dyn Embedder),
        &opts,
        control,
        &mut |ev| {
            if let RadarOutcome::Hint(m) = &ev.outcome {
                on_hint(m);
            }
        },
    )
}

/// `(title, body)` of the native notification for a hint.
fn notification_text(m: &HintMatch) -> (String, String) {
    (
        format!("HengentOS 專案靈感 · {}", m.project_name),
        format!(
            "{}\n在 {} 可能可以套用：{}",
            m.concept_title, m.file_context, m.concept_tldr
        ),
    )
}

/// Managed state: last known runtime plus a way to wake the supervisor.
pub struct RadarService {
    runtime: Mutex<Runtime>,
    wake: Sender<()>,
}

/// Why the guard considers the Mac overloaded for private local work, if it does.
fn overload_reason(cfg: &AppConfig) -> Option<String> {
    match evaluate_local_guard(&capture_snapshot(), &cfg.guard, true) {
        GuardDecision::AllowLocal => None,
        GuardDecision::Defer { reason } | GuardDecision::FallbackCloud { reason } => Some(reason),
    }
}

pub fn setup(app: &AppHandle) {
    let (wake, woken) = channel();
    app.manage(RadarService {
        runtime: Mutex::new(Runtime::Stopped),
        wake,
    });
    let app = app.clone();
    std::thread::spawn(move || supervise(&app, &woken));
}

fn supervise(app: &AppHandle, woken: &Receiver<()>) {
    let notifier = app.clone();
    let mut supervisor = Supervisor::new(Arc::new(move |m| {
        let (title, body) = notification_text(m);
        let _ = notifier
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
        let _ = notifier.emit(CHANGED_EVENT, ());
    }));
    loop {
        let next = match read_enabled() {
            Ok((cfg, enabled)) => {
                let overload = if enabled { overload_reason(&cfg) } else { None };
                supervisor.step(&cfg, enabled, overload)
            }
            Err(e) => Runtime::Failed(e),
        };
        let service = app.state::<RadarService>();
        let changed = {
            let mut runtime = service.runtime.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *runtime, next.clone()) != next
        };
        if changed {
            crate::menubar::refresh_tray(app);
        }
        if woken.recv_timeout(CHECK_EVERY).is_ok() {
            while woken.try_recv().is_ok() {}
        }
    }
}

fn read_enabled() -> Result<(AppConfig, bool), String> {
    let cfg = crate::load_config()?;
    let store = Store::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    let enabled = store.radar_enabled().map_err(|e| e.to_string())?;
    Ok((cfg, enabled))
}

/// Current status from an already open store.
pub fn current_status(app: &AppHandle, store: &Store) -> Result<RadarStatus, String> {
    let enabled = store.radar_enabled().map_err(|e| e.to_string())?;
    let snoozed = store
        .radar_snoozed_until(Utc::now())
        .map_err(|e| e.to_string())?;
    let runtime = app
        .try_state::<RadarService>()
        .map(|s| s.runtime.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or(Runtime::Stopped);
    Ok(status(enabled, snoozed, &runtime))
}

/// Persists the toggle and applies it right away.
pub fn set_enabled(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let cfg = crate::load_config()?;
    Store::open(&cfg.db_path())
        .and_then(|s| s.set_radar_enabled(enabled))
        .map_err(|e| e.to_string())?;
    if let Some(service) = app.try_state::<RadarService>() {
        let _ = service.wake.send(());
    }
    crate::menubar::refresh_tray(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn status_precedence_is_off_then_snoozed_then_runtime() {
        let until = Utc::now() + ChronoDuration::hours(2);
        let paused = Runtime::Paused("Swap 28 GB > 4 GB limit".into());

        assert_eq!(status(false, Some(until), &paused).state, "off");
        let s = status(true, Some(until), &Runtime::Watching);
        assert_eq!((s.state, s.snoozed_until), ("snoozed", Some(until)));
        assert_eq!(status(true, None, &Runtime::Watching).state, "on");
        let s = status(true, None, &paused);
        assert_eq!(s.state, "paused");
        assert_eq!(s.detail.as_deref(), Some("Swap 28 GB > 4 GB limit"));
        assert_eq!(
            status(
                true,
                None,
                &Runtime::External("learnforge watch (pid 7)".into())
            )
            .state,
            "external"
        );
        assert_eq!(
            status(true, None, &Runtime::Failed("x".into())).state,
            "error"
        );
    }

    #[test]
    fn tray_line_names_every_state() {
        let line = |enabled, snoozed, rt: Runtime| status(enabled, snoozed, &rt).tray_line();
        assert_eq!(line(false, None, Runtime::Stopped), "📡 Radar: off");
        assert_eq!(line(true, None, Runtime::Watching), "📡 Radar: on");
        let until = Utc::now();
        assert_eq!(
            line(true, Some(until), Runtime::Watching),
            format!(
                "📡 Radar: snoozed until {}",
                until.with_timezone(&Local).format("%H:%M")
            )
        );
        assert_eq!(
            line(true, None, Runtime::Paused("Swap high; CPU high".into())),
            "📡 Radar: on · paused, Mac busy (Swap high)"
        );
        assert_eq!(
            line(
                true,
                None,
                Runtime::External("learnforge watch (pid 7)".into())
            ),
            "📡 Radar: on · via learnforge watch (pid 7)"
        );
    }

    fn temp_config(name: &str) -> AppConfig {
        let root =
            std::env::temp_dir().join(format!("learnforge-svc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("projects/demo")).unwrap();
        let mut cfg =
            AppConfig::load(std::path::Path::new("../../../config/learnforge.example.toml")).unwrap();
        cfg.paths.data_dir = root.join("data");
        cfg.paths.projects_dir = root.join("projects");
        cfg.ai.ollama_url = "http://127.0.0.1:9".into(); // nothing listens: no inference
        cfg
    }

    fn cleanup(cfg: &AppConfig) {
        let _ = std::fs::remove_dir_all(cfg.paths.data_dir.parent().unwrap());
    }

    fn lock_is_free(cfg: &AppConfig) -> bool {
        matches!(
            WatcherLock::acquire(&cfg.paths.data_dir, "test").unwrap(),
            LockAttempt::Acquired(_)
        )
    }

    #[test]
    fn supervisor_follows_toggle_and_guard() {
        let cfg = temp_config("toggle");
        let mut sup = Supervisor::new(Arc::new(|_| {}));

        assert_eq!(sup.step(&cfg, true, None), Runtime::Watching);
        assert!(!lock_is_free(&cfg), "a running watcher holds the lock");
        let first = sup.worker_id();

        assert_eq!(
            sup.step(&cfg, true, Some("RAM high".into())),
            Runtime::Paused("RAM high".into())
        );
        assert_eq!(sup.step(&cfg, true, None), Runtime::Watching);
        assert_eq!(sup.worker_id(), first, "pausing keeps the same watcher");

        assert_eq!(sup.step(&cfg, false, None), Runtime::Stopped);
        assert!(lock_is_free(&cfg), "switching off releases the lock");
        cleanup(&cfg);
    }

    #[test]
    fn supervisor_defers_to_an_external_watcher_then_takes_over() {
        let cfg = temp_config("external");
        let LockAttempt::Acquired(cli) =
            WatcherLock::acquire(&cfg.paths.data_dir, "learnforge watch").unwrap()
        else {
            panic!("lock should be free")
        };
        let mut sup = Supervisor::new(Arc::new(|_| {}));
        assert!(
            matches!(sup.step(&cfg, true, None), Runtime::External(h) if h.starts_with("learnforge watch"))
        );
        drop(cli);
        assert_eq!(sup.step(&cfg, true, None), Runtime::Watching);
        sup.step(&cfg, false, None);
        cleanup(&cfg);
    }

    #[test]
    fn supervisor_reports_a_watcher_that_died() {
        let mut cfg = temp_config("died");
        cfg.paths.projects_dir = cfg.paths.data_dir.join("missing");
        let mut sup = Supervisor::new(Arc::new(|_| {}));
        sup.step(&cfg, true, None);
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            matches!(sup.step(&cfg, true, None), Runtime::Failed(e) if e.contains("projects_dir"))
        );
        cleanup(&cfg);
    }

    #[test]
    fn hint_notification_names_project_concept_and_file() {
        let (title, body) = notification_text(&HintMatch {
            hint_id: "h".into(),
            project_name: "sample-project".into(),
            file_context: "sample-project/src/retry.ts".into(),
            concept_slug: "retry".into(),
            concept_title: "Retry Queue".into(),
            concept_tldr: "Back off with jitter.".into(),
            wiki_path: "topics/retry.md".into(),
            raw_score: 0.7,
            score: 0.7,
            method: "fts".into(),
            fallback_reason: None,
        });
        assert_eq!(title, "HengentOS 專案靈感 · sample-project");
        assert!(body.starts_with("Retry Queue\n"), "{body}");
        assert!(body.contains("sample-project/src/retry.ts") && body.contains("Back off with jitter."));
    }
}
