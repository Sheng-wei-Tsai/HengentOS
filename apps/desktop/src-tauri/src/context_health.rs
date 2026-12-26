//! Read-only context-window health for Mission Control.
//!
//! Reads `~/.local/share/context-guard/half.json` written by a separate watcher.
//! This module never writes, never watches, and never calls the network.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const HALF_REL: &str = ".local/share/context-guard/half.json";
const MAX_BYTES: u64 = 256_000;
const MAX_SESSIONS: usize = 32;
const MAX_PROJECT: usize = 60;
const MAX_PATH: usize = 240;
const STALE_SECS: i64 = 15 * 60;
const FUTURE_SLACK_SECS: i64 = 120;
const THRESHOLD: f64 = 50.0;
const TOKEN_PREFIXES: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "figd_",
    "AIza",
    "AKIA",
    "xoxb-",
    "xoxp-",
    "glpat-",
];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContextHealth {
    pub state: &'static str,
    pub updated_at: Option<String>,
    pub sessions: Vec<SessionView>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SessionView {
    pub project: String,
    pub worktree: String,
    pub used: u64,
    pub capacity: u64,
    pub percent: f64,
    pub over_threshold: bool,
    pub status: String,
    pub new_worktree: Option<String>,
    pub updated_at: String,
    pub suggest_close: bool,
}

#[derive(Debug, Deserialize)]
struct HalfFile {
    version: u32,
    updated_at: String,
    sessions: Vec<RawSession>,
}

#[derive(Debug, Deserialize)]
struct RawSession {
    project: String,
    worktree: String,
    used: serde_json::Number,
    capacity: serde_json::Number,
    percent: serde_json::Number,
    status: String,
    new_worktree: Option<String>,
    updated_at: String,
}

pub fn half_path(home: &Path) -> PathBuf {
    home.join(HALF_REL)
}

pub fn load(path: &Path, now: DateTime<Utc>) -> ContextHealth {
    match read_file(path) {
        ReadOutcome::Missing => empty(),
        ReadOutcome::Invalid => invalid(),
        ReadOutcome::Bytes(bytes) => parse(&bytes, now),
    }
}

enum ReadOutcome {
    Missing,
    Invalid,
    Bytes(Vec<u8>),
}

fn empty() -> ContextHealth {
    ContextHealth {
        state: "empty",
        updated_at: None,
        sessions: Vec::new(),
    }
}

fn invalid() -> ContextHealth {
    ContextHealth {
        state: "invalid",
        updated_at: None,
        sessions: Vec::new(),
    }
}

fn read_file(path: &Path) -> ReadOutcome {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
        Err(_) => return ReadOutcome::Invalid,
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_BYTES {
        return ReadOutcome::Invalid;
    }
    match fs::read(path) {
        Ok(bytes) if (bytes.len() as u64) <= MAX_BYTES => ReadOutcome::Bytes(bytes),
        _ => ReadOutcome::Invalid,
    }
}

fn parse(bytes: &[u8], now: DateTime<Utc>) -> ContextHealth {
    let Ok(file) = serde_json::from_slice::<HalfFile>(bytes) else {
        return invalid();
    };
    if file.version != 1 || file.sessions.len() > MAX_SESSIONS {
        return invalid();
    }
    let Some(file_at) = parse_time(&file.updated_at) else {
        return invalid();
    };
    if file_at > now + chrono::Duration::seconds(FUTURE_SLACK_SECS) {
        return invalid();
    }

    let mut sessions = Vec::with_capacity(file.sessions.len());
    for raw in file.sessions {
        let Some(session) = sanitize_session(raw, now) else {
            return invalid();
        };
        sessions.push(session);
    }

    let stale = now.signed_duration_since(file_at).num_seconds() > STALE_SECS;
    if stale {
        for session in &mut sessions {
            session.suggest_close = false;
        }
    }

    ContextHealth {
        state: if stale {
            "stale"
        } else if sessions.is_empty() {
            "empty"
        } else {
            "ok"
        },
        updated_at: Some(file.updated_at),
        sessions,
    }
}

fn sanitize_session(raw: RawSession, now: DateTime<Utc>) -> Option<SessionView> {
    let project = safe_project(&raw.project)?;
    let worktree = safe_path(&raw.worktree)?;
    let used = as_u64(&raw.used)?;
    let capacity = as_u64(&raw.capacity)?;
    if capacity == 0 {
        return None;
    }
    let file_percent = raw.percent.as_f64()?;
    if !file_percent.is_finite() || file_percent < 0.0 {
        return None;
    }
    let percent = ((used as f64) / (capacity as f64)) * 100.0;
    if !percent.is_finite() {
        return None;
    }
    let status = match raw.status.as_str() {
        "monitoring" | "ready" | "pending" | "blocked" => raw.status,
        _ => return None,
    };
    let measured = parse_time(&raw.updated_at)?;
    if measured > now + chrono::Duration::seconds(FUTURE_SLACK_SECS) {
        return None;
    }
    let new_worktree = match raw.new_worktree {
        None => None,
        Some(path) if path.trim().is_empty() => None,
        Some(path) => Some(safe_path(&path)?),
    };
    let over_threshold = percent >= THRESHOLD;
    let suggest_close = status == "ready"
        && over_threshold
        && now.signed_duration_since(measured).num_seconds() <= STALE_SECS
        && new_worktree.as_ref().is_some_and(|next| next != &worktree);
    Some(SessionView {
        project,
        worktree,
        used,
        capacity,
        percent,
        over_threshold,
        status,
        new_worktree,
        updated_at: raw.updated_at,
        suggest_close,
    })
}

fn as_u64(number: &serde_json::Number) -> Option<u64> {
    if let Some(value) = number.as_u64() {
        return Some(value);
    }
    let float = number.as_f64()?;
    if float.is_finite() && float >= 0.0 && float.fract() == 0.0 && float <= u64::MAX as f64 {
        Some(float as u64)
    } else {
        None
    }
}

fn parse_time(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|stamp| stamp.with_timezone(&Utc))
}

fn safe_project(raw: &str) -> Option<String> {
    let label = raw.trim();
    let refused = label.is_empty()
        || label.chars().count() > MAX_PROJECT
        || label
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '@'))
        || holds_secret(label);
    (!refused).then(|| label.to_string())
}

fn safe_path(raw: &str) -> Option<String> {
    let path = raw.trim();
    let refused = path.is_empty()
        || path.chars().count() > MAX_PATH
        || path.chars().any(char::is_control)
        || path.contains('@')
        || holds_secret(path);
    (!refused).then(|| path.to_string())
}

fn holds_secret(text: &str) -> bool {
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY") {
        return true;
    }
    TOKEN_PREFIXES.iter().any(|prefix| {
        text.match_indices(prefix).any(|(at, _)| {
            let before_ok = !text[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            let key_len = text[at..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .count();
            before_ok && key_len >= 20
        })
    })
}

#[tauri::command]
pub async fn get_context_health(window: tauri::WebviewWindow) -> Result<ContextHealth, String> {
    if window.label() != "main" {
        return Err("not_visible".into());
    }
    let home = std::env::var_os("HOME").ok_or_else(|| "unreadable".to_string())?;
    tauri::async_runtime::spawn_blocking(move || load(&half_path(Path::new(&home)), Utc::now()))
        .await
        .map_err(|_| "unreadable".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-25T04:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn temp_dir() -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("context-health-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_half(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("half.json");
        fs::write(&path, body).unwrap();
        path
    }

    fn valid_body(updated_at: &str, status: &str, used: u64, new_worktree: &str) -> String {
        format!(
            r#"{{
              "version": 1,
              "updated_at": "{updated_at}",
              "sessions": [{{
                "project": "learnforge",
                "worktree": "/tmp/old-window",
                "used": {used},
                "capacity": 200000,
                "percent": 1,
                "status": "{status}",
                "new_worktree": {new_worktree},
                "updated_at": "{updated_at}",
                "log": "raw watcher output must never leak",
                "api_key": "sk-test-only-fixture-x"
              }}]
            }}"#
        )
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = temp_dir();
        let health = load(&dir.join("half.json"), now());
        assert_eq!(health.state, "empty");
        assert!(health.sessions.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn valid_ready_session_suggests_close_after_handoff() {
        let dir = temp_dir();
        let path = write_half(
            &dir,
            &valid_body(
                "2026-12-25T03:55:00Z",
                "ready",
                120000,
                r#""/tmp/new-window""#,
            ),
        );
        let health = load(&path, now());
        assert_eq!(health.state, "ok");
        assert_eq!(health.sessions.len(), 1);
        let session = &health.sessions[0];
        assert_eq!(session.project, "learnforge");
        assert_eq!(session.worktree, "/tmp/old-window");
        assert_eq!(session.used, 120000);
        assert_eq!(session.capacity, 200000);
        assert!((session.percent - 60.0).abs() < f64::EPSILON);
        assert!(session.over_threshold);
        assert_eq!(session.status, "ready");
        assert_eq!(session.new_worktree.as_deref(), Some("/tmp/new-window"));
        assert!(session.suggest_close);
        let encoded = serde_json::to_string(&health).unwrap();
        assert!(!encoded.contains("raw watcher"));
        assert!(!encoded.contains("sk-test-only-fixture-x"));
        assert!(!encoded.contains("api_key"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_ready_with_new_worktree_suggests_close() {
        let dir = temp_dir();
        for status in ["monitoring", "pending", "blocked"] {
            let path = write_half(
                &dir,
                &valid_body(
                    "2026-12-25T03:55:00Z",
                    status,
                    80000,
                    r#""/tmp/new-window""#,
                ),
            );
            let health = load(&path, now());
            assert_eq!(health.state, "ok", "{status}");
            assert!(!health.sessions[0].suggest_close, "{status}");
            assert!(!health.sessions[0].over_threshold, "{status}");
        }
        let path = write_half(
            &dir,
            &valid_body("2026-12-25T03:55:00Z", "ready", 80000, "null"),
        );
        let health = load(&path, now());
        assert!(!health.sessions[0].suggest_close);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fresh_snapshot_cannot_authorise_stale_or_unsafe_handoffs() {
        for (stamp, used, dest) in [
            ("2026-12-25T03:30:00Z", 120000, "/tmp/new"),
            ("2026-12-25T03:55:00Z", 120000, "/tmp/old-window"),
            ("2026-12-25T03:55:00Z", 99999, "/tmp/new"),
        ] {
            let mut body: serde_json::Value = serde_json::from_str(&valid_body(
                "2026-12-25T03:55:00Z",
                "ready",
                used,
                &format!(r#""{dest}""#),
            ))
            .unwrap();
            body["sessions"][0]["updated_at"] = stamp.into();
            assert!(!parse(body.to_string().as_bytes(), now()).sessions[0].suggest_close);
        }
    }

    #[test]
    fn stale_file_keeps_numbers_but_never_suggests_close() {
        let dir = temp_dir();
        let path = write_half(
            &dir,
            &valid_body(
                "2026-12-25T03:00:00Z",
                "ready",
                120000,
                r#""/tmp/new-window""#,
            ),
        );
        let health = load(&path, now());
        assert_eq!(health.state, "stale");
        assert_eq!(health.sessions[0].used, 120000);
        assert!(!health.sessions[0].suggest_close);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_json_version_status_and_secrets_are_rejected() {
        let dir = temp_dir();
        let cases = [
            "not json",
            r#"{"version":2,"updated_at":"2026-12-25T03:55:00Z","sessions":[]}"#,
            r#"{"version":1,"updated_at":"yesterday","sessions":[]}"#,
            &valid_body("2026-12-25T03:55:00Z", "closed", 10, "null"),
            r#"{
              "version": 1,
              "updated_at": "2026-12-25T03:55:00Z",
              "sessions": [{
                "project": "sk-test-only-fixture-x",
                "worktree": "/tmp/old-window",
                "used": 10,
                "capacity": 100,
                "percent": 10,
                "status": "monitoring",
                "new_worktree": null,
                "updated_at": "2026-12-25T03:55:00Z"
              }]
            }"#,
        ];
        for body in cases {
            let path = write_half(&dir, body);
            let health = load(&path, now());
            assert_eq!(health.state, "invalid", "{body}");
            assert!(health.sessions.is_empty(), "{body}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_sessions_are_empty_not_healthy() {
        let dir = temp_dir();
        let path = write_half(
            &dir,
            r#"{"version":1,"updated_at":"2026-12-25T03:55:00Z","sessions":[]}"#,
        );
        let health = load(&path, now());
        assert_eq!(health.state, "empty");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn symlink_and_oversize_are_invalid() {
        let dir = temp_dir();
        let target = write_half(
            &dir,
            &valid_body("2026-12-25T03:55:00Z", "monitoring", 10, "null"),
        );
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(load(&link, now()).state, "invalid");

        let huge = dir.join("huge.json");
        fs::write(&huge, vec![b'x'; (MAX_BYTES as usize) + 1]).unwrap();
        assert_eq!(load(&huge, now()).state, "invalid");
        let _ = fs::remove_dir_all(dir);
    }
}
