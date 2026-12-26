//! Phase 3 Project Radar — smart and quiet.
//!
//! 1. [`gate`] decides *when* to look (branch switch, new file, 120s quiet after save).
//! 2. [`rank`] decides *what* is relevant (local Ollama embeddings, FTS fallback).
//! 3. [`evaluate_context`] enforces quietness (snooze, ≤3/day, 14-day cooldown,
//!    "ignore" down-weighting) and records/notifies at most one hint.
//!
//! Private project code never leaves the Mac: context goes only to SQLite FTS or a
//! loopback Ollama endpoint gated by `learnforge-guard`.

pub mod context;
pub mod gate;
pub mod lock;
pub mod rank;

pub use context::{
    ProjectContext, extract_branch_context, extract_file_context, is_watchable_path,
    should_inspect_path,
};
pub use gate::{GateConfig, Trigger, TriggerGate, TriggerReason, branch_from_head};
pub use lock::{LockAttempt, WatcherLock};
pub use rank::{Embedder, RankOptions, RankReport, Ranked, rank_concepts};

use anyhow::{Context as _, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use learnforge_ai::LocalEmbedder;
use learnforge_core::AppConfig;
use learnforge_storage::Store;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Projects the radar never hints on (its own repo).
const SELF_PROJECTS: &[&str] = &["learnforge"];

#[derive(Debug, Clone, PartialEq)]
pub struct RadarOptions {
    pub max_per_day: i64,
    pub cooldown_days: i64,
    pub rank: RankOptions,
    pub send_notification: bool,
}

impl Default for RadarOptions {
    fn default() -> Self {
        Self {
            max_per_day: 3,
            cooldown_days: 14,
            rank: RankOptions::default(),
            send_notification: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HintMatch {
    pub hint_id: String,
    pub project_name: String,
    pub file_context: String,
    pub concept_slug: String,
    pub concept_title: String,
    pub concept_tldr: String,
    pub wiki_path: String,
    pub raw_score: f64,
    pub score: f64,
    pub method: String,
    /// Why embeddings were skipped for this hint (None when they were used).
    pub fallback_reason: Option<String>,
}

/// What a single evaluation decided (for logs, CLI status and the demo).
#[derive(Debug, Clone, PartialEq)]
pub enum RadarOutcome {
    Hint(HintMatch),
    Snoozed {
        until: DateTime<Utc>,
    },
    DailyCapReached,
    SelfProject,
    NoContext,
    NoMatch {
        method: String,
        fallback_reason: Option<String>,
        /// Best candidate that was only blocked by the 14-day cooldown, if any.
        cooled_down: Option<String>,
    },
}

/// Evaluates one triggered context and records/notifies at most one hint.
pub fn evaluate_context(
    store: &Store,
    embedder: Option<&dyn Embedder>,
    ctx: &ProjectContext,
    opts: &RadarOptions,
    now: DateTime<Utc>,
) -> Result<RadarOutcome> {
    if SELF_PROJECTS.contains(&ctx.project_name.as_str()) {
        return Ok(RadarOutcome::SelfProject);
    }
    // Cheap gates first so a quiet radar costs no Ollama work at all.
    if let Some(until) = store.radar_snoozed_until(now)? {
        return Ok(RadarOutcome::Snoozed { until });
    }
    if store.project_hints_since(now - ChronoDuration::hours(24))? >= opts.max_per_day {
        return Ok(RadarOutcome::DailyCapReached);
    }

    let report = rank_concepts(store, embedder, ctx, &opts.rank)?;
    let cooldown_since = now - ChronoDuration::days(opts.cooldown_days);
    let mut cooled_down = None;
    for r in &report.ranked {
        if store.concept_hinted_since(&r.concept.slug, cooldown_since)? {
            cooled_down.get_or_insert_with(|| r.concept.slug.clone());
            continue;
        }
        let hint_id = store.record_project_hint_at(
            &ctx.project_name,
            &ctx.file_context,
            &r.concept.slug,
            r.raw_score,
            Some(&r.method),
            now,
        )?;
        let m = HintMatch {
            hint_id,
            project_name: ctx.project_name.clone(),
            file_context: ctx.file_context.clone(),
            concept_slug: r.concept.slug.clone(),
            concept_title: r.concept.title.clone(),
            concept_tldr: r.concept.tldr.clone(),
            wiki_path: r.concept.wiki_path.clone(),
            raw_score: r.raw_score,
            score: r.score,
            method: r.method.clone(),
            fallback_reason: report.fallback_reason.clone(),
        };
        if opts.send_notification {
            let _ = send_macos_notification(
                &format!("HengentOS 專案靈感 · {}", m.project_name),
                &m.concept_title,
                &format!(
                    "在 {} 可能可以套用：{}（在 HengentOS 選單 → Radar：查看卡片 / +30 XP / 忽略）",
                    m.file_context, m.concept_tldr
                ),
            );
        }
        return Ok(RadarOutcome::Hint(m));
    }
    Ok(RadarOutcome::NoMatch {
        method: report.method,
        fallback_reason: report.fallback_reason,
        cooled_down,
    })
}

/// Builds the context for a gate trigger and evaluates it.
pub fn evaluate_trigger(
    store: &Store,
    embedder: Option<&dyn Embedder>,
    projects_dir: &Path,
    trigger: &Trigger,
    opts: &RadarOptions,
    now: DateTime<Utc>,
) -> Result<RadarOutcome> {
    let ctx = match trigger {
        Trigger::File { path, .. } => {
            if !should_inspect_path(projects_dir, path) {
                return Ok(RadarOutcome::NoContext);
            }
            extract_file_context(projects_dir, path)
        }
        Trigger::Branch { project_dir, head } => {
            extract_branch_context(projects_dir, project_dir, head)
        }
    };
    match ctx {
        Some(ctx) => evaluate_context(store, embedder, &ctx, opts, now),
        None => Ok(RadarOutcome::NoContext),
    }
}

/// Sync bridge from the radar to the guarded async Ollama client in `learnforge-ai`.
pub struct OllamaEmbedder {
    inner: LocalEmbedder,
    rt: tokio::runtime::Runtime,
}

impl OllamaEmbedder {
    pub fn new(inner: LocalEmbedder) -> Result<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("failed to build embeddings runtime")?;
        Ok(Self { inner, rt })
    }

    pub fn from_config(cfg: &AppConfig) -> Result<Self> {
        Self::new(LocalEmbedder::from_config(cfg))
    }
}

impl Embedder for OllamaEmbedder {
    fn model_id(&self) -> &str {
        self.inner.model()
    }

    fn embed_batch(&self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String> {
        // Run on a scoped plain thread so this works even when called from inside
        // another Tokio runtime (e.g. the CLI's `#[tokio::main]`).
        std::thread::scope(|s| {
            s.spawn(|| {
                self.rt
                    .block_on(self.inner.embed_batch_private(texts))
                    .map_err(|e| e.to_string())
            })
            .join()
            .unwrap_or_else(|_| Err("embedding thread panicked".into()))
        })
    }
}

#[derive(Debug, Clone)]
pub struct WatchOptions {
    pub gate: GateConfig,
    pub radar: RadarOptions,
    /// How often pending quiet windows are checked.
    pub tick: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            gate: GateConfig::default(),
            radar: RadarOptions::default(),
            tick: Duration::from_secs(5),
        }
    }
}

/// Live switches for a running [`run_watch`], shared across threads.
#[derive(Debug, Default)]
pub struct WatchControl {
    /// Makes `run_watch` return within one tick.
    pub stop: AtomicBool,
    /// Changes are still noted but nothing is inspected, embedded or hinted.
    /// On resume only the latest change is evaluated.
    pub paused: AtomicBool,
}

/// Watcher event surfaced to the caller (CLI log / demo).
#[derive(Debug, Clone, PartialEq)]
pub struct WatchEvent {
    pub trigger: Trigger,
    pub outcome: RadarOutcome,
}

/// Runs the CLI radar until the process is stopped. Returns immediately when
/// another watcher (e.g. the desktop app) already runs; that is not an error, so
/// launchd does not restart it in a loop.
pub fn run_watch_loop(cfg: &AppConfig, opts: &WatchOptions, use_embeddings: bool) -> Result<()> {
    let _lock = match WatcherLock::acquire(&cfg.paths.data_dir, "learnforge watch")? {
        LockAttempt::Acquired(lock) => lock,
        LockAttempt::HeldBy(holder) => {
            println!("Project Radar is already running in {holder}; not starting a second one.");
            return Ok(());
        }
    };
    let store = Store::open(&cfg.db_path())?;
    let embedder = if use_embeddings {
        Some(OllamaEmbedder::from_config(cfg)?)
    } else {
        None
    };
    println!(
        "LearnForge Project Radar watching {} (quiet {}s, ≤{}/day, {}-day cooldown, ranking: {})...",
        cfg.paths.projects_dir.display(),
        opts.gate.quiet.as_secs(),
        opts.radar.max_per_day,
        opts.radar.cooldown_days,
        if use_embeddings {
            format!(
                "ollama {} ≥{:.2} → FTS fallback",
                cfg.ai.ollama_embed_model, opts.radar.rank.min_similarity
            )
        } else {
            "FTS only".into()
        }
    );
    run_watch(
        &cfg.paths.projects_dir,
        &store,
        embedder.as_ref().map(|e| e as &dyn Embedder),
        opts,
        &WatchControl::default(),
        &mut |ev| log_watch_event(ev),
    )
}

pub fn log_watch_event(ev: &WatchEvent) {
    let what = match &ev.trigger {
        Trigger::File { path, reason } => format!("{} {}", reason.label(), path.display()),
        Trigger::Branch { project_dir, head } => format!(
            "branch-switch {} → {}",
            project_dir.display(),
            branch_from_head(head)
        ),
    };
    match &ev.outcome {
        RadarOutcome::Hint(m) => {
            println!(
                "[hint] {} ({}) -> {} [{}] score {:.3} (raw {:.3}, {}) id={}",
                m.project_name,
                m.file_context,
                m.concept_title,
                m.wiki_path,
                m.score,
                m.raw_score,
                m.method,
                m.hint_id
            );
            if let Some(r) = &m.fallback_reason {
                println!("       (FTS fallback: {r})");
            }
        }
        RadarOutcome::NoMatch {
            method,
            fallback_reason,
            cooled_down,
        } => {
            let mut line = format!("[radar] {what}: no match via {method}");
            if let Some(r) = fallback_reason {
                line.push_str(&format!(" (fallback: {r})"));
            }
            if let Some(slug) = cooled_down {
                line.push_str(&format!(" (best '{slug}' on 14-day cooldown)"));
            }
            println!("{line}");
        }
        RadarOutcome::Snoozed { until } => {
            println!("[radar] {what}: snoozed until {}", until.to_rfc3339())
        }
        RadarOutcome::DailyCapReached => println!("[radar] {what}: daily hint cap reached"),
        RadarOutcome::SelfProject | RadarOutcome::NoContext => {}
    }
}

/// Core watcher: FSEvents → [`TriggerGate`] → [`evaluate_trigger`]. Returns when
/// `control.stop` becomes true. Testable/stoppable; used by the CLI and the demo.
pub fn run_watch(
    projects_dir: &Path,
    store: &Store,
    embedder: Option<&dyn Embedder>,
    opts: &WatchOptions,
    control: &WatchControl,
    on_event: &mut dyn FnMut(&WatchEvent),
) -> Result<()> {
    if !projects_dir.exists() {
        anyhow::bail!("projects_dir does not exist: {}", projects_dir.display());
    }
    // FSEvents reports canonical paths (/private/var/... on macOS).
    let projects_dir = projects_dir
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", projects_dir.display()))?;

    let (tx, rx) = channel::<notify::Result<Event>>();
    let mut watcher =
        notify::recommended_watcher(tx).context("failed to start FSEvents watcher")?;
    watcher
        .watch(&projects_dir, RecursiveMode::Recursive)
        .with_context(|| format!("failed to watch {}", projects_dir.display()))?;

    let mut gate = TriggerGate::new(opts.gate);
    for (project_dir, head) in scan_heads(&projects_dir) {
        gate.prime_head(&project_dir, &head);
    }
    let mut known_files: HashSet<PathBuf> = HashSet::new();

    let emit = |trigger: Trigger, on_event: &mut dyn FnMut(&WatchEvent)| match evaluate_trigger(
        store,
        embedder,
        &projects_dir,
        &trigger,
        &opts.radar,
        Utc::now(),
    ) {
        Ok(outcome) => on_event(&WatchEvent { trigger, outcome }),
        Err(err) => eprintln!("[radar warn] {err}"),
    };

    let mut was_paused = false;
    while !control.stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(opts.tick) {
            Ok(Ok(event)) => {
                let now = Instant::now();
                for path in &event.paths {
                    if let Some(project_dir) = head_file_project(&projects_dir, path) {
                        if let Ok(head) = std::fs::read_to_string(path) {
                            gate.on_head_changed(&project_dir, &head, now);
                        }
                        continue;
                    }
                    if !is_watchable_path(&projects_dir, path) || !path.is_file() {
                        continue;
                    }
                    match event.kind {
                        EventKind::Create(_)
                            if !known_files.contains(path) && !is_git_tracked(path) =>
                        {
                            known_files.insert(path.clone());
                            if control.paused.load(Ordering::Relaxed) {
                                gate.on_saved(path, now);
                            } else if let Some(t) = gate.on_created(path, now) {
                                emit(t, on_event);
                            }
                        }
                        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any => {
                            known_files.insert(path.clone());
                            gate.on_saved(path, now);
                        }
                        _ => {}
                    }
                }
            }
            Ok(Err(err)) => eprintln!("[radar watch error] {err:?}"),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if control.paused.load(Ordering::Relaxed) {
            was_paused = true;
        } else if std::mem::take(&mut was_paused) {
            if let Some(t) = gate.poll_latest(Instant::now()) {
                emit(t, on_event);
            }
        } else {
            for t in gate.poll(Instant::now()) {
                emit(t, on_event);
            }
        }
    }
    Ok(())
}

/// `<project>/.git/HEAD` → `<project>` (only for real `.git` directories).
fn head_file_project(projects_dir: &Path, path: &Path) -> Option<PathBuf> {
    if path.file_name()? != "HEAD" {
        return None;
    }
    let git_dir = path.parent()?;
    if git_dir.file_name()? != ".git" {
        return None;
    }
    let project_dir = git_dir.parent()?;
    project_dir
        .starts_with(projects_dir)
        .then(|| project_dir.to_path_buf())
}

/// HEAD of every `<projects_dir>/<name>/.git/HEAD` at startup.
fn scan_heads(projects_dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(projects_dir) else {
        return vec![];
    };
    entries
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let head = std::fs::read_to_string(dir.join(".git").join("HEAD")).ok()?;
            Some((dir, head))
        })
        .collect()
}

/// A git-tracked path is an existing file being re-saved (e.g. atomic rename), not new.
fn is_git_tracked(path: &Path) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["ls-files", "--error-unmatch", "--"])
        .arg(name)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn send_macos_notification(title: &str, subtitle: &str, body: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\" subtitle \"{}\"",
            esc(body),
            esc(title),
            esc(subtitle)
        );
        let _ = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (title, subtitle, body);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use learnforge_core::{GuardConfig, RawItem, SkillDomain, SourceKind, SynthesizedConcept};
    use std::cell::{Cell, RefCell};

    fn seed(store: &mut Store, slug: &str, title: &str, tldr: &str, tags: &[&str]) {
        let item = RawItem {
            id: format!("i-{slug}"),
            source_id: "yt".into(),
            source_name: "Test".into(),
            kind: SourceKind::YoutubeChannel,
            skill_domain: SkillDomain::SystemDesign,
            title: title.into(),
            url_or_path: format!("https://example.com/{slug}"),
            content: tldr.into(),
            content_hash: format!("h-{slug}"),
            duration_secs: None,
            is_private: false,
            fetched_at: Utc::now(),
        };
        let concept = SynthesizedConcept {
            slug: slug.into(),
            title: title.into(),
            skill_domain: SkillDomain::SystemDesign,
            category: "system_design".into(),
            difficulty: "intermediate".into(),
            signal_score: 90,
            slop_flags: vec![],
            tldr: tldr.into(),
            mental_model: String::new(),
            mermaid_diagram: "flowchart LR\n  A --> B".into(),
            key_takeaways: vec![],
            real_world_cases: vec![],
            project_hooks: vec![],
            highlight_start_secs: None,
            highlight_reason: None,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            related_topics: vec![],
            quizzes: vec![],
        };
        store
            .save_concept(&item, &concept, &format!("topics/{slug}.md"), None)
            .unwrap();
    }

    fn seeded_store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        seed(
            &mut store,
            "outbox-pattern",
            "Transactional Outbox Pattern",
            "Prevent dual writes with an outbox table and webhook relay.",
            &["outbox", "webhook"],
        );
        seed(
            &mut store,
            "retry-backoff",
            "Retry Queue with Exponential Backoff",
            "Retry failed jobs from a queue with exponential backoff and jitter.",
            &["retry", "queue", "backoff"],
        );
        store
    }

    fn ctx(keywords: &[&str]) -> ProjectContext {
        ProjectContext {
            project_name: "sample-project".into(),
            file_context: "src/jobs/retry_queue.ts".into(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            snippet: keywords.join(" "),
        }
    }

    fn quiet_opts() -> RadarOptions {
        RadarOptions {
            send_notification: false,
            ..Default::default()
        }
    }

    /// Deterministic local bag-of-words "embedding" over a fixed vocabulary.
    struct FakeEmbedder {
        calls: Cell<usize>,
        texts_embedded: Cell<usize>,
        fail: Option<String>,
        seen: RefCell<Vec<String>>,
    }

    impl FakeEmbedder {
        fn ok() -> Self {
            Self {
                calls: Cell::new(0),
                texts_embedded: Cell::new(0),
                fail: None,
                seen: RefCell::new(vec![]),
            }
        }
        fn failing(reason: &str) -> Self {
            Self {
                fail: Some(reason.into()),
                ..Self::ok()
            }
        }
    }

    const VOCAB: &[&str] = &[
        "retry", "queue", "backoff", "jitter", "outbox", "webhook", "dual", "write", "react", "css",
    ];

    impl Embedder for FakeEmbedder {
        fn model_id(&self) -> &str {
            "fake-embed"
        }
        fn embed_batch(&self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String> {
            self.calls.set(self.calls.get() + 1);
            if let Some(r) = &self.fail {
                return Err(r.clone());
            }
            self.texts_embedded
                .set(self.texts_embedded.get() + texts.len());
            self.seen.borrow_mut().extend(texts.iter().cloned());
            Ok(texts
                .iter()
                .map(|t| {
                    let lower = t.to_ascii_lowercase();
                    VOCAB
                        .iter()
                        .map(|w| lower.matches(w).count() as f32 + 0.01)
                        .collect()
                })
                .collect())
        }
    }

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn embedding_ranking_stores_real_cosine_and_caches_concept_vectors() {
        let store = seeded_store();
        let emb = FakeEmbedder::ok();
        let now = t("2026-12-21T01:00:00Z");

        let out = evaluate_context(
            &store,
            Some(&emb),
            &ctx(&["retry", "queue", "backoff", "jitter"]),
            &quiet_opts(),
            now,
        )
        .unwrap();
        let RadarOutcome::Hint(m) = out else {
            panic!("expected hint, got {out:?}")
        };
        assert_eq!(m.concept_slug, "retry-backoff");
        assert_eq!(m.method, "embedding:fake-embed");
        assert!(m.raw_score > 0.55 && m.raw_score <= 1.0, "{}", m.raw_score);
        assert_ne!(m.raw_score, 0.80, "no more fake score");
        let rec = &store.recent_project_hints(1).unwrap()[0];
        assert!((rec.similarity_score - m.raw_score).abs() < 1e-9);
        assert_eq!(rec.match_method.as_deref(), Some("embedding:fake-embed"));
        // 1 query + 2 concepts embedded on a cold cache.
        assert_eq!(emb.texts_embedded.get(), 3);

        // Warm cache: second evaluation only embeds the query.
        let _ = evaluate_context(
            &store,
            Some(&emb),
            &ctx(&["outbox", "webhook", "dual", "write"]),
            &quiet_opts(),
            now + ChronoDuration::minutes(5),
        )
        .unwrap();
        assert_eq!(emb.calls.get(), 2);
        assert_eq!(emb.texts_embedded.get(), 4);
    }

    #[test]
    fn threshold_is_configurable_and_irrelevant_code_gets_no_hint() {
        let store = seeded_store();
        let emb = FakeEmbedder::ok();
        let now = t("2026-12-21T01:00:00Z");
        let out = evaluate_context(
            &store,
            Some(&emb),
            &ctx(&["react", "css"]),
            &quiet_opts(),
            now,
        )
        .unwrap();
        assert!(
            matches!(out, RadarOutcome::NoMatch { ref method, .. } if method == "embedding:fake-embed")
        );

        let mut strict = quiet_opts();
        strict.rank.min_similarity = 0.999;
        let out = evaluate_context(
            &store,
            Some(&emb),
            &ctx(&["retry", "queue", "webhook"]),
            &strict,
            now,
        )
        .unwrap();
        assert!(matches!(out, RadarOutcome::NoMatch { .. }), "{out:?}");
        assert!(store.recent_project_hints(5).unwrap().is_empty());
    }

    #[test]
    fn falls_back_to_fts_with_real_lexical_score_when_embeddings_fail() {
        let store = seeded_store();
        let emb = FakeEmbedder::failing("guard blocked local embeddings: RAM 91% > 75% limit");
        let out = evaluate_context(
            &store,
            Some(&emb),
            &ctx(&["retry", "queue", "backoff", "worker"]),
            &quiet_opts(),
            t("2026-12-21T01:00:00Z"),
        )
        .unwrap();
        let RadarOutcome::Hint(m) = out else {
            panic!("expected FTS fallback hint, got {out:?}")
        };
        assert_eq!(m.method, "fts");
        assert_eq!(m.concept_slug, "retry-backoff");
        assert!(
            (m.raw_score - 0.75).abs() < 1e-9,
            "3 of 4 keywords: {}",
            m.raw_score
        );
    }

    #[test]
    fn falls_back_to_fts_when_ollama_is_down() {
        let store = seeded_store();
        // Nothing listens on port 9 (discard); the real guarded client must fail fast.
        let real = OllamaEmbedder::new(
            LocalEmbedder::new("http://127.0.0.1:9", "bge-m3", GuardConfig::default())
                .without_guard_for_tests(),
        )
        .unwrap();
        let out = evaluate_context(
            &store,
            Some(&real),
            &ctx(&["outbox", "webhook", "relay"]),
            &quiet_opts(),
            t("2026-12-21T01:00:00Z"),
        )
        .unwrap();
        let RadarOutcome::Hint(m) = out else {
            panic!("expected FTS fallback hint, got {out:?}")
        };
        assert_eq!(m.method, "fts");
        assert_eq!(m.concept_slug, "outbox-pattern");
    }

    #[test]
    fn snooze_daily_cap_and_cooldown_keep_the_radar_quiet() {
        let mut store = seeded_store();
        for i in 0..4 {
            seed(
                &mut store,
                &format!("retry-extra-{i}"),
                &format!("Retry variant {i}"),
                "Retry queue backoff jitter idempotency.",
                &["retry"],
            );
        }
        let emb = FakeEmbedder::ok();
        let opts = quiet_opts();
        let c = ctx(&["retry", "queue", "backoff", "jitter"]);
        let t0 = t("2026-12-21T01:00:00Z");

        store
            .snooze_radar_until(t0 + ChronoDuration::hours(2))
            .unwrap();
        let out = evaluate_context(&store, Some(&emb), &c, &opts, t0).unwrap();
        assert!(matches!(out, RadarOutcome::Snoozed { .. }));
        assert_eq!(emb.calls.get(), 0, "snoozed radar does no Ollama work");

        let after = t0 + ChronoDuration::hours(3);
        let mut slugs = HashSet::new();
        for i in 0..3 {
            let out = evaluate_context(
                &store,
                Some(&emb),
                &c,
                &opts,
                after + ChronoDuration::minutes(i),
            )
            .unwrap();
            let RadarOutcome::Hint(m) = out else {
                panic!("hint {i}: {out:?}")
            };
            assert!(slugs.insert(m.concept_slug), "14-day cooldown: no repeats");
        }
        let out = evaluate_context(
            &store,
            Some(&emb),
            &c,
            &opts,
            after + ChronoDuration::minutes(10),
        )
        .unwrap();
        assert_eq!(out, RadarOutcome::DailyCapReached);
        assert_eq!(store.recent_project_hints(10).unwrap().len(), 3);
    }

    #[test]
    fn ignoring_a_topic_lowers_its_future_score() {
        let store = seeded_store();
        let emb = FakeEmbedder::ok();
        let c = ctx(&["retry", "queue", "webhook"]);
        let t0 = t("2026-12-21T01:00:00Z");

        let before = rank_concepts(&store, Some(&emb), &c, &RankOptions::default()).unwrap();
        let retry_before = before
            .ranked
            .iter()
            .find(|r| r.concept.slug == "retry-backoff")
            .unwrap()
            .score;

        // User ignores a retry hint.
        let id = store
            .record_project_hint_at(
                "sample-project",
                "a.ts",
                "retry-backoff",
                0.9,
                Some("fts"),
                t0,
            )
            .unwrap();
        store.rate_project_hint(&id, "ignored").unwrap();

        let after = rank_concepts(
            &store,
            Some(&emb),
            &c,
            &RankOptions {
                min_similarity: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let retry_after = after
            .ranked
            .iter()
            .find(|r| r.concept.slug == "retry-backoff")
            .unwrap();
        assert!((retry_after.weight - 0.8).abs() < 1e-9);
        assert!(retry_after.score < retry_before);
        assert!(
            (retry_after.raw_score - retry_before).abs() < 1e-9,
            "raw similarity unchanged"
        );
    }

    #[test]
    fn self_project_and_context_text_stay_local() {
        let store = seeded_store();
        let emb = FakeEmbedder::ok();
        let mut c = ctx(&["retry"]);
        c.project_name = "learnforge".into();
        let out = evaluate_context(&store, Some(&emb), &c, &quiet_opts(), Utc::now()).unwrap();
        assert_eq!(out, RadarOutcome::SelfProject);
        assert_eq!(emb.calls.get(), 0);
    }

    #[test]
    fn evaluates_a_real_file_trigger_end_to_end() {
        let store = seeded_store();
        let tmp = std::env::temp_dir().join(format!("learnforge-radar-e2e-{}", std::process::id()));
        let file = tmp.join("sample-project/src/webhook_outbox.ts");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            "export async function publishOutboxWebhook() { relay() }",
        )
        .unwrap();

        let trigger = Trigger::File {
            path: file.clone(),
            reason: TriggerReason::QuietAfterSave,
        };
        let now = t("2026-12-21T01:00:00Z");
        let first = evaluate_trigger(&store, None, &tmp, &trigger, &quiet_opts(), now).unwrap();
        assert!(
            matches!(&first, RadarOutcome::Hint(m) if m.concept_slug == "outbox-pattern"),
            "{first:?}"
        );
        let second = evaluate_trigger(&store, None, &tmp, &trigger, &quiet_opts(), now).unwrap();
        assert!(
            matches!(&second, RadarOutcome::NoMatch { cooled_down: Some(s), .. } if s == "outbox-pattern"),
            "{second:?}"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_git_head_paths() {
        let root = Path::new("/p");
        assert_eq!(
            head_file_project(root, Path::new("/p/app/.git/HEAD")),
            Some(PathBuf::from("/p/app"))
        );
        assert_eq!(
            head_file_project(root, Path::new("/p/app/.git/ORIG_HEAD")),
            None
        );
        assert_eq!(head_file_project(root, Path::new("/p/app/src/HEAD")), None);
        assert_eq!(head_file_project(root, Path::new("/q/app/.git/HEAD")), None);
    }

    #[test]
    fn concept_vectors_backfill_lazily_and_survive_restart() {
        let dir = std::env::temp_dir().join(format!("learnforge-backfill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("t.db");
        let mut store = Store::open(&db).unwrap();
        for i in 0..11 {
            seed(
                &mut store,
                &format!("c{i}"),
                &format!("Card {i}"),
                "react css",
                &[],
            );
        }
        let opts = RankOptions::default();
        let c = ctx(&["retry"]);
        let embedded = |store: &Store| {
            let emb = FakeEmbedder::ok();
            rank_concepts(store, Some(&emb), &c, &opts).unwrap();
            emb.texts_embedded.get() - 1 // minus the query
        };
        assert_eq!(embedded(&store), 8, "bounded work per evaluation");
        assert_eq!(embedded(&store), 3, "next evaluation finishes the backfill");
        drop(store);

        let store = Store::open(&db).unwrap();
        assert_eq!(embedded(&store), 0, "restart must not re-embed");

        // A vector cached for older card text is stale; only that one is redone.
        store
            .save_concept_embedding("c4", "fake-embed", "hash-of-old-text", &[1.0; 10])
            .unwrap();
        assert_eq!(embedded(&store), 1, "text change invalidates one vector");
        assert!(
            store
                .concept_embedding("c4", "fake-embed", "hash-of-old-text")
                .unwrap()
                .is_none(),
            "stale vector is replaced, not kept"
        );
        assert_eq!(embedded(&store), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Runs a real watcher; `act` drives files while it runs. Returns the triggers seen.
    fn watch_while(
        name: &str,
        control: &WatchControl,
        act: impl FnOnce(&Path) + Send,
    ) -> Vec<Trigger> {
        let root = std::env::temp_dir().join(format!("learnforge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sample-project")).unwrap();
        let store = seeded_store();
        let opts = WatchOptions {
            gate: GateConfig {
                quiet: Duration::from_millis(300),
                ..Default::default()
            },
            radar: quiet_opts(),
            tick: Duration::from_millis(50),
        };
        let mut seen = vec![];
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                act(&root);
                control.stop.store(true, Ordering::Relaxed);
            });
            run_watch(&root, &store, None, &opts, control, &mut |ev| {
                seen.push(ev.trigger.clone())
            })
            .unwrap();
        });
        let _ = std::fs::remove_dir_all(&root);
        seen
    }

    #[test]
    fn paused_watcher_evaluates_nothing() {
        let control = WatchControl::default();
        control.paused.store(true, Ordering::Relaxed);
        let seen = watch_while("paused", &control, |root| {
            std::fs::write(root.join("sample-project/retry.ts"), "retry queue backoff").unwrap();
            std::thread::sleep(Duration::from_millis(1500));
        });
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn resuming_evaluates_only_the_latest_change() {
        let control = WatchControl::default();
        control.paused.store(true, Ordering::Relaxed);
        let seen = watch_while("resume", &control, |root| {
            for f in ["zz_first.ts", "mm_second.ts", "aa_latest.ts"] {
                std::fs::write(root.join("sample-project").join(f), "retry queue backoff").unwrap();
                std::thread::sleep(Duration::from_millis(400));
            }
            std::thread::sleep(Duration::from_millis(800));
            control.paused.store(false, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(800));
        });
        assert_eq!(seen.len(), 1, "no burst after a pause: {seen:?}");
        assert!(
            matches!(&seen[0], Trigger::File { path, .. } if path.ends_with("aa_latest.ts")),
            "{seen:?}"
        );
    }

    /// With `keep_alive: "0"` every request reloads the model, so a batch must
    /// be a single request.
    #[test]
    fn a_batch_is_one_http_request() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = String::new();
            let mut buf = [0u8; 4096];
            while !req.contains("\"input\"") || !req.ends_with('}') {
                let n = sock.read(&mut buf).unwrap();
                assert!(n > 0, "connection closed early: {req}");
                req.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            let body = r#"{"embeddings":[[1.0,0.0],[0.0,1.0]]}"#;
            write!(
                sock,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            req
        });
        let out = OllamaEmbedder::new(
            LocalEmbedder::new(&url, "m", GuardConfig::default()).without_guard_for_tests(),
        )
        .unwrap()
        .embed_batch(&["a".into(), "b".into()])
        .unwrap();
        assert_eq!(out.len(), 2);
        assert!(server.join().unwrap().starts_with("POST /api/embed HTTP"));
    }
}
