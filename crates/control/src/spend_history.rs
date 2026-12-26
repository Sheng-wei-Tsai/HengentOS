//! One spend record per local calendar month. Past months stay as written.

use crate::SourceError;

use crate::private_write::write_private_atomic;
use crate::subscriptions::{SpendSource, SpendSummary, calendar};
use learnforge_core::AppPaths;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonthRecord {
    /// `YYYY-MM` on the local calendar.
    pub month: String,
    pub subscriptions_aud: f64,
    pub unconverted: usize,
    /// Estimate of what the same AI use would cost at API prices. Never added to spend.
    pub api_equivalent_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
struct HistoryFile {
    #[serde(default)]
    months: Vec<MonthRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpendHistory {
    pub months: Vec<MonthRecord>,
    /// True until a second month has been recorded.
    pub just_started: bool,
}

impl Default for SpendHistory {
    fn default() -> Self {
        Self {
            months: Vec::new(),
            just_started: true,
        }
    }
}

pub fn load_history(path: &Path) -> Result<SpendHistory, SourceError> {
    let file = read_file(path)?;
    Ok(view(file.months))
}

/// Records the current month only when the source is `subscriptions.json`.
/// A second call with the same numbers leaves the file unchanged.
pub fn record_month(
    paths: &AppPaths,
    summary: &SpendSummary,
    now: i64,
) -> Result<SpendHistory, SourceError> {
    record_in_zone(paths, summary, now, calendar())
}

fn record_in_zone(
    paths: &AppPaths,
    summary: &SpendSummary,
    now: i64,
    zone: learnforge_core::TimeZone,
) -> Result<SpendHistory, SourceError> {
    let path = paths.spend_history();
    if summary.source != SpendSource::LocalFile {
        return load_history(&path).or_else(|err| {
            if err == SourceError::Missing {
                Ok(view(Vec::new()))
            } else {
                Err(err)
            }
        });
    }
    let month = month_key(now, zone).ok_or(SourceError::Unreadable)?;
    let mut file = match read_file(&path) {
        Ok(file) => file,
        Err(SourceError::Missing) => HistoryFile::default(),
        Err(err) => return Err(err),
    };
    // A westward zone change may temporarily return to a closed month.
    if file.months.iter().any(|row| row.month > month) {
        return Ok(view(file.months));
    }
    let record = MonthRecord {
        month: month.clone(),
        subscriptions_aud: summary.monthly_aud,
        unconverted: summary.unconverted,
        api_equivalent_usd: None,
    };
    if let Some(existing) = file.months.iter_mut().find(|row| row.month == month) {
        *existing = record;
    } else {
        file.months.push(record);
        file.months.sort_by(|a, b| a.month.cmp(&b.month));
    }
    let bytes = serde_json::to_vec_pretty(&file).map_err(|_| SourceError::Unreadable)?;
    if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
        write_private_atomic(&path, &bytes).map_err(|_| SourceError::Unreadable)?;
    }
    Ok(view(file.months))
}

fn view(months: Vec<MonthRecord>) -> SpendHistory {
    SpendHistory {
        just_started: months.len() < 2,
        months,
    }
}

fn read_file(path: &Path) -> Result<HistoryFile, SourceError> {
    let text = std::fs::read_to_string(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => SourceError::Missing,
        _ => SourceError::Unreadable,
    })?;
    serde_json::from_str(&text).map_err(|_| SourceError::Unreadable)
}

fn month_key(now: i64, zone: learnforge_core::TimeZone) -> Option<String> {
    let today = chrono::DateTime::from_timestamp(now, 0)?
        .with_timezone(&zone)
        .date_naive();
    Some(today.format("%Y-%m").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subscriptions::SubscriptionsAdapter;
    use crate::test_support::TempDir;
    use serde_json::json;

    // 2026-12-20 15:30 UTC, already 21 December in Brisbane.
    const NOW: i64 = 1_797_780_600;
    // 2026-12-31 13:50 UTC, still 31 December in Brisbane.
    const DEC_31_BRISBANE: i64 = 1_798_725_000;
    // 2026-12-31 14:50 UTC, already 1 January in Brisbane.
    const JAN_1_BRISBANE: i64 = 1_798_728_600;

    struct Home {
        _dir: TempDir,
        paths: AppPaths,
    }

    impl Home {
        fn new() -> Self {
            let dir = TempDir::new("history");
            let paths = AppPaths::new(dir.path());
            std::fs::create_dir_all(paths.state_dir()).unwrap();
            std::fs::create_dir_all(paths.quota_hub_dir()).unwrap();
            std::fs::write(
                paths.quota_hub_dir().join("rates.json"),
                json!({"rates": {"USD": 1.0, "AUD": 1.5}}).to_string(),
            )
            .unwrap();
            std::fs::write(
                paths.quota_hub_dir().join("dashboard.json"),
                json!({"at": NOW, "periods": {"30": {"byProvider": {"claude": 40.0}}}}).to_string(),
            )
            .unwrap();
            std::fs::write(
                paths.subscriptions(),
                json!([{
                    "name": "Example",
                    "price": 10,
                    "currency": "AUD",
                    "frequency": "monthly",
                    "renewalDate": "2027-01-30",
                    "status": "active"
                }])
                .to_string(),
            )
            .unwrap();
            Self { _dir: dir, paths }
        }

        fn summary(&self, now: i64) -> SpendSummary {
            SubscriptionsAdapter::new(&self.paths).summary(now).unwrap()
        }
    }

    #[test]
    fn recording_twice_changes_nothing() {
        let home = Home::new();
        let summary = home.summary(NOW);
        record_month(&home.paths, &summary, NOW).unwrap();
        let first = std::fs::read(home.paths.spend_history()).unwrap();
        record_month(&home.paths, &summary, NOW).unwrap();
        let second = std::fs::read(home.paths.spend_history()).unwrap();
        assert_eq!(first, second);
        let history = load_history(&home.paths.spend_history()).unwrap();
        assert_eq!(history.months.len(), 1);
        assert!(history.just_started);
        assert_eq!(history.months[0].subscriptions_aud, 10.0);
        assert_eq!(history.months[0].api_equivalent_usd, None);
        assert_ne!(
            history.months[0].subscriptions_aud,
            10.0 + 40.0,
            "the estimate is never added to spend"
        );
    }

    #[test]
    fn past_months_are_never_changed() {
        let home = Home::new();
        record_month(&home.paths, &home.summary(NOW), NOW).unwrap();
        let mut file: HistoryFile =
            serde_json::from_str(&std::fs::read_to_string(home.paths.spend_history()).unwrap())
                .unwrap();
        file.months[0].subscriptions_aud = 99.0;
        std::fs::write(
            home.paths.spend_history(),
            serde_json::to_vec_pretty(&file).unwrap(),
        )
        .unwrap();

        std::fs::write(
            home.paths.subscriptions(),
            json!([{
                "name": "Example",
                "price": 20,
                "currency": "AUD",
                "frequency": "monthly",
                "renewalDate": "2027-01-30",
                "status": "active"
            }])
            .to_string(),
        )
        .unwrap();
        let history =
            record_month(&home.paths, &home.summary(JAN_1_BRISBANE), JAN_1_BRISBANE).unwrap();
        assert_eq!(history.months.len(), 2);
        assert!(!history.just_started);
        assert_eq!(history.months[0].month, "2026-12");
        assert_eq!(history.months[0].subscriptions_aud, 99.0);
        assert_eq!(history.months[1].month, "2027-01");
        assert_eq!(history.months[1].subscriptions_aud, 20.0);
    }

    #[test]
    fn month_boundary_follows_brisbane() {
        assert_eq!(
            month_key(DEC_31_BRISBANE, calendar()).as_deref(),
            Some("2026-12")
        );
        assert_eq!(
            month_key(JAN_1_BRISBANE, calendar()).as_deref(),
            Some("2027-01")
        );
        let home = Home::new();
        record_month(&home.paths, &home.summary(DEC_31_BRISBANE), DEC_31_BRISBANE).unwrap();
        record_month(&home.paths, &home.summary(JAN_1_BRISBANE), JAN_1_BRISBANE).unwrap();
        let history = load_history(&home.paths.spend_history()).unwrap();
        assert_eq!(
            history
                .months
                .iter()
                .map(|m| m.month.as_str())
                .collect::<Vec<_>>(),
            ["2026-12", "2027-01"]
        );
    }

    #[test]
    fn zone_change_cannot_reopen_a_closed_month() {
        let home = Home::new();
        let mut summary = home.summary(NOW);
        record_month(&home.paths, &summary, NOW).unwrap();
        record_month(&home.paths, &summary, JAN_1_BRISBANE).unwrap();
        let before = std::fs::read(home.paths.spend_history()).unwrap();
        summary.monthly_aud += 5.0;
        // Same instant on a calendar west of the original month boundary.
        record_in_zone(
            &home.paths,
            &summary,
            JAN_1_BRISBANE,
            "America/New_York".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(std::fs::read(home.paths.spend_history()).unwrap(), before);
    }

    #[test]
    fn a_partial_ai_plans_source_is_not_recorded() {
        let home = Home::new();
        std::fs::remove_file(home.paths.subscriptions()).unwrap();
        std::fs::write(
            home.paths.quota_hub_dir().join("fees.json"),
            json!({"claude": {"amount": 100, "currency": "USD"}}).to_string(),
        )
        .unwrap();
        assert_eq!(
            SubscriptionsAdapter::new(&home.paths).summary(NOW),
            Err(SourceError::Missing)
        );
        assert!(!home.paths.spend_history().exists());
    }

    #[test]
    fn earlier_months_are_not_invented() {
        let home = Home::new();
        let history = record_month(&home.paths, &home.summary(NOW), NOW).unwrap();
        assert_eq!(history.months.len(), 1);
        assert_eq!(history.months[0].month, "2026-12");
    }
}
