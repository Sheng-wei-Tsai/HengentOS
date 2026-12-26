//! Ranking: which learned concept (if any) is relevant to a local project context.
//!
//! Primary: cosine similarity between local Ollama embeddings of the project
//! context and of each concept (concept vectors cached in SQLite per concept + model).
//! Fallback (Ollama down, model missing, guard blocked): SQLite FTS5 recall plus a
//! real lexical-overlap score. Both paths apply the "ignore" down-weighting.

use crate::context::{ProjectContext, tokenize};
use anyhow::Result;
use learnforge_storage::{IgnoredHintTopic, RadarConcept, Store};
use std::collections::HashSet;

/// A local embedding backend. Implementations must never leave this Mac.
pub trait Embedder {
    /// Model id used as the SQLite cache key (e.g. `bge-m3`).
    fn model_id(&self) -> &str;
    /// Embeds all texts or fails as a whole (guard block / Ollama down).
    fn embed_batch(&self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RankOptions {
    /// Minimum (ignore-weighted) cosine similarity to surface a hint.
    pub min_similarity: f64,
    /// Minimum (ignore-weighted) lexical overlap for the FTS fallback.
    pub min_lexical: f64,
    /// Concepts embedded per evaluation when the cache is cold (keeps Ollama work small).
    pub max_uncached_per_eval: usize,
    /// Upper bound of concepts considered per evaluation.
    pub max_candidates: usize,
}

impl Default for RankOptions {
    fn default() -> Self {
        Self {
            min_similarity: 0.55,
            min_lexical: 0.2,
            max_uncached_per_eval: 8,
            max_candidates: 400,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub concept: RadarConcept,
    /// Raw similarity (cosine or lexical overlap) — stored in `project_hints.similarity_score`.
    pub raw_score: f64,
    /// Down-weighting from ignored hints on the same domain/tags (1.0 = none).
    pub weight: f64,
    /// `raw_score * weight`; compared against the threshold and used for ordering.
    pub score: f64,
    /// `embedding:<model>` or `fts`.
    pub method: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankReport {
    pub ranked: Vec<Ranked>,
    pub method: String,
    /// Why embeddings were not used (None when they were).
    pub fallback_reason: Option<String>,
}

pub fn cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut na, mut nb) = (0f64, 0f64, 0f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (*x as f64, *y as f64);
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return None;
    }
    Some(dot / (na.sqrt() * nb.sqrt()))
}

/// Each ignored hint lowers future scores of concepts that share its topic:
/// ×0.8 when it shares a tag (or is the same concept), ×0.92 when it only shares
/// the skill domain. Floors at 0.25 so a topic is never silenced forever.
pub fn ignore_weight(concept: &RadarConcept, ignored: &[IgnoredHintTopic]) -> f64 {
    let tags: HashSet<String> = concept
        .tags
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut w = 1.0f64;
    for ig in ignored {
        let shares_tag = ig.concept_slug == concept.slug
            || ig
                .tags
                .iter()
                .any(|t| tags.contains(&t.to_ascii_lowercase()));
        if shares_tag {
            w *= 0.8;
        } else if ig.skill_domain.eq_ignore_ascii_case(&concept.skill_domain) {
            w *= 0.92;
        }
    }
    w.max(0.25)
}

/// Text embedded for a concept (only learned-card text; no project code).
pub fn concept_embed_text(c: &RadarConcept) -> String {
    let text = format!(
        "{}\n{}\n{}\n{}",
        c.title,
        c.tags.join(", "),
        c.tldr,
        c.mental_model
    );
    text.chars().take(2000).collect()
}

/// Stable 64-bit FNV-1a hex digest (cache invalidation key for concept text).
pub fn text_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Ranks learned concepts against `ctx`, best first, already thresholded.
pub fn rank_concepts(
    store: &Store,
    embedder: Option<&dyn Embedder>,
    ctx: &ProjectContext,
    opts: &RankOptions,
) -> Result<RankReport> {
    let concepts = store.radar_concepts(opts.max_candidates)?;
    if concepts.is_empty() {
        return Ok(RankReport {
            ranked: vec![],
            method: "none".into(),
            fallback_reason: Some("no learned concepts yet".into()),
        });
    }
    let ignored = store.ignored_hint_topics(200)?;

    let fallback_reason = match embedder {
        None => "embeddings disabled".to_string(),
        Some(emb) => match rank_by_embeddings(store, emb, ctx, &concepts, &ignored, opts) {
            Ok(ranked) => {
                return Ok(RankReport {
                    ranked,
                    method: format!("embedding:{}", emb.model_id()),
                    fallback_reason: None,
                });
            }
            Err(reason) => reason,
        },
    };

    Ok(RankReport {
        ranked: rank_by_fts(store, ctx, &concepts, &ignored, opts)?,
        method: "fts".into(),
        fallback_reason: Some(fallback_reason),
    })
}

fn rank_by_embeddings(
    store: &Store,
    emb: &dyn Embedder,
    ctx: &ProjectContext,
    concepts: &[RadarConcept],
    ignored: &[IgnoredHintTopic],
    opts: &RankOptions,
) -> std::result::Result<Vec<Ranked>, String> {
    let model = emb.model_id().to_string();
    let mut vectors: Vec<Option<Vec<f32>>> = Vec::with_capacity(concepts.len());
    let mut to_embed: Vec<(usize, String, String)> = Vec::new();
    for (i, c) in concepts.iter().enumerate() {
        let text = concept_embed_text(c);
        let hash = text_hash(&text);
        let cached = store
            .concept_embedding(&c.slug, &model, &hash)
            .map_err(|e| e.to_string())?;
        if cached.is_none() && to_embed.len() < opts.max_uncached_per_eval {
            to_embed.push((i, text, hash));
        }
        vectors.push(cached);
    }

    let mut batch = Vec::with_capacity(1 + to_embed.len());
    batch.push(ctx.embed_text());
    batch.extend(to_embed.iter().map(|(_, t, _)| t.clone()));
    let mut out = emb.embed_batch(&batch)?;
    if out.len() != batch.len() {
        return Err(format!(
            "embedder returned {} vectors for {} inputs",
            out.len(),
            batch.len()
        ));
    }
    let query = out.remove(0);
    for ((i, _, hash), v) in to_embed.iter().zip(out) {
        // Cache failures are non-fatal; we still rank with the fresh vector.
        let _ = store.save_concept_embedding(&concepts[*i].slug, &model, hash, &v);
        vectors[*i] = Some(v);
    }

    let mut ranked = Vec::new();
    for (c, v) in concepts.iter().zip(vectors) {
        let Some(v) = v else { continue };
        let Some(sim) = cosine(&query, &v) else {
            continue;
        };
        let weight = ignore_weight(c, ignored);
        let score = sim * weight;
        if score >= opts.min_similarity {
            ranked.push(Ranked {
                concept: c.clone(),
                raw_score: sim,
                weight,
                score,
                method: format!("embedding:{model}"),
            });
        }
    }
    sort_ranked(&mut ranked);
    Ok(ranked)
}

fn rank_by_fts(
    store: &Store,
    ctx: &ProjectContext,
    concepts: &[RadarConcept],
    ignored: &[IgnoredHintTopic],
    opts: &RankOptions,
) -> Result<Vec<Ranked>> {
    if ctx.keywords.is_empty() {
        return Ok(vec![]);
    }
    let hits = store.search_concepts(&ctx.keywords.join(" "), 8)?;
    let mut ranked = Vec::new();
    for hit in hits {
        let Some(c) = concepts.iter().find(|c| c.slug == hit.slug) else {
            continue;
        };
        let raw = lexical_overlap(&ctx.keywords, c);
        let weight = ignore_weight(c, ignored);
        let score = raw * weight;
        if raw > 0.0 && score >= opts.min_lexical {
            ranked.push(Ranked {
                concept: c.clone(),
                raw_score: raw,
                weight,
                score,
                method: "fts".into(),
            });
        }
    }
    sort_ranked(&mut ranked);
    Ok(ranked)
}

/// Share of project keywords (by prefix stem) found in the concept card text, in [0, 1].
pub fn lexical_overlap(keywords: &[String], c: &RadarConcept) -> f64 {
    if keywords.is_empty() {
        return 0.0;
    }
    let concept_tokens: HashSet<String> = tokenize(&format!(
        "{} {} {} {}",
        c.title,
        c.tags.join(" "),
        c.tldr,
        c.mental_model
    ))
    .into_iter()
    .map(|t| stem(&t))
    .collect();
    let hits = keywords
        .iter()
        .filter(|k| concept_tokens.contains(&stem(k)))
        .count();
    hits as f64 / keywords.len() as f64
}

fn stem(t: &str) -> String {
    let t = t.to_ascii_lowercase();
    let t = t.strip_suffix('s').filter(|s| s.len() >= 4).unwrap_or(&t);
    t.chars().take(6).collect()
}

fn sort_ranked(v: &mut [Ranked]) {
    v.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.concept.slug.cmp(&b.concept.slug))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn concept(slug: &str, domain: &str, tags: &[&str]) -> RadarConcept {
        RadarConcept {
            slug: slug.into(),
            title: slug.into(),
            skill_domain: domain.into(),
            tldr: String::new(),
            mental_model: String::new(),
            wiki_path: format!("topics/{slug}.md"),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn ignored(slug: &str, domain: &str, tags: &[&str]) -> IgnoredHintTopic {
        IgnoredHintTopic {
            concept_slug: slug.into(),
            skill_domain: domain.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn cosine_handles_edge_cases() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]).unwrap() - 1.0).abs() < 1e-9);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).unwrap().abs() < 1e-9);
        assert!(cosine(&[1.0], &[1.0, 2.0]).is_none());
        assert!(cosine(&[0.0, 0.0], &[1.0, 2.0]).is_none());
    }

    #[test]
    fn each_ignore_on_topic_lowers_weight_and_floors() {
        let c = concept("retry-queue", "system_design", &["retry", "queue"]);
        assert_eq!(ignore_weight(&c, &[]), 1.0);
        let one_tag = ignore_weight(&c, &[ignored("other", "ai_workflow", &["Queue"])]);
        assert!((one_tag - 0.8).abs() < 1e-9);
        let domain_only = ignore_weight(&c, &[ignored("x", "system_design", &["cache"])]);
        assert!((domain_only - 0.92).abs() < 1e-9);
        let unrelated = ignore_weight(&c, &[ignored("x", "frontend_craft", &["css"])]);
        assert_eq!(unrelated, 1.0);
        let two = ignore_weight(
            &c,
            &[
                ignored("retry-queue", "system_design", &[]),
                ignored("y", "system_design", &["retry"]),
            ],
        );
        assert!((two - 0.64).abs() < 1e-9);
        let many: Vec<_> = (0..20).map(|_| ignored("retry-queue", "x", &[])).collect();
        assert_eq!(ignore_weight(&c, &many), 0.25);
    }

    #[test]
    fn text_hash_is_stable_and_sensitive() {
        assert_eq!(text_hash("abc"), text_hash("abc"));
        assert_ne!(text_hash("abc"), text_hash("abd"));
    }
}
