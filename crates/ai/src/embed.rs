//! Local-only Ollama embeddings for the Phase 3 Project Radar.
//!
//! Private project snippets are embedded strictly on this Mac:
//! - the endpoint must be a loopback URL (never a cloud API),
//! - every batch is gated by the Resource & Thermal Guard as a *private* task
//!   (private work never falls back to the cloud; it is skipped instead),
//! - every request passes `keep_alive: "0"` so model memory returns to macOS.

use learnforge_core::{AppConfig, GuardConfig, GuardDecision};
use learnforge_guard::{capture_snapshot, evaluate_local_guard};
use reqwest::Client;
use serde_json::{Value, json};
use std::fmt;
use std::time::Duration;

/// Why a local embedding batch did not run. Callers fall back to FTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbedError {
    /// The guard refused local inference right now (RAM, CPU, thermal, battery...).
    GuardBlocked(String),
    /// Ollama is down, the model is missing, or the response was malformed.
    Unavailable(String),
    /// Configuration would send private text off this Mac.
    NotLocal(String),
}

impl fmt::Display for EmbedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EmbedError::GuardBlocked(r) => write!(f, "guard blocked local embeddings: {r}"),
            EmbedError::Unavailable(r) => write!(f, "ollama embeddings unavailable: {r}"),
            EmbedError::NotLocal(r) => write!(f, "refusing non-local embeddings endpoint: {r}"),
        }
    }
}

impl std::error::Error for EmbedError {}

/// Guarded client for Ollama `/api/embed`.
#[derive(Clone)]
pub struct LocalEmbedder {
    client: Client,
    base_url: String,
    model: String,
    guard: GuardConfig,
    skip_guard: bool,
}

impl LocalEmbedder {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self::new(
            &cfg.ai.ollama_url,
            &cfg.ai.ollama_embed_model,
            cfg.guard.clone(),
        )
    }

    pub fn new(base_url: &str, model: &str, guard: GuardConfig) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(2))
            .build()
            .expect("failed to build reqwest client");
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            guard,
            skip_guard: false,
        }
    }

    /// Test hook: bypass the live system guard (unit tests must not depend on
    /// the machine's current RAM/CPU state).
    pub fn without_guard_for_tests(mut self) -> Self {
        self.skip_guard = true;
        self
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Runs the guard once for a private local task.
    pub fn preflight(&self) -> Result<(), EmbedError> {
        if !is_loopback_url(&self.base_url) {
            return Err(EmbedError::NotLocal(self.base_url.clone()));
        }
        if self.skip_guard {
            return Ok(());
        }
        let snap = capture_snapshot();
        match evaluate_local_guard(&snap, &self.guard, true) {
            GuardDecision::AllowLocal => Ok(()),
            GuardDecision::FallbackCloud { reason } | GuardDecision::Defer { reason } => {
                Err(EmbedError::GuardBlocked(reason))
            }
        }
    }

    /// Embeds `texts` locally after a single guard check. All-or-nothing.
    pub async fn embed_batch_private(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.preflight()?;
        let resp = self
            .client
            .post(format!("{}/api/embed", self.base_url))
            .json(&embed_request_body(&self.model, texts))
            .send()
            .await
            .map_err(|e| EmbedError::Unavailable(e.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(EmbedError::Unavailable(format!("HTTP {status}: {body}")));
        }
        let payload: Value = resp
            .json()
            .await
            .map_err(|e| EmbedError::Unavailable(e.to_string()))?;
        parse_embed_response(&payload, texts.len())
    }
}

/// Request body for Ollama `/api/embed`. All texts go in one request because
/// `keep_alive: "0"` unloads the model after every request.
pub fn embed_request_body(model: &str, texts: &[String]) -> Value {
    json!({
        "model": model,
        "input": texts,
        "keep_alive": "0"
    })
}

/// Parses exactly `expected` non-empty numeric vectors.
pub fn parse_embed_response(payload: &Value, expected: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
    let rows = payload["embeddings"]
        .as_array()
        .ok_or_else(|| EmbedError::Unavailable("missing `embeddings` array".into()))?;
    if rows.len() != expected {
        return Err(EmbedError::Unavailable(format!(
            "got {} embeddings for {expected} inputs",
            rows.len()
        )));
    }
    rows.iter()
        .map(|row| {
            row.as_array()
                .filter(|a| !a.is_empty())
                .and_then(|a| a.iter().map(|v| v.as_f64().map(|f| f as f32)).collect())
                .ok_or_else(|| EmbedError::Unavailable("empty or non-numeric embedding".into()))
        })
        .collect()
}

/// True only for http(s) URLs whose host is loopback (`localhost`, `127.x`, `::1`).
pub fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_body_batches_inputs_and_always_unloads_model() {
        let texts = vec!["retry queue".to_string(), "重試佇列".to_string()];
        let body = embed_request_body("m", &texts);
        assert_eq!(body["keep_alive"], "0");
        assert_eq!(body["model"], "m");
        assert_eq!(body["input"], json!(["retry queue", "重試佇列"]));
    }

    #[test]
    fn parses_embeddings_and_rejects_garbage() {
        let ok = parse_embed_response(&json!({"embeddings": [[0.1, -0.2], [0.3, 0.4]]}), 2);
        assert_eq!(ok.unwrap(), vec![vec![0.1, -0.2], vec![0.3, 0.4]]);
        for bad in [
            json!({"error": "model not found"}),
            json!({"embeddings": [[0.1, 0.2]]}), // fewer vectors than inputs
            json!({"embeddings": [[0.1], []]}),
            json!({"embeddings": [[0.1], ["x"]]}),
        ] {
            assert!(parse_embed_response(&bad, 2).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_loopback_endpoints_are_allowed() {
        assert!(is_loopback_url("http://127.0.0.1:11434"));
        assert!(is_loopback_url("http://localhost:11434/"));
        assert!(is_loopback_url("http://[::1]:11434"));
        assert!(!is_loopback_url(
            "https://generativelanguage.googleapis.com"
        ));
        assert!(!is_loopback_url("http://10.0.0.5:11434"));
        assert!(!is_loopback_url("not a url"));

        let remote =
            LocalEmbedder::new("http://example.com:11434", "bge-m3", GuardConfig::default());
        assert!(matches!(remote.preflight(), Err(EmbedError::NotLocal(_))));
    }
}
