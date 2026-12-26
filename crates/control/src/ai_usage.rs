//! CodexBar quotas are read on explicit refresh only. Store numeric windows,
//! never raw provider output, account labels or credentials.
use crate::command::{CommandRunner, CommandSpec};
use crate::private_write::write_private_atomic;
use chrono::DateTime;
use serde_json::Value;

use crate::{Metric, ModuleAdapter, ModuleId, ModuleReading, Severity, SourceError, Unit};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A stale reading may be displayed but must not guide routing.
const QUOTA_MAX_AGE_SECS: i64 = 15 * 60;
/// Same cut-off as agent-router.
pub const QUOTA_EXHAUSTED_PCT: f64 = 97.0;
const QUOTA_WARN_PCT: f64 = 80.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentQuota {
    pub agent: String,
    /// Highest share used across the windows still running.
    pub used_pct: f64,
    pub window_minutes: i64,
    pub resets_at: Option<i64>,
    pub updated_at: i64,
    pub stale: bool,
}

/// Units of each currency per US dollar.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Rates {
    #[serde(default)]
    rates: BTreeMap<String, f64>,
}

impl Rates {
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        if from == to {
            return Some(amount);
        }
        let rate = |code: &str| self.rates.get(code).copied().filter(|r| *r > 0.0);
        Some(amount / rate(from)? * rate(to)?)
    }
}

/// Display name for a provider id, where `codex2` is a second Codex account.
pub fn agent_name(id: &str) -> Option<String> {
    let base = id.trim_end_matches(|c: char| c.is_ascii_digit());
    let name = match base {
        "claude" => "Claude",
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        "cursor" => "Grok Build",
        "grok" => "xAI Grok",
        "copilot" => "Copilot",
        "gemini" => "Gemini",
        _ => return None,
    };
    let suffix = &id[base.len()..];
    Some(if suffix.is_empty() {
        name.to_string()
    } else {
        format!("{name} {suffix}")
    })
}

const CACHE_FILE: &str = "codexbar-quotas.json";

#[derive(Serialize, Deserialize)]
struct Entry {
    at: i64,
    // Percent used, duration in minutes (0 when unknown), reset epoch (0 when absent).
    windows: Vec<(f64, i64, i64)>,
}

type Entries = BTreeMap<String, Entry>;

/// Fixed locations only, including the macOS app when no CLI link was installed.
pub fn codexbar_binary(home: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bundled = PathBuf::from("/Applications/CodexBar.app/Contents/Helpers/CodexBarCLI");
    [
        home.join(".local/bin/codexbar"),
        bundled.clone(),
        "/opt/homebrew/bin/codexbar".into(),
        "/usr/local/bin/codexbar".into(),
    ]
    .into_iter()
    .find(|p| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
    .unwrap_or(bundled)
}

fn timestamp(value: &Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}

fn window(value: &Value) -> Option<(f64, i64, i64)> {
    let used = value["usedPercent"].as_f64()?;
    if !(0.0..=100.0).contains(&used) {
        return None;
    }
    let reset = if value["resetsAt"].is_null() {
        0
    } else {
        timestamp(&value["resetsAt"])?
    };
    Some((
        used,
        value["windowMinutes"].as_i64().unwrap_or(0).max(0),
        reset,
    ))
}

fn parse_usage(text: &str, now: i64) -> Result<Entries, SourceError> {
    let providers: Vec<Value> = serde_json::from_str(text).map_err(|_| SourceError::Unreadable)?;
    let mut entries = Entries::new();
    for item in providers {
        let Some(id) = item["provider"].as_str() else {
            continue;
        };
        if !item["error"].is_null() || agent_name(id).is_none() {
            continue;
        }
        let usage = &item["usage"];
        let at = match &usage["updatedAt"] {
            Value::Null => now,
            value => match timestamp(value) {
                Some(t) if t <= now + 60 => t.min(now),
                _ => continue,
            },
        };
        let mut windows: Vec<_> = ["primary", "secondary", "tertiary"]
            .iter()
            .filter_map(|key| window(&usage[*key]))
            .collect();
        // Antigravity can expose its short-term Gemini cap only in extraRateWindows.
        if let Some(extra) = usage["extraRateWindows"].as_array() {
            windows.extend(extra.iter().filter_map(|entry| window(&entry["window"])));
        }
        if windows.is_empty() {
            continue;
        }
        // Never persist a provider's email, account label or other free-form strings.
        let mut key = id.to_owned();
        for i in 2.. {
            if !entries.contains_key(&key) {
                break;
            }
            key = format!("{id}{i}");
        }
        entries.insert(key, Entry { at, windows });
    }
    Ok(entries)
}

/// Only called by the visible desktop window on a user-initiated refresh.
/// No --provider all: respect providers enabled in the user's CodexBar settings.
pub fn refresh_quotas(
    runner: &dyn CommandRunner,
    binary: &Path,
    dir: &Path,
    now: i64,
) -> Result<Vec<AgentQuota>, SourceError> {
    let output = runner.run(&CommandSpec::new(
        binary,
        &["usage", "--json", "--no-credits"],
        60,
    ))?;
    let entries = parse_usage(&output.stdout, now)?;
    let quotas = summarize(&entries, now);
    // A partial result can include valid providers alongside an error. A total
    // failure must never erase the last available reading or renew its timestamp.
    if quotas.is_empty() {
        return Err(SourceError::Missing);
    }
    let bytes = serde_json::to_vec(&entries).map_err(|_| SourceError::Unreadable)?;
    write_private_atomic(&dir.join(CACHE_FILE), &bytes).map_err(|_| SourceError::Unreadable)?;
    Ok(quotas)
}

pub fn load_quotas(dir: &Path, now: i64) -> Result<Vec<AgentQuota>, SourceError> {
    let entries: Entries = read_json(&dir.join(CACHE_FILE))?;
    Ok(summarize(&entries, now))
}

fn summarize(entries: &Entries, now: i64) -> Vec<AgentQuota> {
    entries
        .iter()
        .filter_map(|(id, entry)| {
            if entry.at <= 0 || entry.at > now {
                return None;
            }
            let agent = agent_name(id)?;
            let &(used_pct, window_minutes, reset) = entry
                .windows
                .iter()
                .filter(|(pct, minutes, reset)| {
                    (0.0..=100.0).contains(pct) && *minutes >= 0 && (*reset == 0 || *reset > now)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some(AgentQuota {
                agent,
                used_pct,
                window_minutes,
                resets_at: (reset > 0).then_some(reset),
                updated_at: entry.at,
                stale: now - entry.at > QUOTA_MAX_AGE_SECS,
            })
        })
        .collect()
}

/// The agent with the most room left now. `None` if every reading is old or
/// every plan is used up.
pub fn best_agent(quotas: &[AgentQuota]) -> Option<&AgentQuota> {
    quotas
        .iter()
        .filter(|quota| !quota.stale && quota.used_pct < QUOTA_EXHAUSTED_PCT)
        .min_by(|a, b| a.used_pct.total_cmp(&b.used_pct))
}

/// No usable file means no rates, so foreign amounts count as unconverted.
pub fn load_rates(dir: &Path) -> Rates {
    read_json(&dir.join("rates.json")).unwrap_or_default()
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, SourceError> {
    let text = std::fs::read_to_string(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => SourceError::Missing,
        _ => SourceError::Unreadable,
    })?;
    serde_json::from_str(&text).map_err(|_| SourceError::Unreadable)
}

pub struct AiUsageAdapter {
    dir: PathBuf,
}

impl AiUsageAdapter {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

impl ModuleAdapter for AiUsageAdapter {
    fn module(&self) -> ModuleId {
        ModuleId::AiUsage
    }
    fn max_age_secs(&self) -> Option<i64> {
        Some(QUOTA_MAX_AGE_SECS)
    }
    fn read(&self, now: i64) -> Result<ModuleReading, SourceError> {
        let all = load_quotas(&self.dir, now)?;
        let updated_at = all
            .iter()
            .map(|q| q.updated_at)
            .max()
            .ok_or(SourceError::Missing)?;
        let mut current: Vec<_> = all.iter().filter(|q| !q.stale).collect();
        if current.is_empty() {
            // The registry marks this card stale; the last known numbers still help.
            current = all.iter().collect();
        }
        let peak = current
            .iter()
            .max_by(|a, b| a.used_pct.total_cmp(&b.used_pct))
            .ok_or(SourceError::Missing)?;
        let exhausted = current
            .iter()
            .filter(|q| q.used_pct >= QUOTA_EXHAUSTED_PCT)
            .count();
        Ok(ModuleReading {
            updated_at,
            severity: if exhausted > 0 {
                Severity::Critical
            } else if peak.used_pct >= QUOTA_WARN_PCT {
                Severity::Attention
            } else {
                Severity::Ok
            },
            metrics: vec![
                Metric::new("peak_used_pct", peak.used_pct, Unit::Percent),
                Metric::count("agents_exhausted", exhausted),
                Metric::count("agents_reporting", current.len()),
            ],
            focus: Some(peak.agent.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000;

    fn cache(files: &[(&str, serde_json::Value)]) -> TempDir {
        let dir = TempDir::new("usage");
        for (name, value) in files {
            std::fs::write(dir.path().join(name), value.to_string()).unwrap();
        }
        dir
    }

    #[test]
    fn best_agent_has_the_most_room_in_a_recent_reading() {
        let quota = |agent: &str, used_pct, stale| AgentQuota {
            agent: agent.into(),
            used_pct,
            window_minutes: 300,
            resets_at: None,
            updated_at: NOW,
            stale,
        };
        let mut quotas = vec![
            quota("A", 99.0, false),
            quota("B", 0.0, true),
            quota("C", 40.0, false),
            quota("D", 24.0, false),
        ];
        assert_eq!(best_agent(&quotas).unwrap().agent, "D");
        quotas.truncate(2);
        assert_eq!(best_agent(&quotas), None, "used up or out of date");
    }

    #[test]
    fn quota_is_the_fullest_window_still_running() {
        let dir = cache(&[(
            CACHE_FILE,
            json!({
                "claude": {"at": NOW - 60, "windows": [[99.0, 300, NOW - 1], [42.0, 300, NOW + 600], [61.5, 10080, NOW + 9000]]},
                "codex2": {"at": NOW - 901, "windows": [[10, 300, 0]]},
                "grok": {"at": NOW, "windows": [[100.0, 300, NOW - 1]]},
                "/Users/fakeuser": {"at": NOW, "windows": [[50, 300, 0]]}
            }),
        )]);
        let quotas = load_quotas(dir.path(), NOW).unwrap();
        assert_eq!(
            quotas.len(),
            2,
            "agents with no running window and odd keys are dropped"
        );
        assert_eq!(quotas[0].agent, "Claude");
        assert_eq!(quotas[0].used_pct, 61.5);
        assert_eq!(quotas[0].window_minutes, 10080);
        assert_eq!(quotas[0].resets_at, Some(NOW + 9000));
        assert!(!quotas[0].stale);
        assert_eq!(quotas[1].agent, "Codex 2");
        assert_eq!(quotas[1].resets_at, None);
        assert!(quotas[1].stale);
    }

    #[test]
    fn stale_agents_do_not_raise_or_calm_the_card() {
        let dir = cache(&[(
            CACHE_FILE,
            json!({
                "claude": {"at": NOW - 5000, "windows": [[99.0, 300, NOW + 600]]},
                "codex": {"at": NOW - 10, "windows": [[81.0, 300, NOW + 600]]}
            }),
        )]);
        let reading = AiUsageAdapter::new(dir.path().into()).read(NOW).unwrap();
        assert_eq!(reading.severity, Severity::Attention);
        assert_eq!(reading.updated_at, NOW - 10);
        assert_eq!(reading.focus.as_deref(), Some("Codex"));
        let get = |key| reading.metrics.iter().find(|m| m.key == key).unwrap().value;
        assert_eq!(get("peak_used_pct"), 81.0);
        assert_eq!(get("agents_exhausted"), 0.0);
        assert_eq!(get("agents_reporting"), 1.0);
    }

    #[test]
    fn exhausted_agent_is_critical() {
        let dir = cache(&[(
            CACHE_FILE,
            json!({"claude": {"at": NOW, "windows": [[97.0, 300, NOW + 600]]}}),
        )]);
        let reading = AiUsageAdapter::new(dir.path().into()).read(NOW).unwrap();
        assert_eq!(reading.severity, Severity::Critical);
    }

    #[test]
    fn missing_and_malformed_files_are_told_apart() {
        let empty = cache(&[]);
        assert_eq!(load_quotas(empty.path(), NOW), Err(SourceError::Missing));
        let broken = cache(&[(CACHE_FILE, json!("oops"))]);
        assert_eq!(
            load_quotas(broken.path(), NOW),
            Err(SourceError::Unreadable)
        );
    }

    #[test]
    fn converts_between_currencies_only_with_known_rates() {
        let dir = cache(&[(
            "rates.json",
            json!({"rates": {"USD": 1.0, "AUD": 1.5, "BAD": 0.0}}),
        )]);
        let rates = load_rates(dir.path());
        assert_eq!(rates.convert(20.0, "USD", "AUD"), Some(30.0));
        assert_eq!(rates.convert(30.0, "AUD", "USD"), Some(20.0));
        assert_eq!(rates.convert(1.0, "XYZ", "AUD"), None);
        assert_eq!(rates.convert(1.0, "BAD", "AUD"), None);
        assert_eq!(Rates::default().convert(7.0, "AUD", "AUD"), Some(7.0));
    }

    #[test]
    fn explicit_refresh_redacts_accounts_keeps_active_windows_and_survives_failed_refresh() {
        use crate::command::{CommandError, CommandOutput};
        use std::os::unix::fs::PermissionsExt;
        struct Cli(Value);
        impl CommandRunner for Cli {
            fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
                assert_eq!(spec.args, ["usage", "--json", "--no-credits"]);
                assert_eq!(spec.timeout.as_secs(), 60);
                Ok(CommandOutput {
                    exit_code: Some(0),
                    stdout: self.0.to_string(),
                    stderr: "private".into(),
                })
            }
        }
        let dir = cache(&[]);
        let cli = Cli(json!([
            {"provider":"codex","account":"private@example.com","usage":{
                "primary":{"usedPercent":13,"windowMinutes":300},
                "secondary":{"usedPercent":102},
                "tertiary":{"usedPercent":75,"resetsAt":"2027-01-15T08:01:00Z"}
            }},
            {"provider":"antigravity","usage":{"extraRateWindows":[{"title":"private","window":{"usedPercent":99.8,"windowMinutes":300}}]}},
            {"provider":"codex","usage":{"primary":{"usedPercent":30},"updatedAt":"2026-10-12T00:00:00Z"}},
            {"provider":"private","usage":{"primary":{"usedPercent":1}}},
            {"provider":"claude","error":"private","usage":{"primary":{"usedPercent":1}}}
        ]));
        let refresh = |runner: &Cli| {
            refresh_quotas(runner, Path::new("/synthetic/codexbar"), dir.path(), NOW)
        };
        let rows = refresh(&cli).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].used_pct, 99.8);
        assert_eq!(rows[1].used_pct, 75.0);
        assert_eq!(rows[2].agent, "Codex 2");
        assert!(rows[2].stale);
        assert_eq!(best_agent(&rows).unwrap().agent, "Codex");
        let file = dir.path().join(CACHE_FILE);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("private"));
        assert_eq!(
            std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(refresh(&Cli(json!([]))), Err(SourceError::Missing));
        assert_eq!(load_quotas(dir.path(), NOW + 61).unwrap()[1].used_pct, 13.);
        assert!(best_agent(&load_quotas(dir.path(), NOW + 901).unwrap()).is_none());
    }
}
