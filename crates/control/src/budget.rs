//! Optional monthly spend limit. Lives in `settings.json` and never drops
//! keys that HengentOS does not own.

use crate::SourceError;
use crate::private_write::write_private_atomic;
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;

pub const CLOSE_PCT: f64 = 80.0;
const LIMIT_KEY: &str = "monthly_budget_aud";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetState {
    Ok,
    Close,
    Over,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BudgetView {
    pub limit_aud: f64,
    pub spent_aud: f64,
    pub used_pct: f64,
    pub state: BudgetState,
    /// True when some subscriptions had no exchange rate, so the total is a floor.
    pub at_least: bool,
}

/// The saved limit stays visible even before `subscriptions.json` exists,
/// while the alert assessment only runs against a full `subscriptions.json` total.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct BudgetStatus {
    pub limit_aud: Option<f64>,
    pub assessment: Option<BudgetView>,
}

pub fn load_limit(settings: &Path) -> Option<f64> {
    let map = read_settings(settings).ok()?;
    limit_from_map(&map)
}

pub fn save_limit(settings: &Path, limit: Option<f64>) -> Result<(), SourceError> {
    if let Some(limit) = limit
        && (!limit.is_finite() || limit < 0.0)
    {
        return Err(SourceError::Unreadable);
    }
    let mut map = match read_settings(settings) {
        Ok(map) => map,
        Err(SourceError::Missing) => Map::new(),
        Err(err) => return Err(err),
    };
    match limit {
        Some(limit) => {
            map.insert(LIMIT_KEY.into(), Value::from(limit));
        }
        None => {
            map.remove(LIMIT_KEY);
        }
    }
    let bytes =
        serde_json::to_vec_pretty(&Value::Object(map)).map_err(|_| SourceError::Unreadable)?;
    write_private_atomic(settings, &bytes).map_err(|_| SourceError::Unreadable)
}

pub fn assess(limit: f64, spent: f64, unconverted: usize) -> Option<BudgetView> {
    if !limit.is_finite() || limit < 0.0 || !spent.is_finite() {
        return None;
    }
    let used_pct = if limit == 0.0 {
        if spent > 0.0 { 101.0 } else { 0.0 }
    } else {
        spent / limit * 100.0
    };
    let state = if used_pct > 100.0 {
        BudgetState::Over
    } else if used_pct >= CLOSE_PCT {
        BudgetState::Close
    } else {
        BudgetState::Ok
    };
    Some(BudgetView {
        limit_aud: limit,
        spent_aud: spent,
        used_pct,
        state,
        at_least: unconverted > 0,
    })
}

fn read_settings(path: &Path) -> Result<Map<String, Value>, SourceError> {
    let text = std::fs::read_to_string(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => SourceError::Missing,
        _ => SourceError::Unreadable,
    })?;
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(SourceError::Unreadable),
    }
}

fn limit_from_map(map: &Map<String, Value>) -> Option<f64> {
    map.get(LIMIT_KEY)
        .and_then(Value::as_f64)
        .filter(|limit| limit.is_finite() && *limit >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use serde_json::json;

    fn settings_path(dir: &TempDir) -> std::path::PathBuf {
        dir.path().join("settings.json")
    }

    #[test]
    fn percents_match_the_alert_bands() {
        assert_eq!(assess(100.0, 79.0, 0).unwrap().state, BudgetState::Ok);
        assert_eq!(assess(100.0, 80.0, 0).unwrap().state, BudgetState::Close);
        assert_eq!(assess(100.0, 100.0, 0).unwrap().state, BudgetState::Close);
        assert_eq!(assess(100.0, 100.1, 0).unwrap().state, BudgetState::Over);
        assert!(assess(100.0, 80.0, 1).unwrap().at_least);
        assert!(!assess(100.0, 80.0, 0).unwrap().at_least);
    }

    #[test]
    fn saving_a_limit_keeps_the_other_settings() {
        let dir = TempDir::new("budget");
        let path = settings_path(&dir);
        std::fs::write(
            &path,
            json!({"life_ops_ledger_path": "/synthetic/ledger.db", "keep": true}).to_string(),
        )
        .unwrap();
        save_limit(&path, Some(250.0)).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["monthly_budget_aud"], 250.0);
        assert_eq!(saved["life_ops_ledger_path"], "/synthetic/ledger.db");
        assert_eq!(saved["keep"], true);
        assert_eq!(load_limit(&path), Some(250.0));
        save_limit(&path, None).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved.get("monthly_budget_aud").is_none());
        assert_eq!(saved["keep"], true);
    }

    #[test]
    fn a_broken_settings_file_is_never_overwritten() {
        let dir = TempDir::new("budget-bad");
        let path = settings_path(&dir);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(save_limit(&path, Some(10.0)), Err(SourceError::Unreadable));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }
}
