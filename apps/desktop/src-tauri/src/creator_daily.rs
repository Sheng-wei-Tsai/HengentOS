//! Read-only local Creator & Career daily snapshot for Command Center.
//!
//! Reads the fixed contract file:
//! `~/Library/Application Support/HengentOS/CreatorDaily/today.json`
//!
//! Security & privacy guarantees:
//! - Explicit per-call opt-in (`opt_in: true`) required before touching disk.
//! - Fixed relative path under `$HOME`; never accepts caller-supplied paths.
//! - Rejects symlinks on the target file and relative parent directories (`O_NOFOLLOW` + `symlink_metadata`).
//! - Rejects oversized (> 256 KiB), malformed, duplicate event IDs, events outside snapshot Brisbane date,
//!   future-dated, or secret-bearing payloads.
//! - Never treats an unavailable source as a confirmed zero.
//! - Never writes files, never modifies settings, never performs network or AI calls.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

const RELATIVE_SEGMENTS: &[&str] = &[
    "Library",
    "Application Support",
    "HengentOS",
    "CreatorDaily",
    "today.json",
];
const MAX_BYTES: u64 = 256 * 1024;
const MAX_EVENTS: usize = 200;
const MAX_SOURCES: usize = 32;
const MAX_ID_CHARS: usize = 120;
const MAX_PLATFORM_CHARS: usize = 60;
const MAX_TITLE_CHARS: usize = 240;
const MAX_URL_CHARS: usize = 500;
const MAX_SOURCE_NAME_CHARS: usize = 80;
const MAX_SOURCE_DETAIL_CHARS: usize = 240;
const FUTURE_SLACK_SECS: i64 = 300;
/// Australia/Brisbane is fixed UTC+10:00 year-round (no DST).
const BRISBANE_OFFSET_SECS: i32 = 10 * 3600;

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DailyFreshness {
    Current,
    Stale,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LoadReason {
    Ok,
    StaleDate,
    NotOptedIn,
    Missing,
    SymlinkRejected,
    Oversized,
    Malformed,
    AllSourcesUnavailable,
    SourcesIncomplete,
    NoSources,
    Unreadable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Post,
    ConnectionRequest,
    Connection,
    Interview,
    Github,
    InvitationReceived,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceStatus {
    Current,
    Partial,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CreatorEvent {
    pub id: String,
    pub kind: EventKind,
    pub platform: String,
    pub title: String,
    pub url: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CreatorSource {
    pub name: String,
    pub status: SourceStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CreatorDailyView {
    pub freshness: DailyFreshness,
    pub reason: LoadReason,
    pub brisbane_today: String,
    pub date: Option<String>,
    pub generated_at: Option<String>,
    pub stale_days: Option<i64>,
    pub zero_confirmed: bool,
    pub events: Vec<CreatorEvent>,
    pub sources: Vec<CreatorSource>,
}

#[derive(Debug, Deserialize)]
struct RawCreatorDailyFile {
    version: serde_json::Value,
    date: String,
    generated_at: String,
    events: Vec<RawEvent>,
    sources: Vec<RawSource>,
}

#[derive(Debug, Deserialize)]
struct RawEvent {
    id: String,
    kind: String,
    platform: String,
    title: String,
    url: String,
    at: String,
}

#[derive(Debug, Deserialize)]
struct RawSource {
    name: String,
    status: String,
    detail: String,
}

enum ReadOutcome {
    Bytes(Vec<u8>),
    Missing,
    SymlinkRejected,
    Oversized,
    Malformed,
    Unreadable,
}

fn brisbane_offset() -> FixedOffset {
    FixedOffset::east_opt(BRISBANE_OFFSET_SECS).expect("UTC+10 is a valid fixed offset")
}

pub fn brisbane_date(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&brisbane_offset()).date_naive()
}

fn unknown_view(now: DateTime<Utc>, reason: LoadReason) -> CreatorDailyView {
    CreatorDailyView {
        freshness: DailyFreshness::Unknown,
        reason,
        brisbane_today: brisbane_date(now).format("%Y-%m-%d").to_string(),
        date: None,
        generated_at: None,
        stale_days: None,
        zero_confirmed: false,
        events: Vec::new(),
        sources: Vec::new(),
    }
}

pub fn load_for_home(home: &Path, now: DateTime<Utc>, opt_in: bool) -> CreatorDailyView {
    if !opt_in {
        return unknown_view(now, LoadReason::NotOptedIn);
    }
    match read_fixed_file(home) {
        ReadOutcome::Bytes(bytes) => parse_payload(&bytes, now),
        ReadOutcome::Missing => unknown_view(now, LoadReason::Missing),
        ReadOutcome::SymlinkRejected => unknown_view(now, LoadReason::SymlinkRejected),
        ReadOutcome::Oversized => unknown_view(now, LoadReason::Oversized),
        ReadOutcome::Malformed => unknown_view(now, LoadReason::Malformed),
        ReadOutcome::Unreadable => unknown_view(now, LoadReason::Unreadable),
    }
}

fn read_fixed_file(home: &Path) -> ReadOutcome {
    let mut current = PathBuf::from(home);
    let last_idx = RELATIVE_SEGMENTS.len() - 1;

    for (idx, segment) in RELATIVE_SEGMENTS.iter().enumerate() {
        current.push(segment);
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
            Err(_) => return ReadOutcome::Unreadable,
        };
        if meta.file_type().is_symlink() {
            return ReadOutcome::SymlinkRejected;
        }
        if idx < last_idx {
            if !meta.is_dir() {
                return ReadOutcome::Malformed;
            }
        } else {
            if !meta.is_file() {
                return ReadOutcome::Malformed;
            }
            if meta.len() > MAX_BYTES {
                return ReadOutcome::Oversized;
            }
        }
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        options.custom_flags(libc::O_NOFOLLOW);
    }

    let file = match options.open(&current) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
        #[cfg(unix)]
        Err(err) if err.raw_os_error() == Some(libc::ELOOP) => {
            return ReadOutcome::SymlinkRejected;
        }
        Err(_) => return ReadOutcome::Unreadable,
    };

    let Ok(meta) = file.metadata() else {
        return ReadOutcome::Unreadable;
    };
    if !meta.is_file() {
        return ReadOutcome::Malformed;
    }
    if meta.len() > MAX_BYTES {
        return ReadOutcome::Oversized;
    }

    let mut bytes = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() {
        return ReadOutcome::Unreadable;
    }
    if (bytes.len() as u64) > MAX_BYTES {
        return ReadOutcome::Oversized;
    }
    ReadOutcome::Bytes(bytes)
}

fn parse_payload(bytes: &[u8], now: DateTime<Utc>) -> CreatorDailyView {
    let Ok(raw) = serde_json::from_slice::<RawCreatorDailyFile>(bytes) else {
        return unknown_view(now, LoadReason::Malformed);
    };

    if raw.version.as_u64() != Some(1) {
        return unknown_view(now, LoadReason::Malformed);
    }
    if raw.events.len() > MAX_EVENTS || raw.sources.len() > MAX_SOURCES {
        return unknown_view(now, LoadReason::Malformed);
    }

    let Some(file_date) = parse_strict_date(&raw.date) else {
        return unknown_view(now, LoadReason::Malformed);
    };
    let Some(generated_at) = parse_iso_timestamp(&raw.generated_at) else {
        return unknown_view(now, LoadReason::Malformed);
    };
    if generated_at > now + Duration::seconds(FUTURE_SLACK_SECS) {
        return unknown_view(now, LoadReason::Malformed);
    }

    let today_brisbane = brisbane_date(now);
    let generated_brisbane = brisbane_date(generated_at);

    if file_date > today_brisbane {
        return unknown_view(now, LoadReason::Malformed);
    }

    let mut seen_ids = HashSet::with_capacity(raw.events.len());
    let mut parsed_events: Vec<(DateTime<Utc>, CreatorEvent)> =
        Vec::with_capacity(raw.events.len());
    for item in raw.events {
        let Some((at_utc, event)) = sanitize_event(item, now, file_date) else {
            return unknown_view(now, LoadReason::Malformed);
        };
        if !seen_ids.insert(event.id.clone()) {
            return unknown_view(now, LoadReason::Malformed);
        }
        parsed_events.push((at_utc, event));
    }

    // Deterministic newest-first ordering by event timestamp, then id.
    parsed_events.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let events: Vec<CreatorEvent> = parsed_events.into_iter().map(|(_, e)| e).collect();

    let mut sources = Vec::with_capacity(raw.sources.len());
    for item in raw.sources {
        let Some(source) = sanitize_source(item) else {
            return unknown_view(now, LoadReason::Malformed);
        };
        sources.push(source);
    }

    let brisbane_today = today_brisbane.format("%Y-%m-%d").to_string();
    let date_text = file_date.format("%Y-%m-%d").to_string();
    let generated_text = raw.generated_at.trim().to_string();

    let all_sources_current = !sources.is_empty()
        && sources
            .iter()
            .all(|source| source.status == SourceStatus::Current);
    let any_source_unavailable = sources
        .iter()
        .any(|source| source.status == SourceStatus::Unavailable);
    let all_sources_unavailable = !sources.is_empty()
        && sources
            .iter()
            .all(|source| source.status == SourceStatus::Unavailable);

    if file_date < today_brisbane || generated_brisbane < today_brisbane {
        let oldest_date = file_date.min(generated_brisbane);
        let stale_days = (today_brisbane - oldest_date).num_days().max(1);
        return CreatorDailyView {
            freshness: DailyFreshness::Stale,
            reason: LoadReason::StaleDate,
            brisbane_today,
            date: Some(date_text),
            generated_at: Some(generated_text),
            stale_days: Some(stale_days),
            zero_confirmed: false,
            events,
            sources,
        };
    }

    if events.is_empty() {
        if sources.is_empty() {
            return CreatorDailyView {
                freshness: DailyFreshness::Unknown,
                reason: LoadReason::NoSources,
                brisbane_today,
                date: Some(date_text),
                generated_at: Some(generated_text),
                stale_days: None,
                zero_confirmed: false,
                events,
                sources,
            };
        }
        if all_sources_unavailable {
            return CreatorDailyView {
                freshness: DailyFreshness::Unknown,
                reason: LoadReason::AllSourcesUnavailable,
                brisbane_today,
                date: Some(date_text),
                generated_at: Some(generated_text),
                stale_days: None,
                zero_confirmed: false,
                events,
                sources,
            };
        }
        if any_source_unavailable {
            // An unavailable source must never imply a confirmed zero day.
            return CreatorDailyView {
                freshness: DailyFreshness::Unknown,
                reason: LoadReason::SourcesIncomplete,
                brisbane_today,
                date: Some(date_text),
                generated_at: Some(generated_text),
                stale_days: None,
                zero_confirmed: false,
                events,
                sources,
            };
        }
    }

    CreatorDailyView {
        freshness: DailyFreshness::Current,
        reason: LoadReason::Ok,
        brisbane_today,
        date: Some(date_text),
        generated_at: Some(generated_text),
        stale_days: None,
        zero_confirmed: all_sources_current,
        events,
        sources,
    }
}

fn parse_strict_date(raw: &str) -> Option<NaiveDate> {
    if raw.len() != 10 || !raw.is_ascii() {
        return None;
    }
    let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
    (parsed.format("%Y-%m-%d").to_string() == raw).then_some(parsed)
}

fn parse_iso_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    DateTime::parse_from_rfc3339(trimmed)
        .or_else(|_| DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%z"))
        .or_else(|_| DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .ok()
        .map(|stamp| stamp.with_timezone(&Utc))
}

fn sanitize_event(
    raw: RawEvent,
    now: DateTime<Utc>,
    snapshot_brisbane_date: NaiveDate,
) -> Option<(DateTime<Utc>, CreatorEvent)> {
    let id = safe_text(&raw.id, MAX_ID_CHARS, false)?;
    let kind = match raw.kind.as_str() {
        "post" => EventKind::Post,
        "connection_request" => EventKind::ConnectionRequest,
        "connection" => EventKind::Connection,
        "interview" => EventKind::Interview,
        "github" => EventKind::Github,
        "invitation_received" => EventKind::InvitationReceived,
        _ => return None,
    };
    let platform = safe_text(&raw.platform, MAX_PLATFORM_CHARS, false)?;
    let title = safe_text(&raw.title, MAX_TITLE_CHARS, false)?;
    let url = safe_optional_url(&raw.url)?;
    let at_utc = parse_iso_timestamp(&raw.at)?;
    if at_utc > now + Duration::seconds(FUTURE_SLACK_SECS) {
        return None;
    }
    if brisbane_date(at_utc) != snapshot_brisbane_date {
        return None;
    }

    Some((
        at_utc,
        CreatorEvent {
            id,
            kind,
            platform,
            title,
            url,
            at: raw.at.trim().to_string(),
        },
    ))
}

fn sanitize_source(raw: RawSource) -> Option<CreatorSource> {
    let name = safe_text(&raw.name, MAX_SOURCE_NAME_CHARS, false)?;
    let status = match raw.status.as_str() {
        "current" => SourceStatus::Current,
        "partial" => SourceStatus::Partial,
        "unavailable" => SourceStatus::Unavailable,
        _ => return None,
    };
    let detail = safe_text(&raw.detail, MAX_SOURCE_DETAIL_CHARS, true)?;
    Some(CreatorSource {
        name,
        status,
        detail,
    })
}

fn safe_text(raw: &str, max_chars: usize, allow_empty: bool) -> Option<String> {
    let trimmed = raw.trim();
    if !allow_empty && trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > max_chars
        || trimmed.chars().any(char::is_control)
        || holds_secret(trimmed)
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn safe_optional_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }
    if trimmed.chars().count() > MAX_URL_CHARS
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || holds_secret(trimmed)
    {
        return None;
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(trimmed.to_string())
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
pub async fn get_creator_daily(
    window: tauri::WebviewWindow,
    opt_in: bool,
) -> Result<CreatorDailyView, String> {
    if window.label() != "main" {
        return Err("not_visible".into());
    }
    let now = Utc::now();
    if !opt_in {
        return Ok(unknown_view(now, LoadReason::NotOptedIn));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| "unreadable".to_string())?;
    tauri::async_runtime::spawn_blocking(move || load_for_home(Path::new(&home), now, true))
        .await
        .map_err(|_| "unreadable".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    fn utc(ts: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(ts)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn temp_home() -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("creator-daily-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn contract_path(home: &Path) -> PathBuf {
        RELATIVE_SEGMENTS
            .iter()
            .fold(home.to_path_buf(), |acc, seg| acc.join(seg))
    }

    fn write_today(home: &Path, body: &str) -> PathBuf {
        let path = contract_path(home);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        path
    }

    fn sample_json(date: &str, generated_at: &str) -> String {
        format!(
            r#"{{
              "version": 1,
              "date": "{date}",
              "generated_at": "{generated_at}",
              "events": [
                {{
                  "id": "evt-1",
                  "kind": "post",
                  "platform": "LinkedIn",
                  "title": "Published synthetic architecture post",
                  "url": "https://example.com/posts/1",
                  "at": "{date}T09:15:00+10:00",
                  "raw_body": "must never leak"
                }},
                {{
                  "id": "evt-2",
                  "kind": "github",
                  "platform": "GitHub",
                  "title": "Merged release checklist PR",
                  "url": "https://example.com/org/repo/pull/14",
                  "at": "{date}T11:30:00+10:00"
                }},
                {{
                  "id": "evt-3",
                  "kind": "interview",
                  "platform": "Email",
                  "title": "Possible interview email flagged (Northwind Lab) — verify original",
                  "url": "",
                  "at": "{date}T12:00:00+10:00"
                }},
                {{
                  "id": "evt-4",
                  "kind": "invitation_received",
                  "platform": "LinkedIn",
                  "title": "Incoming LinkedIn connection invitation",
                  "url": "",
                  "at": "{date}T10:00:00+10:00"
                }},
                {{
                  "id": "evt-5",
                  "kind": "connection_request",
                  "platform": "LinkedIn",
                  "title": "Sent connection note to systems engineer",
                  "url": "",
                  "at": "{date}T08:00:00+10:00"
                }},
                {{
                  "id": "evt-6",
                  "kind": "connection",
                  "platform": "LinkedIn",
                  "title": "Connected with backend lead",
                  "url": "",
                  "at": "{date}T12:30:00+10:00"
                }}
              ],
              "sources": [
                {{"name": "LinkedIn", "status": "current", "detail": "Imported locally"}},
                {{"name": "GitHub", "status": "partial", "detail": "Rate window skipped 1 repo"}},
                {{"name": "Email", "status": "unavailable", "detail": "Offline export not run"}}
              ],
              "api_key": "sk-test-only-fixture-x"
            }}"#
        )
    }

    #[test]
    fn opt_in_is_required_before_reading_disk() {
        let home = temp_home();
        write_today(
            &home,
            &sample_json("2026-12-25", "2026-12-25T13:00:00+10:00"),
        );
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), false);
        assert_eq!(view.freshness, DailyFreshness::Unknown);
        assert_eq!(view.reason, LoadReason::NotOptedIn);
        assert!(!view.zero_confirmed);
        assert!(view.events.is_empty());
        assert!(view.sources.is_empty());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn missing_file_is_unknown_missing() {
        let home = temp_home();
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Unknown);
        assert_eq!(view.reason, LoadReason::Missing);
        assert!(!view.zero_confirmed);
        assert_eq!(view.brisbane_today, "2026-12-25");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn valid_today_payload_loads_all_kinds_sorted_newest_first_and_strips_extras() {
        let home = temp_home();
        write_today(
            &home,
            &sample_json("2026-12-25", "2026-12-25T13:00:00+10:00"),
        );
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Current);
        assert_eq!(view.reason, LoadReason::Ok);
        assert_eq!(view.brisbane_today, "2026-12-25");
        assert_eq!(view.date.as_deref(), Some("2026-12-25"));
        assert_eq!(view.stale_days, None);
        // Because GitHub is partial and Email is unavailable, zero is NOT confirmed.
        assert!(!view.zero_confirmed);
        assert_eq!(view.events.len(), 6);
        assert_eq!(view.events[0].id, "evt-6");
        assert_eq!(view.events[5].id, "evt-5");
        assert_eq!(view.sources.len(), 3);
        let encoded = serde_json::to_string(&view).unwrap();
        assert!(!encoded.contains("must never leak"));
        assert!(!encoded.contains("sk-test-only-fixture-x"));
        assert!(!encoded.contains("api_key"));
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn brisbane_midnight_boundary_transitions_current_to_stale() {
        let home = temp_home();
        write_today(
            &home,
            &sample_json("2026-12-25", "2026-12-25T13:00:00+10:00"),
        );

        // 2026-12-25T13:59:59Z == 2026-12-25T23:59:59+10:00 (still 25th in Brisbane)
        let before_midnight = load_for_home(&home, utc("2026-12-25T13:59:59Z"), true);
        assert_eq!(before_midnight.brisbane_today, "2026-12-25");
        assert_eq!(before_midnight.freshness, DailyFreshness::Current);
        assert_eq!(before_midnight.stale_days, None);

        // 2026-12-25T14:00:00Z == 2026-12-26T00:00:00+10:00 (now 26th in Brisbane)
        let after_midnight = load_for_home(&home, utc("2026-12-25T14:00:00Z"), true);
        assert_eq!(after_midnight.brisbane_today, "2026-12-26");
        assert_eq!(after_midnight.freshness, DailyFreshness::Stale);
        assert_eq!(after_midnight.reason, LoadReason::StaleDate);
        assert_eq!(after_midnight.stale_days, Some(1));
        assert!(!after_midnight.zero_confirmed);
        assert_eq!(after_midnight.events.len(), 6);

        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn rejects_duplicate_event_ids() {
        let home = temp_home();
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T12:00:00+10:00",
              "events": [
                {
                  "id": "dup-1",
                  "kind": "post",
                  "platform": "LinkedIn",
                  "title": "First post",
                  "url": "",
                  "at": "2026-12-25T09:00:00+10:00"
                },
                {
                  "id": " dup-1 ",
                  "kind": "github",
                  "platform": "GitHub",
                  "title": "Duplicate id after trim",
                  "url": "",
                  "at": "2026-12-25T10:00:00+10:00"
                }
              ],
              "sources": [
                {"name": "LinkedIn", "status": "current", "detail": "ok"}
              ]
            }"#,
        );
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Unknown);
        assert_eq!(view.reason, LoadReason::Malformed);
        assert!(view.events.is_empty());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn rejects_events_outside_snapshot_brisbane_date() {
        let home = temp_home();
        let bad_timestamps = [
            // Previous Brisbane day: 2026-12-24 23:59:59 AEST
            "2026-12-24T23:59:59+10:00",
            // Previous Brisbane day in UTC: 2026-12-24T13:59:59Z == 2026-12-24 23:59:59 AEST
            "2026-12-24T13:59:59Z",
            // Next Brisbane day in UTC: 2026-12-25T14:00:00Z == 2026-12-26 00:00:00 AEST
            "2026-12-25T14:00:00Z",
        ];

        for at in bad_timestamps {
            write_today(
                &home,
                &format!(
                    r#"{{
                      "version": 1,
                      "date": "2026-12-25",
                      "generated_at": "2026-12-25T12:00:00+10:00",
                      "events": [
                        {{
                          "id": "evt-outside",
                          "kind": "github",
                          "platform": "GitHub",
                          "title": "Out of day event",
                          "url": "",
                          "at": "{at}"
                        }}
                      ],
                      "sources": [
                        {{"name": "GitHub", "status": "current", "detail": "ok"}}
                      ]
                    }}"#
                ),
            );
            // Evaluate at 2026-12-26T02:00:00Z so even the next-day timestamp is not future relative to `now`.
            let view = load_for_home(&home, utc("2026-12-26T02:00:00Z"), true);
            assert_eq!(view.freshness, DailyFreshness::Unknown, "{at}");
            assert_eq!(view.reason, LoadReason::Malformed, "{at}");
            assert!(view.events.is_empty(), "{at}");
        }

        // Exact Brisbane boundary inside 2026-12-25: 2026-12-24T14:00:00Z == 2026-12-25 00:00:00 AEST
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T12:00:00+10:00",
              "events": [
                {
                  "id": "evt-midnight-start",
                  "kind": "github",
                  "platform": "GitHub",
                  "title": "Right at Brisbane midnight start",
                  "url": "",
                  "at": "2026-12-24T14:00:00Z"
                }
              ],
              "sources": [
                {"name": "GitHub", "status": "current", "detail": "ok"}
              ]
            }"#,
        );
        let ok = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(ok.freshness, DailyFreshness::Current);
        assert_eq!(ok.events.len(), 1);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn unavailable_source_never_implies_confirmed_zero() {
        let home = temp_home();

        // Case 1: All sources unavailable + 0 events -> Unknown / AllSourcesUnavailable
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T10:00:00+10:00",
              "events": [],
              "sources": [
                {"name": "LinkedIn", "status": "unavailable", "detail": "Not exported"},
                {"name": "GitHub", "status": "unavailable", "detail": "Offline"}
              ]
            }"#,
        );
        let all_unavail = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(all_unavail.freshness, DailyFreshness::Unknown);
        assert_eq!(all_unavail.reason, LoadReason::AllSourcesUnavailable);
        assert!(!all_unavail.zero_confirmed);

        // Case 2: Mixed current + unavailable source + 0 events -> Unknown / SourcesIncomplete (NOT confirmed zero!)
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T10:00:00+10:00",
              "events": [],
              "sources": [
                {"name": "LinkedIn", "status": "current", "detail": "No new events"},
                {"name": "Email", "status": "unavailable", "detail": "Importer offline"}
              ]
            }"#,
        );
        let mixed_unavail = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(mixed_unavail.freshness, DailyFreshness::Unknown);
        assert_eq!(mixed_unavail.reason, LoadReason::SourcesIncomplete);
        assert!(!mixed_unavail.zero_confirmed);
        assert_eq!(mixed_unavail.sources.len(), 2);

        // Case 3: Current + partial source + 0 events -> Current, but zero_confirmed is false
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T10:00:00+10:00",
              "events": [],
              "sources": [
                {"name": "LinkedIn", "status": "current", "detail": "No new events"},
                {"name": "GitHub", "status": "partial", "detail": "Skipped archived repos"}
              ]
            }"#,
        );
        let partial = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(partial.freshness, DailyFreshness::Current);
        assert!(!partial.zero_confirmed);

        // Case 4: All sources current + 0 events -> Current and zero_confirmed is true
        write_today(
            &home,
            r#"{
              "version": 1,
              "date": "2026-12-25",
              "generated_at": "2026-12-25T10:00:00+10:00",
              "events": [],
              "sources": [
                {"name": "LinkedIn", "status": "current", "detail": "No new events"},
                {"name": "GitHub", "status": "current", "detail": "No new events"}
              ]
            }"#,
        );
        let confirmed = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(confirmed.freshness, DailyFreshness::Current);
        assert_eq!(confirmed.reason, LoadReason::Ok);
        assert!(confirmed.zero_confirmed);

        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn allows_200_events_and_rejects_201() {
        let home = temp_home();
        let make_body = |count: usize| -> String {
            let events: Vec<String> = (0..count)
                .map(|idx| {
                    let min = idx % 60;
                    let hr = 8 + (idx / 60);
                    format!(
                        r#"{{"id":"e-{idx}","kind":"github","platform":"GitHub","title":"Synthetic event {idx}","url":"","at":"2026-12-25T{hr:02}:{min:02}:00+10:00"}}"#
                    )
                })
                .collect();
            format!(
                r#"{{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T13:00:00+10:00","events":[{}],"sources":[{{"name":"GitHub","status":"current","detail":"ok"}}]}}"#,
                events.join(",")
            )
        };

        write_today(&home, &make_body(MAX_EVENTS));
        let ok = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(ok.freshness, DailyFreshness::Current);
        assert_eq!(ok.events.len(), MAX_EVENTS);

        write_today(&home, &make_body(MAX_EVENTS + 1));
        let rejected = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(rejected.freshness, DailyFreshness::Unknown);
        assert_eq!(rejected.reason, LoadReason::Malformed);
        assert!(rejected.events.is_empty());

        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn rejects_file_symlink_and_parent_dir_symlink() {
        let home = temp_home();
        let target = home.join("outside.json");
        fs::write(
            &target,
            sample_json("2026-12-25", "2026-12-25T13:00:00+10:00"),
        )
        .unwrap();

        let path = contract_path(&home);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &path).unwrap();

        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Unknown);
        assert_eq!(view.reason, LoadReason::SymlinkRejected);
        assert!(view.events.is_empty());

        // Also test symlink on parent directory `CreatorDaily`.
        let home2 = temp_home();
        let real_dir = home2.join("real-dir");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(
            real_dir.join("today.json"),
            sample_json("2026-12-25", "2026-12-25T13:00:00+10:00"),
        )
        .unwrap();
        let parent = home2.join("Library/Application Support/HengentOS");
        fs::create_dir_all(&parent).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real_dir, parent.join("CreatorDaily")).unwrap();

        let view2 = load_for_home(&home2, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view2.freshness, DailyFreshness::Unknown);
        assert_eq!(view2.reason, LoadReason::SymlinkRejected);
        assert!(view2.events.is_empty());

        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(home2);
    }

    #[test]
    fn rejects_oversized_file() {
        let home = temp_home();
        let path = contract_path(&home);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b' '; (MAX_BYTES as usize) + 1]).unwrap();
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Unknown);
        assert_eq!(view.reason, LoadReason::Oversized);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn rejects_malformed_version_kind_status_url_future_and_secrets() {
        let home = temp_home();
        let cases = [
            "not json",
            r#"{"version":2,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[],"sources":[]}"#,
            r#"{"version":1,"date":"2026-1-5","generated_at":"2026-12-25T10:00:00+10:00","events":[],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-26","generated_at":"2026-12-25T10:00:00+10:00","events":[],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T18:00:00+10:00","events":[],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[{"id":"1","kind":"tweet","platform":"X","title":"bad kind","url":"","at":"2026-12-25T09:00:00+10:00"}],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[{"id":"1","kind":"post","platform":"LinkedIn","title":"bad url","url":"javascript:alert(1)","at":"2026-12-25T09:00:00+10:00"}],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[{"id":"1","kind":"post","platform":"LinkedIn","title":"cred url","url":"https://user:pass@example.com/x","at":"2026-12-25T09:00:00+10:00"}],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[{"id":"1","kind":"post","platform":"LinkedIn","title":"ghp_1234567890abcdefghij","url":"","at":"2026-12-25T09:00:00+10:00"}],"sources":[]}"#,
            r#"{"version":1,"date":"2026-12-25","generated_at":"2026-12-25T10:00:00+10:00","events":[],"sources":[{"name":"LinkedIn","status":"ok","detail":""}]}"#,
        ];

        for body in cases {
            write_today(&home, body);
            let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
            assert_eq!(view.freshness, DailyFreshness::Unknown, "{body}");
            assert_eq!(view.reason, LoadReason::Malformed, "{body}");
            assert!(view.events.is_empty(), "{body}");
            assert!(view.sources.is_empty(), "{body}");
        }
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn supports_compact_tz_offset_from_macos_date() {
        let home = temp_home();
        write_today(
            &home,
            &sample_json("2026-12-25", "2026-12-25T13:00:00+1000"),
        );
        let view = load_for_home(&home, utc("2026-12-25T04:00:00Z"), true);
        assert_eq!(view.freshness, DailyFreshness::Current);
        assert_eq!(view.reason, LoadReason::Ok);
        let _ = fs::remove_dir_all(home);
    }
}
