//! Real local Ollama check for the configured embedding model (synthetic text only):
//!
//!     cargo test -p learnforge-radar --test ollama_live -- --ignored --nocapture
//!
//! It goes through the Resource & Thermal Guard like production does, so it fails
//! with the guard's reason while the Mac is overloaded.

use chrono::Utc;
use learnforge_core::{AppConfig, RawItem, SkillDomain, SourceKind, SynthesizedConcept};
use learnforge_radar::{OllamaEmbedder, ProjectContext, RankOptions, rank_concepts};
use learnforge_storage::Store;
use std::path::Path;

const CARDS: &[(&str, &str, &str)] = &[
    (
        "retry-backoff",
        "Retry Queue with Exponential Backoff",
        "Retry failed jobs from a queue with exponential backoff and jitter to avoid thundering herds.",
    ),
    (
        "css-grid",
        "CSS Grid Layout",
        "Two-dimensional page layout with rows, columns and named areas.",
    ),
    (
        "zh-cache",
        "快取失效策略",
        "說明何時該讓快取資料過期或主動清除，避免使用者讀到舊資料，並比較 TTL 與寫入時失效。",
    ),
    (
        "zh-typography",
        "網頁字體排印",
        "介紹行高、字距與字級比例，讓長篇文章更容易閱讀。",
    ),
];

fn seed(store: &mut Store, (slug, title, tldr): (&str, &str, &str)) {
    let item = RawItem {
        id: format!("i-{slug}"),
        source_id: "live-test".into(),
        source_name: "Live test".into(),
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
        mermaid_diagram: String::new(),
        key_takeaways: vec![],
        real_world_cases: vec![],
        project_hooks: vec![],
        highlight_start_secs: None,
        highlight_reason: None,
        tags: vec![],
        related_topics: vec![],
        quizzes: vec![],
    };
    store
        .save_concept(&item, &concept, &format!("topics/{slug}.md"), None)
        .unwrap();
}

fn context(file: &str, keywords: &[&str], snippet: &str) -> ProjectContext {
    ProjectContext {
        project_name: "demo".into(),
        file_context: file.into(),
        keywords: keywords.iter().map(|k| k.to_string()).collect(),
        snippet: snippet.into(),
    }
}

#[test]
#[ignore = "needs local Ollama with the configured embedding model and an idle Mac"]
fn related_concepts_outrank_unrelated_ones() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/learnforge.example.toml");
    let cfg = AppConfig::load(&config).unwrap();
    let embedder = OllamaEmbedder::from_config(&cfg).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    for card in CARDS {
        seed(&mut store, *card);
    }
    let everything = RankOptions {
        min_similarity: -1.0,
        ..Default::default()
    };

    let cases = [
        (
            context(
                "demo/src/jobs/retry_queue.ts",
                &["retry", "queue", "attempt", "delay"],
                "const delay = Math.min(30_000, 2 ** job.attempt * 250) * Math.random();\nretryQueue.push({ ...job, runAt: Date.now() + delay });",
            ),
            "retry-backoff",
            "css-grid",
        ),
        // English code must find the Traditional Chinese card.
        (
            context(
                "demo/src/cache/invalidate.ts",
                &["cache", "invalidate", "stale", "expire"],
                "export async function updateUser(user) {\n  await db.save(user);\n  await cache.del(`user:${user.id}`); // invalidate stale entry\n  await cache.set(key, user, { ttl: 60 });\n}",
            ),
            "zh-cache",
            "zh-typography",
        ),
    ];
    for (ctx, related, unrelated) in cases {
        let report = rank_concepts(&store, Some(&embedder), &ctx, &everything).unwrap();
        assert_eq!(
            report.fallback_reason, None,
            "real embeddings did not run, so ranking was not tested"
        );
        println!(
            "{} (hint threshold {:.2})",
            ctx.file_context,
            RankOptions::default().min_similarity
        );
        for r in &report.ranked {
            println!("  {:.3} {}", r.raw_score, r.concept.slug);
        }
        let score = |slug: &str| {
            report
                .ranked
                .iter()
                .find(|r| r.concept.slug == slug)
                .unwrap_or_else(|| panic!("{slug} was not ranked"))
                .raw_score
        };
        assert!(
            score(related) > score(unrelated),
            "{related} must outrank {unrelated}"
        );
    }
}
