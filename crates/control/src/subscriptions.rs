//! Recurring spend and renewals. Uses one source at a time, never a sum of
//! several, because the same AI plan can appear in more than one.

use crate::ai_usage::{Rates, load_rates, read_json};
use crate::budget::{self, BudgetStatus, BudgetView};
use crate::private_write::{fingerprint, write_private_atomic};
use crate::redact::safe_label;

use crate::{Metric, ModuleAdapter, ModuleId, ModuleReading, Severity, SourceError, Unit};
use chrono::{DateTime, NaiveDate};
use learnforge_core::AppPaths;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Number, Value};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_AGE_SECS: i64 = 45 * 86_400;
const RENEWAL_WINDOW_DAYS: i64 = 7;
const FREQUENCIES: &[&str] = &[
    "daily",
    "weekly",
    "fortnightly",
    "monthly",
    "quarterly",
    "yearly",
];
const STATUSES: &[&str] = &["active", "paused", "cancelled"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpendSource {
    /// `HengentOS/subscriptions.json`.
    LocalFile,
    /// The private life-ops ledger, read only after opting in.
    LifeOps,
}

/// Shown in the desktop window only. Never part of an export.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Renewal {
    pub name: String,
    pub date: NaiveDate,
    pub days_left: i64,
    pub amount: Option<f64>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpendSummary {
    pub source: SpendSource,
    pub updated_at: i64,
    pub active: usize,
    pub monthly_aud: f64,
    pub annual_aud: f64,
    /// Active subscriptions left out of the totals for lack of a price or rate.
    pub unconverted: usize,
    pub payment_failed: usize,
    /// Within the next seven days, soonest first.
    pub renewals: Vec<Renewal>,
}

#[derive(Debug, Clone)]
pub struct SubscriptionsAdapter {
    local_file: PathBuf,
    settings: PathBuf,
    rates_dir: PathBuf,
}

impl SubscriptionsAdapter {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            local_file: paths.subscriptions(),
            settings: paths.settings(),
            rates_dir: paths.state_dir(),
        }
    }

    /// Reads the first source that exists.
    pub fn summary(&self, now: i64) -> Result<SpendSummary, SourceError> {
        let rates = load_rates(&self.rates_dir);
        if self.local_file.is_file() {
            let items = read_local_file(&self.local_file, &rates)?;
            return summarize(SpendSource::LocalFile, &self.local_file, items, now);
        }
        if let Some(ledger) = self.opted_in_ledger()? {
            let items = read_ledger(&self.settings)?;
            return summarize(SpendSource::LifeOps, &ledger, items, now);
        }
        Err(SourceError::Missing)
    }

    fn opted_in_ledger(&self) -> Result<Option<PathBuf>, SourceError> {
        opted_in_ledger_path(&self.settings)
    }
}

pub(crate) fn opted_in_ledger_path(settings: &Path) -> Result<Option<PathBuf>, SourceError> {
    #[derive(Deserialize)]
    struct Settings {
        life_ops_ledger_path: Option<PathBuf>,
    }
    match read_json::<Settings>(settings) {
        Ok(settings) => Ok(settings
            .life_ops_ledger_path
            .filter(|path| !path.as_os_str().is_empty())),
        Err(SourceError::Missing) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Checks only `settings.json`; never opens or reads the ledger itself.
fn is_ledger_opted_in(settings: &Path) -> bool {
    opted_in_ledger_path(settings).ok().flatten().is_some()
}

fn null_as_empty_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// One active subscription.
struct Item {
    name: String,
    /// `None` when the price, cadence or exchange rate is unknown.
    monthly_aud: Option<f64>,
    amount: Option<f64>,
    currency: Option<String>,
    renewal: Option<NaiveDate>,
    payment_failed: bool,
}

/// Same field names as `Subscription_Management_System`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalSubscription {
    name: String,
    price: Option<f64>,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    currency: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    frequency: String,
    renewal_date: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    status: String,
}

fn charges_per_year(cadence: &str) -> Option<f64> {
    Some(match cadence {
        "daily" => 365.0,
        "weekly" => 52.0,
        "fortnightly" => 26.0,
        "monthly" => 12.0,
        "quarterly" => 4.0,
        "yearly" => 1.0,
        _ => return None,
    })
}

fn read_local_file(path: &Path, rates: &Rates) -> Result<Vec<Item>, SourceError> {
    let rows: Vec<LocalSubscription> = read_json(path)?;
    Ok(rows
        .into_iter()
        .filter(|row| row.status.is_empty() || row.status == "active")
        .map(|row| Item {
            monthly_aud: row
                .price
                .zip(charges_per_year(&row.frequency))
                .and_then(|(price, per_year)| rates.convert(price * per_year, &row.currency, "AUD"))
                .map(|yearly| yearly / 12.0),
            name: row.name,
            amount: row.price,
            renewal: row.renewal_date.as_deref().and_then(local_date),
            currency: Some(row.currency),
            payment_failed: false,
        })
        .collect())
}

fn read_ledger(settings: &Path) -> Result<Vec<Item>, SourceError> {
    Ok(crate::billing::plans(settings)?
        .into_iter()
        .filter(|p| matches!(p.status.as_str(), "active" | "payment_failed"))
        .map(|p| Item {
            name: p.provider,
            amount: p.amount,
            currency: p.currency,
            monthly_aud: p.monthly,
            renewal: p.next,
            payment_failed: p.status == "payment_failed",
        })
        .collect())
}

pub(crate) fn calendar() -> learnforge_core::TimeZone {
    // Unit fixtures straddle midnight in this zone, independent of the CI host.
    #[cfg(test)]
    {
        "Australia/Brisbane".parse().unwrap()
    }
    #[cfg(not(test))]
    learnforge_core::local_zone()
}

pub(crate) fn local_today(now: i64) -> Option<NaiveDate> {
    let now = DateTime::from_timestamp(now, 0)?;
    Some(now.with_timezone(&calendar()).date_naive())
}

/// Accepts a plain date or an instant, which is moved to the configured calendar.
fn local_date(text: &str) -> Option<NaiveDate> {
    if let Ok(instant) = DateTime::parse_from_rfc3339(text) {
        return Some(instant.with_timezone(&calendar()).date_naive());
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

fn modified_at(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(modified.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

fn summarize(
    source: SpendSource,
    file: &Path,
    items: Vec<Item>,
    now: i64,
) -> Result<SpendSummary, SourceError> {
    let today = local_today(now).ok_or(SourceError::Unreadable)?;
    let payment_failed = items.iter().filter(|i| i.payment_failed).count();
    let items: Vec<_> = items.into_iter().filter(|i| !i.payment_failed).collect();
    let monthly_aud: f64 = items.iter().filter_map(|i| i.monthly_aud).sum();
    let mut renewals: Vec<Renewal> = items
        .iter()
        .filter_map(|item| {
            let date = item.renewal?;
            let days_left = (date - today).num_days();
            (0..=RENEWAL_WINDOW_DAYS)
                .contains(&days_left)
                .then(|| Renewal {
                    name: safe_label(&item.name).unwrap_or_else(|| "—".into()),
                    date,
                    days_left,
                    amount: item.amount,
                    currency: item.currency.clone(),
                })
        })
        .collect();
    renewals.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    Ok(SpendSummary {
        source,
        updated_at: modified_at(file).ok_or(SourceError::Unreadable)?,
        active: items.len(),
        monthly_aud,
        annual_aud: monthly_aud * 12.0,
        unconverted: items.iter().filter(|i| i.monthly_aud.is_none()).count(),
        payment_failed,
        renewals,
    })
}

impl ModuleAdapter for SubscriptionsAdapter {
    fn module(&self) -> ModuleId {
        ModuleId::Subscriptions
    }
    fn max_age_secs(&self) -> Option<i64> {
        // A stable user-managed `subscriptions.json` is normal and should not
        // expire after 45 days. Keep the age limit for the ledger.
        if self.local_file.is_file() {
            None
        } else {
            Some(MAX_AGE_SECS)
        }
    }
    fn read(&self, now: i64) -> Result<ModuleReading, SourceError> {
        let summary = self.summary(now)?;
        let due = summary.renewals.len();
        let budget = self.budget_view(&summary);
        let over_budget = budget
            .as_ref()
            .is_some_and(|view| view.state != budget::BudgetState::Ok);
        let mut metrics = vec![
            Metric::new("monthly_aud", summary.monthly_aud, Unit::Aud),
            Metric::new("annual_aud", summary.annual_aud, Unit::Aud),
            Metric::count("renewals_7d", due),
            Metric::count("active", summary.active),
            Metric::count("unconverted", summary.unconverted),
            Metric::count("payment_failed", summary.payment_failed),
        ];
        if let Some(view) = &budget {
            metrics.push(Metric::new("budget_used_pct", view.used_pct, Unit::Percent));
        }
        Ok(ModuleReading {
            updated_at: summary.updated_at,
            severity: if over_budget {
                if budget
                    .as_ref()
                    .is_some_and(|view| view.state == budget::BudgetState::Over)
                {
                    Severity::Critical
                } else {
                    Severity::Attention
                }
            } else if due + summary.payment_failed > 0 {
                Severity::Attention
            } else {
                Severity::Ok
            },
            metrics,
            focus: None,
        })
    }
}

impl SubscriptionsAdapter {
    /// Budget is compared only with a full `subscriptions.json` total.
    pub fn budget_view(&self, summary: &SpendSummary) -> Option<BudgetView> {
        self.budget_status(Some(summary)).assessment
    }

    /// Returns the saved limit separately from the assessment so a saved limit
    /// stays visible even before `subscriptions.json` exists.
    pub fn budget_status(&self, summary: Option<&SpendSummary>) -> BudgetStatus {
        let limit_aud = budget::load_limit(&self.settings);
        let assessment = summary
            .filter(|summary| summary.source == SpendSource::LocalFile)
            .and_then(|summary| {
                let limit = limit_aud?;
                budget::assess(limit, summary.monthly_aud, summary.unconverted)
            });
        BudgetStatus {
            limit_aud,
            assessment,
        }
    }
}

/// Hand-written rows may carry a string or numeric `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RowId {
    String(String),
    Number(Number),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowField {
    Name,
    Price,
    Currency,
    Frequency,
    RenewalDate,
    Status,
}

/// One row as the editor sees it. Unknown keys stay in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<RowId>,
    /// Position in `subscriptions.json` when loaded. Never written to disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_index: Option<usize>,
    pub name: String,
    pub price: Option<f64>,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub currency: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub frequency: String,
    /// Local `YYYY-MM-DD` date when the disk value parses as a date or instant;
    /// otherwise the raw string (or empty when null/missing).
    #[serde(
        default,
        rename = "renewalDate",
        deserialize_with = "null_as_empty_string"
    )]
    pub renewal_date: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub status: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EditorView {
    pub fingerprint: String,
    /// True when `subscriptions.json` does not exist yet.
    pub is_draft: bool,
    /// True before the first save when `settings.json` opts into the life-ops ledger.
    pub replaces_ledger: bool,
    pub rows: Vec<EditorRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum EditorError {
    Unreadable,
    Changed,
    Invalid { row: usize, field: RowField },
    EmptyInitialList,
    ConfirmReplaceLedger,
    WriteFailed,
}

/// Loads the editor. A missing file yields an empty draft and writes nothing.
pub fn load_editor(paths: &AppPaths) -> Result<EditorView, EditorError> {
    let path = paths.subscriptions();
    if !path.exists() {
        return Ok(EditorView {
            fingerprint: "missing".into(),
            is_draft: true,
            replaces_ledger: is_ledger_opted_in(&paths.settings()),
            rows: Vec::new(),
        });
    }
    let rows = read_disk_rows(&path)
        .map_err(|_| EditorError::Unreadable)?
        .into_iter()
        .map(|(_, row)| row)
        .collect();
    Ok(EditorView {
        fingerprint: fingerprint(&path),
        is_draft: false,
        replaces_ledger: false,
        rows,
    })
}

/// Saves the list. Refuses if the file cannot be parsed or changed on disk.
/// Only new or changed rows are validated; untouched rows are written back as they were.
pub fn save_editor(
    paths: &AppPaths,
    rows: Vec<EditorRow>,
    expected: &str,
    confirm_replace_ledger: bool,
) -> Result<EditorView, EditorError> {
    let path = paths.subscriptions();
    let existing = if path.exists() {
        Some(read_disk_rows(&path).map_err(|_| EditorError::Unreadable)?)
    } else {
        None
    };
    if fingerprint(&path) != expected {
        return Err(EditorError::Changed);
    }
    if existing.is_none() {
        if rows.is_empty() {
            return Err(EditorError::EmptyInitialList);
        }
        if is_ledger_opted_in(&paths.settings()) && !confirm_replace_ledger {
            return Err(EditorError::ConfirmReplaceLedger);
        }
    }
    let disk_rows = existing.unwrap_or_default();
    let mut ready: Vec<Value> = Vec::with_capacity(rows.len());
    for (row_idx, row) in rows.into_iter().enumerate() {
        let matched = row
            .disk_index
            .and_then(|idx| disk_rows.get(idx))
            .or_else(|| {
                row.id.as_ref().and_then(|id| {
                    disk_rows
                        .iter()
                        .find(|(_, orig)| orig.id.as_ref() == Some(id))
                })
            });
        if let Some((raw_map, orig)) = matched
            && row_matches_disk(&row, orig)
        {
            ready.push(Value::Object(raw_map.clone()));
            continue;
        }
        validate_row(&row, row_idx)?;
        let id = match row.id {
            Some(RowId::Number(number)) => RowId::Number(number),
            Some(RowId::String(text)) if !text.is_empty() => RowId::String(text),
            _ => RowId::String(uuid::Uuid::new_v4().to_string()),
        };
        let status = if row.status.is_empty() {
            "active".to_string()
        } else {
            row.status
        };
        let renewal_value = match matched {
            Some((raw_map, orig))
                if row.renewal_date == orig.renewal_date
                    && raw_map.get("renewalDate").is_some_and(Value::is_string) =>
            {
                raw_map["renewalDate"].clone()
            }
            _ => Value::String(row.renewal_date),
        };
        let mut obj = row.extra;
        obj.insert(
            "id".into(),
            serde_json::to_value(id).map_err(|_| EditorError::WriteFailed)?,
        );
        obj.insert("name".into(), Value::String(row.name));
        obj.insert(
            "price".into(),
            serde_json::to_value(row.price).map_err(|_| EditorError::WriteFailed)?,
        );
        obj.insert(
            "currency".into(),
            Value::String(row.currency.to_ascii_uppercase()),
        );
        obj.insert("frequency".into(), Value::String(row.frequency));
        obj.insert("renewalDate".into(), renewal_value);
        obj.insert("status".into(), Value::String(status));
        ready.push(Value::Object(obj));
    }
    let bytes = serde_json::to_vec_pretty(&ready).map_err(|_| EditorError::WriteFailed)?;
    write_private_atomic(&path, &bytes).map_err(|_| EditorError::WriteFailed)?;
    load_editor(paths)
}

type DiskRow = (Map<String, Value>, EditorRow);

fn read_disk_rows(path: &Path) -> Result<Vec<DiskRow>, SourceError> {
    let raw_rows: Vec<Map<String, Value>> = read_json(path)?;
    raw_rows
        .into_iter()
        .enumerate()
        .map(|(index, raw)| {
            let row = parse_disk_row(&raw, index)?;
            Ok((raw, row))
        })
        .collect()
}

fn parse_disk_row(raw: &Map<String, Value>, index: usize) -> Result<EditorRow, SourceError> {
    let id = match raw.get("id") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(RowId::String(text.clone())),
        Some(Value::Number(number)) => Some(RowId::Number(number.clone())),
        _ => return Err(SourceError::Unreadable),
    };
    let name = match raw.get("name") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(SourceError::Unreadable),
    };
    let price = match raw.get("price") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => Some(number.as_f64().ok_or(SourceError::Unreadable)?),
        _ => return Err(SourceError::Unreadable),
    };
    let string_field = |key: &str| -> Result<String, SourceError> {
        match raw.get(key) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(text)) => Ok(text.clone()),
            _ => Err(SourceError::Unreadable),
        }
    };
    let currency = string_field("currency")?;
    let frequency = string_field("frequency")?;
    let raw_renewal = string_field("renewalDate")?;
    let renewal_date = match local_date(&raw_renewal) {
        Some(date) => date.format("%Y-%m-%d").to_string(),
        None => raw_renewal,
    };
    let raw_status = string_field("status")?;
    let status = if raw_status.is_empty() {
        "active".to_string()
    } else {
        raw_status
    };
    let mut extra = Map::new();
    for (key, value) in raw {
        if !matches!(
            key.as_str(),
            "id" | "name" | "price" | "currency" | "frequency" | "renewalDate" | "status"
        ) {
            extra.insert(key.clone(), value.clone());
        }
    }
    Ok(EditorRow {
        id,
        disk_index: Some(index),
        name,
        price,
        currency,
        frequency,
        renewal_date,
        status,
        extra,
    })
}

fn row_matches_disk(submitted: &EditorRow, orig: &EditorRow) -> bool {
    let submitted_status = if submitted.status.is_empty() {
        "active"
    } else {
        submitted.status.as_str()
    };
    let orig_status = if orig.status.is_empty() {
        "active"
    } else {
        orig.status.as_str()
    };
    submitted.id == orig.id
        && submitted.name == orig.name
        && submitted.price == orig.price
        && submitted.currency == orig.currency
        && submitted.frequency == orig.frequency
        && submitted.renewal_date == orig.renewal_date
        && submitted_status == orig_status
        && submitted.extra == orig.extra
}

fn validate_row(row: &EditorRow, index: usize) -> Result<(), EditorError> {
    let invalid = |field| Err(EditorError::Invalid { row: index, field });
    if row.name.trim().is_empty() {
        return invalid(RowField::Name);
    }
    let Some(price) = row.price else {
        return invalid(RowField::Price);
    };
    if !price.is_finite() || price < 0.0 {
        return invalid(RowField::Price);
    }
    if row.currency.len() != 3 || !row.currency.chars().all(|c| c.is_ascii_alphabetic()) {
        return invalid(RowField::Currency);
    }
    if !FREQUENCIES.contains(&row.frequency.as_str()) {
        return invalid(RowField::Frequency);
    }
    if local_date(&row.renewal_date).is_none() {
        return invalid(RowField::RenewalDate);
    }
    let status = if row.status.is_empty() {
        "active"
    } else {
        row.status.as_str()
    };
    if !STATUSES.contains(&status) {
        return invalid(RowField::Status);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use serde_json::json;

    // 2026-12-20 15:30 UTC, which is already 21 December in Brisbane.
    const NOW: i64 = 1_797_780_600;

    struct Home(TempDir, AppPaths);

    impl Home {
        fn new() -> Self {
            let dir = TempDir::new("spend");
            let paths = AppPaths::new(dir.path());
            std::fs::create_dir_all(paths.state_dir()).unwrap();
            std::fs::create_dir_all(paths.quota_hub_dir()).unwrap();
            let home = Self(dir, paths);
            std::fs::write(
                home.1.state_dir().join("rates.json"),
                json!({"rates":{"USD":1.0,"AUD":1.5}}).to_string(),
            )
            .unwrap();
            home
        }
        fn hub(&self, name: &str, value: serde_json::Value) {
            std::fs::write(self.1.quota_hub_dir().join(name), value.to_string()).unwrap();
        }
        fn local(&self, value: serde_json::Value) {
            std::fs::write(self.1.subscriptions(), value.to_string()).unwrap();
        }
        fn ledger(&self) -> PathBuf {
            let path = self.0.path().join("synthetic-ledger.db");
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute_batch(
                    "CREATE TABLE subscriptions (merchant TEXT PRIMARY KEY, account_tag TEXT, category TEXT,
                        cadence TEXT, amount REAL, currency TEXT, aud_monthly_equiv REAL, status TEXT,
                        next_or_end_date TEXT, last_seen_date TEXT);
                     INSERT INTO subscriptions VALUES
                        ('Synthetic VPN','personal','vpn_media','monthly',10,'AUD',10,'active','2026-12-24',NULL),
                        ('Synthetic SaaS','personal','ai_saas','monthly',20,'USD',31,'payment_failed','2026-12-01',NULL),
                        ('Synthetic Old','personal','other','monthly',99,'AUD',99,'cancelled','2026-12-22',NULL),
                        ('Synthetic Unknown','personal','other','yearly',NULL,NULL,NULL,'active',NULL,NULL);",
                )
                .unwrap();
            path
        }
        fn summary(&self) -> Result<SpendSummary, SourceError> {
            SubscriptionsAdapter::new(&self.1).summary(NOW)
        }
    }

    fn sub(
        name: &str,
        price: f64,
        currency: &str,
        frequency: &str,
        renewal: &str,
    ) -> serde_json::Value {
        json!({"name": name, "price": price, "currency": currency, "frequency": frequency,
               "renewalDate": renewal, "status": "active"})
    }

    #[test]
    fn totals_convert_every_cadence_to_aud() {
        let home = Home::new();
        home.local(json!([
            sub("Monthly", 10.0, "USD", "monthly", "2027-01-30T00:00:00Z"),
            sub("Yearly", 120.0, "AUD", "yearly", "2027-01-30T00:00:00Z"),
            sub("Weekly", 3.0, "AUD", "weekly", "2027-01-30T00:00:00Z"),
            sub("No rate", 500.0, "JPY", "monthly", "2027-01-30T00:00:00Z"),
            {"name": "Gone", "price": 50, "currency": "AUD", "frequency": "monthly", "status": "cancelled"}
        ]));
        let summary = home.summary().unwrap();
        assert_eq!(summary.source, SpendSource::LocalFile);
        assert_eq!(summary.active, 4);
        assert_eq!(summary.annual_aud, 180.0 + 120.0 + 156.0);
        assert_eq!(summary.monthly_aud, 38.0);
        assert_eq!(summary.unconverted, 1);
    }

    #[test]
    fn renewals_use_the_brisbane_calendar_and_a_seven_day_window() {
        let home = Home::new();
        home.local(json!([
            sub("Day 8", 1.0, "AUD", "monthly", "2026-12-28T14:00:00Z"),
            sub("Day 7", 1.0, "AUD", "monthly", "2026-12-28T13:59:59Z"),
            sub("Today", 1.0, "AUD", "monthly", "2026-12-20T14:00:00Z"),
            sub("Yesterday", 1.0, "AUD", "monthly", "2026-12-20T13:59:59Z"),
        ]));
        let due: Vec<_> = home
            .summary()
            .unwrap()
            .renewals
            .into_iter()
            .map(|r| (r.name, r.days_left))
            .collect();
        assert_eq!(due, [("Today".to_string(), 0), ("Day 7".to_string(), 7)]);
    }

    #[test]
    fn private_ledger_is_ignored_until_opted_in() {
        let home = Home::new();
        let ledger = home.ledger();
        assert_eq!(home.summary(), Err(SourceError::Missing));

        std::fs::write(
            home.1.settings(),
            json!({"life_ops_ledger_path": ledger}).to_string(),
        )
        .unwrap();
        let summary = home.summary().unwrap();
        assert_eq!(summary.source, SpendSource::LifeOps);
        assert_eq!(summary.active, 2);
        assert_eq!(summary.monthly_aud, 10.0);
        assert_eq!(summary.payment_failed, 1);
        assert_eq!(summary.unconverted, 1);
        assert_eq!(summary.renewals.len(), 1);
        assert_eq!(summary.renewals[0].name, "Synthetic VPN");
        assert_eq!(summary.renewals[0].days_left, 3);
    }

    #[test]
    fn ai_plan_prices_never_become_subscription_bills() {
        let home = Home::new();
        home.hub("fees.json", json!({"claude": {"amount": 100, "currency": "USD"}, "codex": {"amount": 0, "currency": "USD"}}));
        assert_eq!(home.summary(), Err(SourceError::Missing));
        home.local(json!([sub(
            "Only this",
            10.0,
            "AUD",
            "monthly",
            "2027-01-30T00:00:00Z"
        )]));
        assert_eq!(home.summary().unwrap().monthly_aud, 10.0);
    }

    #[test]
    fn broken_local_file_is_an_error_rather_than_a_silent_fallback() {
        let home = Home::new();
        home.hub(
            "fees.json",
            json!({"claude": {"amount": 100, "currency": "USD"}}),
        );
        std::fs::write(home.1.subscriptions(), "[{").unwrap();
        assert_eq!(home.summary(), Err(SourceError::Unreadable));
    }

    #[test]
    fn card_flags_renewals_and_failed_payments() {
        let home = Home::new();
        home.local(json!([sub(
            "Soon",
            10.0,
            "AUD",
            "monthly",
            "2026-12-24T00:00:00Z"
        )]));
        let reading = SubscriptionsAdapter::new(&home.1).read(NOW).unwrap();
        assert_eq!(reading.severity, Severity::Attention);
        let keys: Vec<_> = reading.metrics.iter().map(|m| m.key).collect();
        assert_eq!(
            keys,
            [
                "monthly_aud",
                "annual_aud",
                "renewals_7d",
                "active",
                "unconverted",
                "payment_failed"
            ]
        );
    }

    fn editor_row(name: &str) -> EditorRow {
        EditorRow {
            id: None,
            disk_index: None,
            name: name.into(),
            price: Some(12.0),
            currency: "aud".into(),
            frequency: "monthly".into(),
            renewal_date: "2027-01-30".into(),
            status: "active".into(),
            extra: Map::new(),
        }
    }

    #[test]
    fn invalid_file_is_never_overwritten() {
        let home = Home::new();
        std::fs::write(home.1.subscriptions(), "[{").unwrap();
        assert_eq!(load_editor(&home.1), Err(EditorError::Unreadable));
        assert_eq!(
            save_editor(&home.1, vec![editor_row("New")], "missing", false),
            Err(EditorError::Unreadable)
        );
        assert_eq!(
            std::fs::read_to_string(home.1.subscriptions()).unwrap(),
            "[{"
        );
    }

    #[test]
    fn changed_on_disk_is_refused() {
        let home = Home::new();
        home.local(json!([sub(
            "One",
            10.0,
            "AUD",
            "monthly",
            "2027-01-30T00:00:00Z"
        )]));
        let loaded = load_editor(&home.1).unwrap();
        home.local(json!([sub(
            "Two",
            11.0,
            "AUD",
            "monthly",
            "2027-01-30T00:00:00Z"
        )]));
        assert_eq!(
            save_editor(&home.1, loaded.rows, &loaded.fingerprint, false),
            Err(EditorError::Changed)
        );
        let text = std::fs::read_to_string(home.1.subscriptions()).unwrap();
        assert!(text.contains("Two"), "{text}");
        assert!(!text.contains("One") || text.contains("Two"));
    }

    #[test]
    fn unknown_fields_are_kept() {
        let home = Home::new();
        home.local(json!([{
            "name": "Keep",
            "price": 9,
            "currency": "AUD",
            "frequency": "monthly",
            "renewalDate": "2027-01-30",
            "status": "active",
            "paymentMethod": "synthetic-card",
            "note": "keep me"
        }]));
        let mut loaded = load_editor(&home.1).unwrap();
        assert_eq!(loaded.rows[0].extra["note"], "keep me");
        loaded.rows[0].price = Some(10.0);
        save_editor(&home.1, loaded.rows, &loaded.fingerprint, false).unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(home.1.subscriptions()).unwrap())
                .unwrap();
        assert_eq!(saved[0]["price"], 10.0);
        assert_eq!(saved[0]["note"], "keep me");
        assert_eq!(saved[0]["paymentMethod"], "synthetic-card");
        assert!(saved[0]["id"].as_str().is_some_and(|id| !id.is_empty()));
    }

    #[test]
    fn saved_file_is_mode_0600() {
        let home = Home::new();
        let saved = save_editor(&home.1, vec![editor_row("Mode")], "missing", false).unwrap();
        assert!(!saved.is_draft);
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(home.1.subscriptions())
                .unwrap()
                .permissions(),
        ) & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn validation_rejects_bad_rows_with_row_and_field() {
        let home = Home::new();
        let mut bad = editor_row("Ok");
        bad.name = "  ".into();
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::Name
            })
        );
        let mut bad = editor_row("Ok");
        bad.price = Some(f64::NAN);
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::Price
            })
        );
        let mut bad = editor_row("Ok");
        bad.price = Some(-1.0);
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::Price
            })
        );
        let mut bad = editor_row("Ok");
        bad.frequency = "sometimes".into();
        assert_eq!(
            save_editor(&home.1, vec![editor_row("Good"), bad], "missing", false),
            Err(EditorError::Invalid {
                row: 1,
                field: RowField::Frequency
            })
        );
        let mut bad = editor_row("Ok");
        bad.currency = "AUDD".into();
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::Currency
            })
        );
        let mut bad = editor_row("Ok");
        bad.renewal_date = "2027-13-40".into();
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::RenewalDate
            })
        );
        let mut bad = editor_row("Ok");
        bad.status = "bogus".into();
        assert_eq!(
            save_editor(&home.1, vec![bad], "missing", false),
            Err(EditorError::Invalid {
                row: 0,
                field: RowField::Status
            })
        );
        assert!(!home.1.subscriptions().exists());
    }

    #[test]
    fn first_use_draft_is_not_saved_by_itself() {
        let home = Home::new();
        home.hub(
            "fees.json",
            json!({"claude": {"amount": 20, "currency": "USD"}}),
        );
        let draft = load_editor(&home.1).unwrap();
        assert!(draft.is_draft);
        assert!(!draft.replaces_ledger);
        assert_eq!(draft.fingerprint, "missing");
        assert!(draft.rows.is_empty());
        assert_eq!(
            save_editor(&home.1, draft.rows, &draft.fingerprint, false),
            Err(EditorError::EmptyInitialList)
        );
        assert!(!home.1.subscriptions().exists());
    }

    #[test]
    fn handwritten_null_renewal_and_numeric_id_are_accepted_and_numeric_id_stays() {
        let home = Home::new();
        home.local(json!([{
            "id": 42,
            "name": "Legacy",
            "price": 10,
            "currency": "AUD",
            "frequency": "monthly",
            "renewalDate": null,
            "status": "active"
        }]));
        let mut loaded = load_editor(&home.1).unwrap();
        assert_eq!(loaded.rows.len(), 1);
        assert_eq!(loaded.rows[0].id, Some(RowId::Number(42.into())));
        assert_eq!(loaded.rows[0].renewal_date, "");

        loaded.rows[0].price = Some(15.5);
        loaded.rows[0].renewal_date = "2027-02-01".into();
        save_editor(&home.1, loaded.rows, &loaded.fingerprint, false).unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(home.1.subscriptions()).unwrap())
                .unwrap();
        assert_eq!(saved[0]["id"], json!(42));
        assert_eq!(saved[0]["price"], json!(15.5));
        assert_eq!(saved[0]["renewalDate"], json!("2027-02-01"));
    }

    #[test]
    fn untouched_invalid_old_row_does_not_block_saving_another_row() {
        let home = Home::new();
        let original = json!({
            "id": 7,
            "name": "Old row",
            "price": null,
            "currency": "AUD",
            "frequency": "biweekly",
            "renewalDate": null,
            "status": "cancelled",
            "custom": "kept"
        });
        home.local(json!([original]));
        let mut loaded = load_editor(&home.1).unwrap();
        loaded.rows.push(editor_row("Fresh"));
        save_editor(&home.1, loaded.rows, &loaded.fingerprint, false).unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(home.1.subscriptions()).unwrap())
                .unwrap();
        assert_eq!(saved.as_array().unwrap().len(), 2);
        assert_eq!(saved[0], original);
        assert_eq!(saved[1]["name"], "Fresh");
    }

    #[test]
    fn first_save_refuses_empty_list_but_emptying_existing_file_is_allowed() {
        let home = Home::new();
        assert_eq!(
            save_editor(&home.1, vec![], "missing", false),
            Err(EditorError::EmptyInitialList)
        );
        assert!(!home.1.subscriptions().exists());

        let saved = save_editor(&home.1, vec![editor_row("One")], "missing", false).unwrap();
        let emptied = save_editor(&home.1, vec![], &saved.fingerprint, false).unwrap();
        assert!(emptied.rows.is_empty());
        assert_eq!(
            std::fs::read_to_string(home.1.subscriptions())
                .unwrap()
                .trim(),
            "[]"
        );
    }

    #[test]
    fn first_save_requires_confirmation_when_ledger_is_opted_in_without_reading_it() {
        let home = Home::new();
        // Point at a path that does not exist (and cannot be read) to prove the ledger is never opened.
        let untouched_ledger = home.0.path().join("never-opened/ledger.db");
        std::fs::write(
            home.1.settings(),
            json!({"life_ops_ledger_path": untouched_ledger}).to_string(),
        )
        .unwrap();

        let draft = load_editor(&home.1).unwrap();
        assert!(draft.is_draft);
        assert!(draft.replaces_ledger);

        assert_eq!(
            save_editor(&home.1, vec![editor_row("One")], &draft.fingerprint, false),
            Err(EditorError::ConfirmReplaceLedger)
        );
        assert!(!home.1.subscriptions().exists());

        let saved =
            save_editor(&home.1, vec![editor_row("One")], &draft.fingerprint, true).unwrap();
        assert!(!saved.is_draft);
        assert!(!saved.replaces_ledger);
        assert!(home.1.subscriptions().exists());
    }

    #[test]
    fn editor_converts_utc_renewal_date_to_brisbane_and_keeps_untouched_value_on_disk() {
        let home = Home::new();
        // 2026-12-20 14:00:00Z is 2026-12-21 00:00:00 in Brisbane (UTC+10).
        let raw_ts = "2026-12-20T14:00:00Z";
        home.local(json!([sub("Boundary", 10.0, "AUD", "monthly", raw_ts)]));

        let summary = home.summary().unwrap();
        assert_eq!(summary.renewals.len(), 1);
        assert_eq!(summary.renewals[0].date.to_string(), "2026-12-21");

        let mut loaded = load_editor(&home.1).unwrap();
        assert_eq!(loaded.rows[0].renewal_date, "2026-12-21");

        // Adding a second row without touching the first keeps the original timestamp on disk.
        loaded.rows.push(editor_row("Second"));
        save_editor(&home.1, loaded.rows, &loaded.fingerprint, false).unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(home.1.subscriptions()).unwrap())
                .unwrap();
        assert_eq!(saved[0]["renewalDate"], raw_ts);
    }

    #[test]
    fn saved_budget_limit_is_returned_without_subscriptions_file() {
        let home = Home::new();
        home.hub(
            "fees.json",
            json!({"claude": {"amount": 20, "currency": "USD"}}),
        );
        std::fs::write(
            home.1.settings(),
            json!({"monthly_budget_aud": 180.0}).to_string(),
        )
        .unwrap();

        let adapter = SubscriptionsAdapter::new(&home.1);
        assert_eq!(adapter.summary(NOW), Err(SourceError::Missing));
        let without_summary = adapter.budget_status(None);
        assert_eq!(without_summary.limit_aud, Some(180.0));
        assert_eq!(without_summary.assessment, None);
    }

    #[test]
    fn local_subscriptions_do_not_expire_after_45_days_while_other_sources_do() {
        use crate::today::{TodayKind, top_three};
        use crate::{Freshness, Registry};

        // 1. Local subscriptions.json older than 45 days stays Live and keeps BudgetAlert.
        let home = Home::new();
        home.local(json!([sub("Stable", 90.0, "AUD", "monthly", "2027-06-01")]));
        std::fs::write(
            home.1.settings(),
            json!({"monthly_budget_aud": 100.0}).to_string(),
        )
        .unwrap();
        let future_now = modified_at(&home.1.subscriptions()).unwrap() + 46 * 86_400;
        let mut reg = Registry::default();
        reg.register(SubscriptionsAdapter::new(&home.1));
        let cards = reg.collect(future_now);
        assert_eq!(cards[0].freshness, Freshness::Live);
        assert_eq!(
            top_three(&cards)
                .into_iter()
                .map(|i| i.kind)
                .collect::<Vec<_>>(),
            vec![TodayKind::BudgetAlert]
        );

        // An opted-in ledger older than 45 days still becomes stale.
        let ledger_home = Home::new();
        let ledger = ledger_home.ledger();
        std::fs::write(
            ledger_home.1.settings(),
            json!({"life_ops_ledger_path": ledger}).to_string(),
        )
        .unwrap();
        let ledger_future = modified_at(&ledger).unwrap() + 46 * 86_400;
        let mut reg = Registry::default();
        reg.register(SubscriptionsAdapter::new(&ledger_home.1));
        let cards = reg.collect(ledger_future);
        assert_eq!(cards[0].freshness, Freshness::Stale);
    }

    #[test]
    fn budget_uses_the_local_total_and_flags_unconverted() {
        let home = Home::new();
        home.local(json!([
            sub("Local", 80.0, "AUD", "monthly", "2027-01-30T00:00:00Z"),
            sub("No rate", 10.0, "JPY", "monthly", "2027-01-30T00:00:00Z")
        ]));
        std::fs::write(
            home.1.settings(),
            json!({"monthly_budget_aud": 100.0, "keep": 1}).to_string(),
        )
        .unwrap();
        let adapter = SubscriptionsAdapter::new(&home.1);
        let summary = adapter.summary(NOW).unwrap();
        let status = adapter.budget_status(Some(&summary));
        assert_eq!(status.limit_aud, Some(100.0));
        let view = status.assessment.unwrap();
        assert_eq!(view.used_pct, 80.0);
        assert_eq!(view.state, crate::budget::BudgetState::Close);
        assert!(view.at_least);
        let reading = adapter.read(NOW).unwrap();
        assert_eq!(reading.severity, Severity::Attention);
        assert_eq!(
            reading
                .metrics
                .iter()
                .find(|m| m.key == "budget_used_pct")
                .map(|m| m.value),
            Some(80.0)
        );
    }
}
