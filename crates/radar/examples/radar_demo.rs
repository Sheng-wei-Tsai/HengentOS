//! Observable proof for Ticket #5 (no real data touched):
//! temp projects dir + temp SQLite DB + one seeded concept, a real macOS FSEvents
//! watcher with a short quiet window, 6 rapid saves → exactly one hint, printed
//! only after the quiet window elapsed.
//!
//!     cargo run -p learnforge-radar --example radar_demo            # FTS ranking
//!     cargo run -p learnforge-radar --example radar_demo -- --ollama  # configured local model (guarded)

use chrono::Utc;
use learnforge_core::{AppConfig, RawItem, SkillDomain, SourceKind, SynthesizedConcept};
use learnforge_radar::{
    Embedder, GateConfig, OllamaEmbedder, RadarOptions, RadarOutcome, WatchControl, WatchOptions,
    log_watch_event, run_watch,
};
use learnforge_storage::Store;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_secs(3);

fn main() -> anyhow::Result<()> {
    let use_ollama = std::env::args().any(|a| a == "--ollama");
    let root = std::env::temp_dir().join(format!("learnforge-radar-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let projects = root.join("projects");
    let project = projects.join("sample-project");
    let file = project.join("src/jobs/retry_queue.ts");
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(&file, "export const jobs = [];\n")?;
    git(&project, &["init", "-q", "-b", "main"]);
    git(&project, &["add", "."]);
    git(
        &project,
        &[
            "-c",
            "user.name=radar-demo",
            "-c",
            "user.email=radar-demo@localhost",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );

    let mut store = Store::open(&root.join("demo.db"))?;
    seed_concept(&mut store)?;

    // Same model, endpoint and guard limits as the real radar.
    let cfg = AppConfig::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/learnforge.example.toml"),
    )?;
    let embedder = if use_ollama {
        Some(OllamaEmbedder::from_config(&cfg)?)
    } else {
        None
    };
    let opts = WatchOptions {
        gate: GateConfig {
            quiet: QUIET,
            ..GateConfig::default()
        },
        radar: RadarOptions {
            send_notification: false,
            ..RadarOptions::default()
        },
        tick: Duration::from_millis(200),
    };

    println!("projects dir : {}", projects.display());
    println!(
        "quiet window : {}s (production default 120s)",
        QUIET.as_secs()
    );
    println!(
        "ranking      : {}",
        if use_ollama {
            format!("ollama {} → FTS fallback", cfg.ai.ollama_embed_model)
        } else {
            "FTS (pass --ollama for embeddings)".to_string()
        }
    );

    let control = WatchControl::default();
    let started = Instant::now();
    let mut last_save = None;
    let mut hints = Vec::new();

    std::thread::scope(|s| -> anyhow::Result<()> {
        let saver = s.spawn(|| -> anyhow::Result<Instant> {
            std::thread::sleep(Duration::from_millis(800)); // let FSEvents start
            let body = [
                "export async function enqueueRetry(job) {",
                "  // exponential backoff with jitter for failed webhook jobs",
                "  const delay = Math.min(30_000, 2 ** job.attempt * 250) * Math.random();",
                "  return retryQueue.push({ ...job, runAt: Date.now() + delay });",
                "}",
            ];
            let mut at = Instant::now();
            for i in 0..6 {
                let text = body[..(i % body.len()) + 1].join("\n");
                std::fs::write(&file, format!("{text}\n"))?;
                at = Instant::now();
                println!(
                    "[save {}] t+{:>5}ms",
                    i + 1,
                    at.duration_since(started).as_millis()
                );
                std::thread::sleep(Duration::from_millis(400));
            }
            std::thread::sleep(QUIET + Duration::from_secs(3));
            control.stop.store(true, Ordering::Relaxed);
            Ok(at)
        });

        run_watch(
            &projects,
            &store,
            embedder.as_ref().map(|e| e as &dyn Embedder),
            &opts,
            &control,
            &mut |ev| {
                let at = Instant::now();
                print!("[t+{:>5}ms] ", at.duration_since(started).as_millis());
                log_watch_event(ev);
                if let RadarOutcome::Hint(m) = &ev.outcome {
                    hints.push((at, m.clone()));
                }
            },
        )?;
        last_save = Some(saver.join().expect("saver thread")?);
        Ok(())
    })?;

    let last_save = last_save.unwrap();
    println!("---");
    println!("hints emitted: {}", hints.len());
    let ok = hints.len() == 1 && hints[0].0.duration_since(last_save) >= QUIET;
    if let Some((at, m)) = hints.first() {
        println!(
            "hint '{}' arrived {}ms after the last save (quiet window {}ms), score {:.3} via {}",
            m.concept_title,
            at.duration_since(last_save).as_millis(),
            QUIET.as_millis(),
            m.raw_score,
            m.method
        );
    }
    let _ = std::fs::remove_dir_all(&root);
    if use_ollama
        && hints
            .iter()
            .any(|(_, m)| !m.method.starts_with("embedding:"))
    {
        anyhow::bail!("FAIL: --ollama was requested but ranking fell back to FTS (reason above)");
    }
    if ok {
        println!("PASS: exactly one hint, after the quiet window");
        Ok(())
    } else {
        anyhow::bail!("FAIL: expected exactly one hint after the quiet window")
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(ok, "git {args:?} failed");
}

fn seed_concept(store: &mut Store) -> anyhow::Result<()> {
    let item = RawItem {
        id: "demo-item".into(),
        source_id: "demo".into(),
        source_name: "Demo".into(),
        kind: SourceKind::YoutubeChannel,
        skill_domain: SkillDomain::SystemDesign,
        title: "Retry Queue with Exponential Backoff".into(),
        url_or_path: "https://example.com/retry".into(),
        content: "retry queue".into(),
        content_hash: "demo-hash".into(),
        duration_secs: None,
        is_private: false,
        fetched_at: Utc::now(),
    };
    let concept = SynthesizedConcept {
        slug: "retry-queue-backoff".into(),
        title: "Retry Queue with Exponential Backoff".into(),
        skill_domain: SkillDomain::SystemDesign,
        category: "system_design".into(),
        difficulty: "intermediate".into(),
        signal_score: 90,
        slop_flags: vec![],
        tldr: "Retry failed jobs from a queue with exponential backoff and jitter to avoid thundering herds.".into(),
        mental_model: "Each retry waits 2^attempt × base, randomized with jitter, capped.".into(),
        mermaid_diagram: "flowchart LR\n  Job --> Queue --> Worker".into(),
        key_takeaways: vec![],
        real_world_cases: vec![],
        project_hooks: vec![],
        highlight_start_secs: None,
        highlight_reason: None,
        tags: vec!["retry".into(), "queue".into(), "backoff".into(), "jitter".into()],
        related_topics: vec![],
        quizzes: vec![],
    };
    store.save_concept(&item, &concept, "topics/retry-queue-backoff.md", None)?;
    Ok(())
}
