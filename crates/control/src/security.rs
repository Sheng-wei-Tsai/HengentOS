//! Reads mac-sentinel's latest scan. Read-only, and only counts come out.

use crate::{Metric, ModuleAdapter, ModuleId, ModuleReading, Severity, SourceError, Unit};
use chrono::NaiveDateTime;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Scans run at 08:30 and 21:30, so a day without one means something is wrong.
const MAX_AGE_SECS: i64 = 26 * 3600;

pub struct SecurityAdapter {
    db: PathBuf,
}

impl SecurityAdapter {
    pub fn new(db: PathBuf) -> Self {
        Self { db }
    }
}

pub fn default_db(home: &Path) -> PathBuf {
    home.join(".local/share/mac-sentinel/sentinel.db")
}

impl ModuleAdapter for SecurityAdapter {
    fn module(&self) -> ModuleId {
        ModuleId::Security
    }
    fn max_age_secs(&self) -> Option<i64> {
        Some(MAX_AGE_SECS)
    }
    fn read(&self, _now: i64) -> Result<ModuleReading, SourceError> {
        let db = open_read_only(&self.db)?;
        let (updated_at, scan) = latest_scan(&db)?;
        let with_severity = |s: &str| scan.findings.iter().filter(|f| f.severity == s).count();
        let critical = with_severity("critical");
        let high = with_severity("high");
        let secrets = scan
            .findings
            .iter()
            .filter(|f| f.category == "secrets")
            .count();
        let posture_failed = scan.posture.failed();

        let mut metrics = vec![
            Metric::count("critical", critical),
            Metric::count("high", high),
            Metric::count("exposed_secrets", secrets),
            Metric::count("posture_failed", posture_failed),
            Metric::count("patchable", scan.patchable()),
        ];
        if let Some(score) = scan.score {
            metrics.insert(0, Metric::new("score", score, Unit::Count));
        }
        if let Some(at) = latest_deep_scan(&db) {
            metrics.push(Metric::new("deep_scan_at", at as f64, Unit::Timestamp));
        }
        Ok(ModuleReading {
            updated_at,
            severity: if critical > 0 {
                Severity::Critical
            } else if high + posture_failed > 0 {
                Severity::Attention
            } else {
                Severity::Ok
            },
            metrics,
            focus: None,
        })
    }
}

/// The parts of a mac-sentinel snapshot that are needed. Titles, paths and
/// process names are not even deserialized.
#[derive(Deserialize)]
pub(crate) struct Scan {
    score: Option<f64>,
    #[serde(default)]
    posture: Posture,
    #[serde(default)]
    findings: Vec<Finding>,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    intel: Vec<Intel>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Posture {
    sip: String,
    gatekeeper: String,
    filevault: String,
    firewall: String,
}

#[derive(Deserialize)]
struct Finding {
    severity: String,
    #[serde(default)]
    category: String,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    #[serde(default)]
    outdated: bool,
    #[serde(default)]
    source: String,
}

#[derive(Deserialize)]
struct Intel {
    #[serde(default)]
    severity: String,
    #[serde(default)]
    matched_assets: Vec<String>,
}

impl Posture {
    fn failed(&self) -> usize {
        [&self.sip, &self.gatekeeper, &self.filevault, &self.firewall]
            .into_iter()
            .filter(|state| *state == "disabled")
            .count()
    }
}

impl Scan {
    fn patchable(&self) -> usize {
        self.patchable_names().len()
    }

    /// Packages `mac-sentinel upgrade --security-only` would select: outdated
    /// Homebrew packages named by a critical or high advisory. Lowercase.
    pub(crate) fn patchable_names(&self) -> BTreeSet<String> {
        let advised: BTreeSet<String> = self
            .intel
            .iter()
            .filter(|i| matches!(i.severity.as_str(), "critical" | "high"))
            .flat_map(|i| i.matched_assets.iter().map(|a| a.to_lowercase()))
            .collect();
        self.packages
            .iter()
            .filter(|p| p.outdated && p.source.starts_with("brew"))
            .map(|p| p.name.to_lowercase())
            .filter(|name| advised.contains(name))
            .collect()
    }

    /// True if the scan found this Homebrew formula (not a cask) outdated.
    pub(crate) fn has_outdated_formula(&self, name: &str) -> bool {
        self.packages
            .iter()
            .any(|p| p.outdated && p.source == "brew" && p.name == name)
    }
}

/// Opens a database that belongs to another tool. Never creates or migrates it.
pub(crate) fn open_read_only(path: &Path) -> Result<Connection, SourceError> {
    if !path.is_file() {
        return Err(SourceError::Missing);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| SourceError::Unreadable)?;
    db.busy_timeout(Duration::from_secs(2))
        .map_err(|_| SourceError::Unreadable)?;
    Ok(db)
}

/// The latest scan's time and raw JSON.
pub(crate) fn latest_payload(db: &Connection) -> Result<(i64, String), SourceError> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT created_at, payload FROM snapshots ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| SourceError::Unreadable)?;
    let (created_at, payload) = row.ok_or(SourceError::Missing)?;
    let at = parse_utc(&created_at).ok_or(SourceError::Unreadable)?;
    Ok((at, payload))
}

pub(crate) fn latest_scan(db: &Connection) -> Result<(i64, Scan), SourceError> {
    let (at, payload) = latest_payload(db)?;
    let scan = serde_json::from_str(&payload).map_err(|_| SourceError::Unreadable)?;
    Ok((at, scan))
}

fn latest_deep_scan(db: &Connection) -> Option<i64> {
    latest_deep_payload(db).map(|(at, _)| at)
}

/// Older databases have no `deep_scans` table, so any failure means "unknown".
pub(crate) fn latest_deep_payload(db: &Connection) -> Option<(i64, String)> {
    let (created_at, payload): (String, String) = db
        .query_row(
            "SELECT created_at, payload FROM deep_scans ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()?;
    Some((parse_utc(&created_at)?, payload))
}

fn parse_utc(text: &str) -> Option<i64> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|t| t.and_utc().timestamp())
}

/// Outdated packages found by the latest scan, with the scan time.
pub fn outdated_packages(db: &Path) -> Result<(i64, usize), SourceError> {
    let (at, scan) = latest_scan(&open_read_only(db)?)?;
    Ok((at, scan.packages.iter().filter(|p| p.outdated).count()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_support::TempDir;

    pub const SCAN_AT: i64 = 1_797_750_000; // 2026-12-20 07:00:00 UTC

    pub fn write_db(dir: &Path, payload: &str) -> PathBuf {
        let path = dir.join("sentinel.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE snapshots (id INTEGER PRIMARY KEY, created_at TEXT, mode TEXT, payload TEXT);
             CREATE TABLE deep_scans (id INTEGER PRIMARY KEY, created_at TEXT, payload TEXT);
             INSERT INTO snapshots VALUES (1, '2026-12-19 07:00:00', 'manual', '{\"score\": 1}');",
        )
        .unwrap();
        db.execute(
            "INSERT INTO snapshots VALUES (2, '2026-12-20 07:00:00', 'manual', ?1)",
            [payload],
        )
        .unwrap();
        path
    }

    const SCAN: &str = r#"{
        "score": 71,
        "posture": {"sip": "enabled", "gatekeeper": "enabled", "filevault": "disabled", "firewall": "unknown"},
        "findings": [
            {"severity": "critical", "category": "secrets", "title": "fake.person@example.com in /Users/fakeuser/app"},
            {"severity": "high", "category": "intel", "title": "x"},
            {"severity": "high", "category": "network", "title": "y"},
            {"severity": "medium", "category": "eol", "title": "z"}
        ],
        "packages": [
            {"name": "OpenSSL", "outdated": true, "source": "brew"},
            {"name": "jq", "outdated": true, "source": "brew"},
            {"name": "ripgrep", "outdated": false, "source": "brew"}
        ],
        "intel": [
            {"severity": "critical", "matched_assets": ["openssl", "ripgrep"]},
            {"severity": "info", "matched_assets": ["jq"]}
        ]
    }"#;

    fn read(payload: &str) -> Result<ModuleReading, SourceError> {
        let dir = TempDir::new("security");
        SecurityAdapter::new(write_db(dir.path(), payload)).read(SCAN_AT)
    }

    fn metric(reading: &ModuleReading, key: &str) -> Option<f64> {
        reading
            .metrics
            .iter()
            .find(|m| m.key == key)
            .map(|m| m.value)
    }

    #[test]
    fn summarizes_the_latest_scan() {
        let reading = read(SCAN).unwrap();
        assert_eq!(reading.updated_at, SCAN_AT);
        assert_eq!(reading.severity, Severity::Critical);
        for (key, expected) in [
            ("score", 71.0),
            ("critical", 1.0),
            ("high", 2.0),
            ("exposed_secrets", 1.0),
            ("posture_failed", 1.0),
            ("patchable", 1.0),
        ] {
            assert_eq!(metric(&reading, key), Some(expected), "{key}");
        }
    }

    #[test]
    fn severity_follows_the_worst_problem() {
        let high = read(r#"{"findings": [{"severity": "high", "category": "eol"}]}"#).unwrap();
        assert_eq!(high.severity, Severity::Attention);
        let posture = read(r#"{"posture": {"firewall": "disabled"}}"#).unwrap();
        assert_eq!(posture.severity, Severity::Attention);
        let clean = read(r#"{"score": 100, "findings": [{"severity": "low"}]}"#).unwrap();
        assert_eq!(clean.severity, Severity::Ok);
    }

    #[test]
    fn missing_or_broken_database_is_reported_and_never_created() {
        let dir = TempDir::new("security-missing");
        let path = dir.path().join("sentinel.db");
        let adapter = SecurityAdapter::new(path.clone());
        assert_eq!(adapter.read(SCAN_AT), Err(SourceError::Missing));
        assert!(!path.exists());

        std::fs::write(&path, b"not a database").unwrap();
        assert_eq!(adapter.read(SCAN_AT), Err(SourceError::Unreadable));
        assert_eq!(read("not json"), Err(SourceError::Unreadable));
    }

    #[test]
    fn latest_deep_scan_time_is_included_when_there_is_one() {
        let dir = TempDir::new("security-deep");
        let path = write_db(dir.path(), SCAN);
        let before = SecurityAdapter::new(path.clone()).read(SCAN_AT).unwrap();
        assert_eq!(metric(&before, "deep_scan_at"), None);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("INSERT INTO deep_scans VALUES (1, '2026-12-20 06:00:00', '{}')")
            .unwrap();
        let after = SecurityAdapter::new(path).read(SCAN_AT).unwrap();
        assert_eq!(
            metric(&after, "deep_scan_at"),
            Some((SCAN_AT - 3600) as f64)
        );
    }

    #[test]
    fn counts_outdated_packages() {
        let dir = TempDir::new("security-outdated");
        let path = write_db(dir.path(), SCAN);
        assert_eq!(outdated_packages(&path), Ok((SCAN_AT, 2)));
    }
}
