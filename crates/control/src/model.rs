//! Types shared by every module and sent to the desktop UI.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleId {
    Security,
    AiUsage,
    Subscriptions,
    Learning,
    Career,
    Workstation,
    Mailroom,
}

/// How far the numbers on a card can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Live,
    Stale,
    Offline,
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Unknown,
    Ok,
    Attention,
    Critical,
}

/// Why a source could not be read. Carries no message, so a path or other
/// source text cannot reach the UI inside an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceError {
    Missing,
    Unreadable,
    TimedOut,
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Count,
    Percent,
    Aud,
    Gigabytes,
    Days,
    /// Unix seconds.
    Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Metric {
    pub key: &'static str,
    pub value: f64,
    pub unit: Unit,
}

impl Metric {
    pub fn count(key: &'static str, value: usize) -> Self {
        Self::new(key, value as f64, Unit::Count)
    }

    pub fn new(key: &'static str, value: f64, unit: Unit) -> Self {
        Self { key, value, unit }
    }
}

/// What an adapter reports before freshness is applied.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleReading {
    /// Unix seconds at which the source produced its data.
    pub updated_at: i64,
    pub severity: Severity,
    pub metrics: Vec<Metric>,
    /// One short label worth naming, such as a skill. Must pass `redact::safe_label`.
    pub focus: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatusCard {
    pub module: ModuleId,
    pub freshness: Freshness,
    pub severity: Severity,
    pub error: Option<SourceError>,
    pub updated_at: Option<i64>,
    pub metrics: Vec<Metric>,
    pub focus: Option<String>,
}

impl StatusCard {
    pub fn metric(&self, key: &str) -> Option<f64> {
        self.metrics.iter().find(|m| m.key == key).map(|m| m.value)
    }
}
