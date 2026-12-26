//! Local renewal review. Nothing here changes a provider plan or opens a link
//! from an email. The optional renewal_offers.json contains only reviewed hints:
//! [{"provider":"Google AI Pro","offer":"Check annual plan eligibility","expires":"2027-11-30","verified":true}]
//! An exact, case-insensitive provider match and unexpired local date are required.
use crate::{
    SourceError,
    ai_usage::read_json,
    billing,
    private_write::write_private_atomic,
    redact::safe_label,
    subscriptions::{load_editor, local_today},
};
use chrono::{Datelike, NaiveDate};
use learnforge_core::AppPaths;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

#[derive(Serialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Failed,
    Offer,
    Overdue,
    Seasonal,
    Review,
    Unknown,
    Upcoming,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Snooze,
    Ack,
    Restore,
    Manage,
}

#[derive(Serialize, Deserialize, Default)]
struct Preference {
    acknowledged: bool,
    until: Option<NaiveDate>,
    revision: u64,
}
type Preferences = BTreeMap<String, Preference>;

#[derive(Deserialize)]
struct Offer {
    provider: String,
    offer: String,
    expires: NaiveDate,
    #[serde(default)]
    verified: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    provider: String,
    amount: Option<f64>,
    currency: Option<String>,
    next: Option<NaiveDate>,
    days: Option<i64>,
    key: String,
    kind: Kind,
    status: &'static str,
    snoozed_until: Option<NaiveDate>,
    can_snooze: bool,
    manageable: bool,
    offer: Option<String>,
    expires: Option<NaiveDate>,
    #[serde(skip)]
    revision: u64,
}

#[derive(Serialize)]
pub struct Notice {
    key: String,
    title: String,
    body: String,
}

struct Plan {
    provider: String,
    amount: Option<f64>,
    currency: Option<String>,
    next: Option<NaiveDate>,
    yearly: bool,
    failed: bool,
    id: String,
}

fn plans(paths: &AppPaths) -> Result<Vec<Plan>, SourceError> {
    let editor = load_editor(paths).map_err(|_| SourceError::Unreadable)?;
    if editor.is_draft {
        return Ok(billing::plans(&paths.settings())?
            .into_iter()
            .filter(|plan| plan.status != "cancelled" && plan.provider != "—")
            .map(|plan| Plan {
                provider: plan.provider,
                next: if plan.status == "review" {
                    None
                } else {
                    plan.next
                },
                amount: plan.amount,
                currency: plan.currency,
                failed: plan.status == "payment_failed",
                yearly: plan.cadence == "yearly",
                id: "ledger".into(),
            })
            .collect());
    }
    Ok(editor
        .rows
        .into_iter()
        .filter(|row| row.status == "active")
        .filter_map(|row| {
            Some(Plan {
                provider: safe_label(&row.name)?,
                next: row.renewal_date.parse().ok(),
                amount: row.price,
                currency: Some(row.currency),
                failed: false,
                yearly: row.frequency == "yearly",
                id: format!("local:{:?}", row.id),
            })
        })
        .collect())
}

/// Directory only. Keep both sources visible without adding their prices together.
#[derive(Serialize)]
pub struct Subscription {
    provider: String,
    status: String,
    amount: Option<f64>,
    currency: Option<String>,
    cadence: String,
    next: Option<NaiveDate>,
    local: bool,
    destination: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Directory {
    rows: Vec<Subscription>,
    ledger_error: bool,
    local_error: bool,
}

pub fn directory(paths: &AppPaths) -> Directory {
    let ledger = billing::plans(&paths.settings());
    let local = load_editor(paths);
    let mut result = Directory {
        rows: Vec::new(),
        ledger_error: ledger.is_err(),
        local_error: local.is_err(),
    };
    for p in ledger.unwrap_or_default() {
        result.rows.push(Subscription {
            destination: management(&p.provider),
            provider: p.provider,
            status: p.status,
            amount: p.amount,
            currency: p.currency,
            cadence: p.cadence,
            next: p.next,
            local: false,
        });
    }
    if let Ok(editor) = local {
        for p in editor.rows {
            let provider = safe_label(&p.name).unwrap_or_else(|| "—".into());
            result.rows.push(Subscription {
                destination: management(&provider),
                provider,
                status: p.status,
                amount: p.price,
                currency: Some(p.currency),
                cadence: p.frequency,
                next: p.renewal_date.parse().ok(),
                local: true,
            });
        }
    }
    result
}

fn google(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "google ai pro"
            | "google one"
            | "google ai plus"
            | "google ai ultra"
            | "gemini"
            | "gemini advanced"
            | "google one ai premium"
    )
}

// Never accept a URL from the caller or the ledger. Only navigation, no POST,
// plan selection, cancellation or checkout.
pub fn management(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if google(name) {
        return Some("https://one.google.com/settings");
    }
    match name.to_ascii_lowercase().as_str() {
        "anthropic" | "claude" | "claude pro" | "claude max" => {
            Some("https://claude.ai/settings/billing")
        }
        "chatgpt" | "chatgpt plus" | "chatgpt pro" | "openai (chatgpt)" | "openai" | "codex" => {
            Some("https://chatgpt.com/#settings")
        }
        "xai grok" | "grok" | "supergrok" => Some("https://grok.com/dashboard"),
        "youtube premium" | "youtube music premium" => {
            Some("https://www.youtube.com/paid_memberships")
        }
        "surfshark" => Some("https://my.surfshark.com/"),
        "apple" | "app store" => Some("https://apps.apple.com/account/subscriptions"),
        "google play" => Some("https://play.google.com/store/account/subscriptions"),
        "cursor" | "cursor pro" => Some("https://cursor.com/dashboard/billing"),
        "scrimba" => Some("https://scrimba.com/dashboard"),
        "porkbun" => Some("https://porkbun.com/account/domainsSpeedy"),
        _ => None,
    }
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn read_optional<T: serde::de::DeserializeOwned + Default>(
    paths: &AppPaths,
    file: &str,
) -> Result<T, SourceError> {
    match read_json(&paths.state_dir().join(file)) {
        Err(SourceError::Missing) => Ok(T::default()),
        other => other,
    }
}

const PREFS: &str = "renewal_preferences.json";
fn offers(paths: &AppPaths, today: NaiveDate) -> Vec<Offer> {
    // A malformed optional promotion cannot suppress renewal reminders.
    read_optional::<Vec<serde_json::Value>>(paths, "renewal_offers.json")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Offer>(item).ok())
        .filter(|o| o.verified && o.expires >= today && safe_label(&o.offer).is_some())
        .collect()
}

fn build(plan: &Plan, today: NaiveDate, offer: Option<&Offer>, prefs: &Preferences) -> Reminder {
    let days = plan.next.map(|d| (d - today).num_days());
    let kind = if offer.is_some() {
        Kind::Offer
    } else if plan.failed {
        Kind::Failed
    } else {
        match days {
            None => Kind::Unknown,
            Some(d) if d < 0 => Kind::Overdue,
            Some(_) if google(&plan.provider) && plan.yearly && today.month() == 11 => {
                Kind::Seasonal
            }
            Some(d) if d <= if plan.yearly { 30 } else { 14 } => Kind::Review,
            _ => Kind::Upcoming,
        }
    };
    // The decision follows this charge, not a display category that changes
    // over time. A different plan amount or verified offer is a new decision.
    let key = digest(&format!(
        "{:?}",
        (
            &plan.id,
            &plan.provider,
            plan.next,
            plan.amount,
            &plan.currency,
            plan.failed,
            plan.yearly,
            offer.map(|o| (&o.offer, o.expires))
        )
    ));
    let pref = prefs.get(&key);
    let snoozed_until = pref.and_then(|p| p.until).filter(|&d| d > today);
    let status = if pref.is_some_and(|p| p.acknowledged) {
        "acknowledged"
    } else if snoozed_until.is_some() {
        "snoozed"
    } else {
        "active"
    };
    let expires = offer.map(|o| o.expires);
    Reminder {
        provider: plan.provider.clone(),
        amount: plan.amount,
        currency: plan
            .currency
            .clone()
            .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_alphabetic())),
        next: plan.next,
        days,
        kind,
        key,
        status,
        snoozed_until,
        manageable: management(&plan.provider).is_some(),
        can_snooze: status == "active"
            && kind != Kind::Upcoming
            && days != Some(0)
            && expires != Some(today),
        offer: offer.map(|o| o.offer.clone()),
        expires,
        revision: pref.map_or(0, |p| p.revision),
    }
}

fn list(
    paths: &AppPaths,
    today: NaiveDate,
    prefs: &Preferences,
) -> Result<Vec<Reminder>, SourceError> {
    let offers = offers(paths, today);
    let mut rows = Vec::new();
    let mut keys = BTreeSet::new();
    for plan in plans(paths)? {
        rows.push(build(&plan, today, None, prefs));
        for o in offers
            .iter()
            .filter(|o| o.provider.eq_ignore_ascii_case(&plan.provider))
        {
            rows.push(build(&plan, today, Some(o), prefs));
        }
    }
    rows.retain(|r| keys.insert(r.key.clone()));
    rows.sort_by_key(|r| {
        (
            r.status != "active",
            r.kind == Kind::Upcoming,
            r.expires.or(r.next).unwrap_or(today),
        )
    });
    Ok(rows)
}

pub fn watch(paths: &AppPaths, now: i64) -> Result<Vec<Reminder>, SourceError> {
    let today = local_today(now).ok_or(SourceError::Unreadable)?;
    list(paths, today, &read_optional(paths, PREFS)?)
}

pub fn apply(
    paths: &AppPaths,
    now: i64,
    key: &str,
    action: Action,
) -> Result<Option<&'static str>, SourceError> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().map_err(|_| SourceError::Unreadable)?;
    let mut prefs: Preferences = read_optional(paths, PREFS)?;
    let today = local_today(now).ok_or(SourceError::Unreadable)?;
    let rows = list(paths, today, &prefs)?;
    let row = rows
        .iter()
        .find(|r| r.key == key)
        .ok_or(SourceError::Missing)?;
    if matches!(action, Action::Manage) {
        return management(&row.provider)
            .map(Some)
            .ok_or(SourceError::Missing);
    }
    let pref = prefs.entry(key.into()).or_default();
    match action {
        Action::Snooze if row.can_snooze => {
            pref.until = Some(today.succ_opt().ok_or(SourceError::Unreadable)?)
        }
        Action::Ack => {
            pref.acknowledged = true;
            pref.until = None;
        }
        Action::Restore => {
            pref.acknowledged = false;
            pref.until = None;
        }
        _ => return Err(SourceError::Unreadable),
    }
    pref.revision = pref.revision.saturating_add(1);
    let bytes = serde_json::to_vec(&prefs).map_err(|_| SourceError::Unreadable)?;
    write_private_atomic(&paths.state_dir().join(PREFS), &bytes)
        .map_err(|_| SourceError::Unreadable)?;
    Ok(None)
}

// Bucket instead of testing equality so waking after a missed check delivers
// one current alert, never a stack of stale reminders.
fn notice(r: Reminder) -> Option<Notice> {
    if r.status != "active" || r.kind == Kind::Upcoming {
        return None;
    }
    let (stage, body) = match r.kind {
        Kind::Offer => (
            "offer",
            format!(
                "{} 有優惠資訊，期限 {}。請在官方頁面確認資格與續訂價格。",
                r.provider, r.expires?
            ),
        ),
        Kind::Failed => (
            "failed",
            format!("{} 的帳本顯示付款失敗。請核對是否已補扣。", r.provider),
        ),
        Kind::Unknown => (
            "unknown",
            format!("{} 的續費日期或訂閱狀態待確認。", r.provider),
        ),
        Kind::Overdue => (
            "overdue",
            format!("{} 的預計續費日已過。請核對收據並更新日期。", r.provider),
        ),
        Kind::Review | Kind::Seasonal => {
            let stage = match r.days? {
                0 => "today",
                1 => "one",
                2..=3 => "three",
                4..=7 => "seven",
                _ if r.kind == Kind::Seasonal => "seasonal",
                _ => "early",
            };
            let hint = if r.kind == Kind::Seasonal {
                "黑五期間可比較月繳與年繳。先核對優惠資格及取消影響，折扣未必適用。"
            } else {
                "請確認自動續訂與可用優惠，避免非預期扣款。"
            };
            (
                stage,
                format!("{} 預計 {} 續費。{hint}", r.provider, r.next?),
            )
        }
        Kind::Upcoming => return None,
    };
    Some(Notice {
        key: digest(&format!("{}:{stage}:{}", r.key, r.revision)),
        title: "HengentOS · 訂閱提醒".into(),
        body,
    })
}

pub fn notifications(paths: &AppPaths, now: i64) -> Result<Vec<Notice>, SourceError> {
    Ok(watch(paths, now)?.into_iter().filter_map(notice).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use serde_json::json;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn at(day: &str) -> i64 {
        format!("{day}T00:00:00+10:00")
            .parse::<chrono::DateTime<chrono::FixedOffset>>()
            .unwrap()
            .timestamp()
    }

    fn home() -> (TempDir, AppPaths) {
        let temp = TempDir::new("renewals");
        let paths = AppPaths::new(temp.path());
        fs::create_dir_all(paths.state_dir()).unwrap();
        (temp, paths)
    }

    fn annual(paths: &AppPaths, next: &str) {
        fs::write(paths.subscriptions(),json!([
            {"name":"Google AI Pro","frequency":"yearly","renewalDate":next, "id":"untrusted-private-id"},
            {"name":"Old","status":"cancelled"},{"name":"Paused","status":"paused"},
            {"name":"bad@example.invalid"}
        ]).to_string()).unwrap();
    }

    #[test]
    fn local_thresholds_and_black_friday_are_review_prompts_not_offers() {
        let (_temp, paths) = home();
        annual(&paths, "2027-11-27");
        let check = |day| notifications(&paths, at(day)).unwrap();
        assert!(check("2027-10-27").is_empty());
        let early = check("2027-10-28");
        assert_eq!(early.len(), 1);
        let seasonal = check("2027-11-01");
        assert!(seasonal[0].body.contains("黑五"));
        assert_ne!(early[0].key, seasonal[0].key);
        assert_eq!(seasonal[0].key, check("2027-11-19")[0].key);
        let mut keys = BTreeSet::new();
        for day in [
            "2027-11-20",
            "2027-11-24",
            "2027-11-26",
            "2027-11-27",
            "2027-11-28",
        ] {
            let mut alerts = check(day);
            assert_eq!(alerts.len(), 1);
            assert!(keys.insert(alerts.remove(0).key));
        }
        let rows = watch(&paths, at("2027-11-01")).unwrap();
        assert_eq!(rows[0].kind, Kind::Seasonal);
        assert!(rows[0].offer.is_none());
        assert!(
            !serde_json::to_string(&rows)
                .unwrap()
                .contains("untrusted-private-id")
        );
        assert!(!paths.state_dir().join(PREFS).exists());
    }

    #[test]
    fn offer_checks_are_exact_unexpired_and_independent_of_regular_reminders() {
        let (_temp, paths) = home();
        annual(&paths, "2027-11-27");
        let file = paths.state_dir().join("renewal_offers.json");
        let day = at("2027-11-01");
        fs::write(&file, "{").unwrap();
        assert_eq!(notifications(&paths, day).unwrap().len(), 1);
        fs::write(&file,json!([
            {"provider":"Google AI Pro","offer":"expired","expires":"2027-10-31","verified":true},
            {"provider":"Google AI Pro","offer":"claim","expires":"2027-11-30"},
            {"provider":"Google","offer":"wrong plan","expires":"2027-11-30","verified":true},
            {"provider":"Google AI Pro","offer":"https://invalid.test","expires":"2027-11-30","verified":true},
            {"provider":"GOOGLE AI PRO","offer":"Annual discount","expires":"2027-11-01","verified":true},
            {"provider":"GOOGLE AI PRO","offer":"Annual discount","expires":"2027-11-01","verified":true}
        ]).to_string()).unwrap();
        let rows = watch(&paths, day).unwrap();
        assert_eq!(rows.len(), 2);
        let deal = rows.iter().find(|r| r.kind == Kind::Offer).unwrap();
        assert!(!deal.can_snooze);
        assert!(apply(&paths, day, &deal.key, Action::Snooze).is_err());
        apply(&paths, day, &deal.key, Action::Ack).unwrap();
        assert_eq!(notifications(&paths, day).unwrap().len(), 1);
        assert_eq!(watch(&paths, at("2027-11-02")).unwrap().len(), 1);
    }

    #[test]
    fn snooze_ack_restore_and_changed_date_never_write_the_plan() {
        let (_temp, paths) = home();
        annual(&paths, "2027-11-27");
        let original = fs::read(paths.subscriptions()).unwrap();
        let today = at("2027-11-20");
        let key = watch(&paths, today).unwrap().remove(0).key;
        assert_eq!(
            apply(&paths, today, &key, Action::Manage).unwrap(),
            Some("https://one.google.com/settings")
        );
        assert!(apply(&paths, today, "https://invalid.test", Action::Manage).is_err());
        assert!(management("Google AI Pro.invalid").is_none());
        let initial = notifications(&paths, today).unwrap().remove(0).key;
        apply(&paths, today, &key, Action::Snooze).unwrap();
        assert!(notifications(&paths, today).unwrap().is_empty());
        assert_ne!(
            notifications(&paths, at("2027-11-21")).unwrap()[0].key,
            initial
        );
        apply(&paths, today, &key, Action::Ack).unwrap();
        assert!(notifications(&paths, at("2027-11-26")).unwrap().is_empty());
        apply(&paths, today, &key, Action::Restore).unwrap();
        assert_eq!(notifications(&paths, today).unwrap().len(), 1);
        assert!(apply(&paths, at("2027-11-27"), &key, Action::Snooze).is_err());
        assert_eq!(
            fs::metadata(paths.state_dir().join(PREFS))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(fs::read(paths.subscriptions()).unwrap(), original);
        annual(&paths, "2028-11-27");
        assert!(apply(&paths, today, &key, Action::Ack).is_err());
        assert_eq!(notifications(&paths, at("2028-11-20")).unwrap().len(), 1);
    }

    #[test]
    fn opt_in_ledger_failed_unknown_monthly_and_local_precedence() {
        let (temp, paths) = home();
        let ledger = temp.path().join("synthetic.db");
        rusqlite::Connection::open(&ledger).unwrap().execute_batch("
        CREATE TABLE subscriptions(merchant TEXT,status TEXT,amount REAL,currency TEXT,cadence TEXT,next_or_end_date TEXT,aud_monthly_equiv REAL,last_seen_date TEXT);
        INSERT INTO subscriptions VALUES
        ('Claude','active',10,'USD','monthly','2027-11-27',15,NULL),
        ('Old','cancelled',10,'USD','monthly','2027-11-27',15,NULL),
        ('Card','payment_failed',10,'USD','monthly',NULL,15,NULL),
        ('Unknown','active',NULL,NULL,'monthly',NULL,NULL,NULL);
        ").unwrap();
        let day = at("2027-11-13");
        assert!(watch(&paths, day).unwrap().is_empty());
        fs::write(
            paths.settings(),
            json!({"life_ops_ledger_path":ledger}).to_string(),
        )
        .unwrap();
        assert_eq!(notifications(&paths, at("2027-11-12")).unwrap().len(), 2);
        assert_eq!(notifications(&paths, day).unwrap().len(), 3);
        let rows = watch(&paths, day).unwrap();
        assert_eq!(rows.len(), 3);
        for kind in [Kind::Review, Kind::Unknown, Kind::Failed] {
            assert!(rows.iter().any(|r| r.kind == kind));
        }
        annual(&paths, "2027-11-27");
        assert_eq!(watch(&paths, day).unwrap().len(), 1);
        let all = directory(&paths);
        assert_eq!(all.rows.iter().filter(|r| !r.local).count(), 4);
        assert!(all.rows.iter().any(|r| r.local && r.status == "paused"));
        assert!(all.rows.iter().any(|r| !r.local && r.status == "cancelled"));
        fs::write(paths.subscriptions(), "{").unwrap();
        let partial = directory(&paths);
        assert!(partial.local_error && !partial.ledger_error);
        assert_eq!(partial.rows.len(), 4);
    }

    #[test]
    fn official_destinations_only() {
        for name in [
            "Anthropic",
            "OpenAI (ChatGPT)",
            "YouTube Premium",
            "Google AI Pro",
            "Scrimba",
            "Surfshark",
            "xAI Grok",
            "Porkbun",
            "Google Play",
            "App Store",
        ] {
            assert!(management(name).unwrap().starts_with("https://"));
        }
        for name in [
            "https://example.org",
            "Claude?redirect=bad",
            "Google One.evil",
            "file:///tmp",
            "--args",
        ] {
            assert!(management(name).is_none());
        }
    }
}
