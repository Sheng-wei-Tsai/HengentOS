//! Read-only, opted-in ledger. Receipt corrections live outside the source database.
//! Never expose account tags, raw transaction text, mail or payment identifiers.
use crate::{
    SourceError, ai_usage::read_json, redact::safe_label, security::open_read_only,
    subscriptions::opted_in_ledger_path,
};
use chrono::NaiveDate;
use learnforge_core::AppPaths;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub provider: String,
    pub status: String,
    pub amount: Option<f64>,
    pub currency: Option<String>,
    pub cadence: String,
    pub next: Option<NaiveDate>,
    #[serde(skip_serializing)]
    checked: Option<NaiveDate>,
    #[serde(skip)]
    pub(crate) monthly: Option<f64>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Invoice {
    date: NaiveDate,
    provider: String,
    currency: String,
    cents: i64,
    #[serde(skip_deserializing)]
    review: Option<&'static str>,
    #[serde(skip_deserializing)]
    receipt: bool,
}
#[derive(Default, Deserialize)]
struct Reconciliation {
    #[serde(default)]
    plans: Vec<Plan>,
    #[serde(default)]
    receipts: Vec<Invoice>,
    // Exact source rows superseded by receipts or identified as one-time purchases.
    #[serde(default)]
    replaced: Vec<(NaiveDate, String, String, i64)>,
}
fn valid_currency(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}
fn cents(value: f64) -> Option<i64> {
    let scaled = value * 100.;
    (scaled.is_finite()
        && (0.0..=1e12).contains(&scaled)
        && (scaled - scaled.round()).abs() < 0.00001)
        .then(|| scaled.round() as i64)
}
fn corrections(settings: &Path) -> Result<Reconciliation, SourceError> {
    let data: Reconciliation = match read_json(&settings.with_file_name("billing_receipts.json")) {
        Err(SourceError::Missing) => return Ok(Reconciliation::default()),
        other => other?,
    };
    if data.receipts.iter().any(|r| {
        safe_label(&r.provider).is_none()
            || !valid_currency(&r.currency)
            || !(1..=1_000_000_000_000).contains(&r.cents)
    }) || data.plans.iter().any(|p| {
        p.checked.is_none()
            || safe_label(&p.provider).is_none()
            || !matches!(
                p.status.as_str(),
                "active" | "cancelled" | "payment_failed" | "review"
            )
            || !matches!(p.cadence.as_str(), "monthly" | "yearly")
            || !p.currency.as_deref().is_some_and(valid_currency)
            || p.amount.and_then(cents).is_none()
    }) {
        return Err(SourceError::Unreadable);
    }
    Ok(data)
}
pub fn plans(settings: &Path) -> Result<Vec<Plan>, SourceError> {
    let Some(path) = opted_in_ledger_path(settings)? else {
        return Ok(vec![]);
    };
    let db = open_read_only(&path)?;
    let mut stmt=db.prepare("SELECT merchant,status,amount,currency,cadence,next_or_end_date,aud_monthly_equiv,last_seen_date FROM subscriptions WHERE status IN ('active','payment_failed','cancelled') ORDER BY merchant").map_err(|_|SourceError::Unreadable)?;
    let mut rows = stmt
        .query_map([], |r| {
            Ok(Plan {
                provider: safe_label(&r.get::<_, String>(0)?).unwrap_or_else(|| "—".into()),
                status: r.get(1)?,
                amount: r.get(2)?,
                currency: r.get(3)?,
                cadence: r.get(4)?,
                next: r.get::<_, Option<String>>(5)?.and_then(|d| d.parse().ok()),
                monthly: r.get(6)?,
                checked: r.get::<_, Option<String>>(7)?.and_then(|v| v.parse().ok()),
            })
        })
        .map_err(|_| SourceError::Unreadable)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| SourceError::Unreadable)?;
    for mut plan in corrections(settings)?.plans {
        // Later ledger activity takes precedence over this dated reconciliation.
        if rows
            .iter()
            .any(|p| p.provider == plan.provider && p.checked > plan.checked)
        {
            continue;
        }
        rows.retain(|p| p.provider != plan.provider);
        if plan.currency.as_deref() == Some("AUD") {
            plan.monthly = plan
                .amount
                .map(|v| if plan.cadence == "yearly" { v / 12. } else { v });
        }
        rows.push(plan);
    }
    rows.sort_by_key(|p| match p.status.as_str() {
        "active" => 0,
        "payment_failed" => 1,
        "review" => 2,
        _ => 3,
    });
    Ok(rows)
}
pub fn invoices(paths: &AppPaths) -> Result<Vec<Invoice>, SourceError> {
    let settings = paths.settings();
    let Some(path) = opted_in_ledger_path(&settings)? else {
        return Ok(vec![]);
    };
    let data = corrections(&settings)?;
    let db = open_read_only(&path)?;
    let mut stmt=db.prepare("SELECT t.tx_date,t.merchant,t.currency,t.amount,s.amount,s.currency
        FROM transactions t JOIN subscriptions s ON s.account_tag=t.account_tag AND s.merchant=t.merchant
        WHERE t.direction='expense' AND t.status='paid' AND t.amount>0 ORDER BY t.tx_date DESC").map_err(|_|SourceError::Unreadable)?;
    let mut grouped = BTreeMap::new();
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })
        .map_err(|_| SourceError::Unreadable)?;
    for row in rows {
        let (day, merchant, currency, amount, price, code) =
            row.map_err(|_| SourceError::Unreadable)?;
        let date = day
            .parse::<NaiveDate>()
            .map_err(|_| SourceError::Unreadable)?;
        let Some(provider) = safe_label(&merchant) else {
            continue;
        };
        if !valid_currency(&currency) {
            return Err(SourceError::Unreadable);
        }
        let paid = cents(amount).ok_or(SourceError::Unreadable)?;
        let key = (date, provider, currency, paid);
        if data.replaced.contains(&key) {
            continue;
        }
        let review = (price.and_then(cents) != Some(paid) || code.as_ref() != Some(&key.2))
            .then_some("amount");
        grouped
            .entry(key)
            .and_modify(|x| *x = Some("duplicate"))
            .or_insert(review);
    }
    let mut out = Vec::new();
    for mut invoice in data.receipts {
        let key = (
            invoice.date,
            invoice.provider.clone(),
            invoice.currency.clone(),
            invoice.cents,
        );
        grouped.remove(&key);
        invoice.receipt = true;
        if !out.contains(&invoice) {
            out.push(invoice)
        }
    }
    out.extend(
        grouped
            .into_iter()
            .map(|((date, provider, currency, cents), review)| Invoice {
                date,
                provider,
                currency,
                cents,
                review,
                receipt: false,
            }),
    );
    out.sort_by_key(|v| std::cmp::Reverse(v.date));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use serde_json::json;
    use std::fs;
    #[test]
    fn paid_only_exact_receipts_win_and_ambiguous_transactions_need_review() {
        let tmp = TempDir::new("billing");
        let paths = AppPaths::new(tmp.path());
        fs::create_dir_all(paths.state_dir()).unwrap();
        assert!(invoices(&paths).unwrap().is_empty());
        let path = tmp.path().join("test.db");
        rusqlite::Connection::open(&path).unwrap().execute_batch("
    CREATE TABLE subscriptions(merchant TEXT, account_tag TEXT, amount REAL,currency TEXT, status TEXT, cadence TEXT,next_or_end_date TEXT,aud_monthly_equiv REAL,last_seen_date TEXT);
    INSERT INTO subscriptions VALUES('Studio','private-tag',10,'USD','active','monthly',NULL,15,'2026-01-03');
    CREATE TABLE transactions(tx_date TEXT,merchant TEXT,account_tag TEXT,currency TEXT,amount REAL,direction TEXT,status TEXT);
    INSERT INTO transactions VALUES
    ('2026-01-01','Studio','private-tag','USD',10,'expense','paid'),
    ('2026-01-01','Studio','private-tag','USD',10,'expense','paid'),
    ('2026-01-02','Studio','private-tag','USD',12,'expense','paid'),
    ('2026-01-03','Studio','private-tag','USD',10,'expense','failed'),
    ('2026-01-04','Studio','private-tag','USD',10,'expense','pending'),
    ('2026-01-05','Studio','private-tag','USD',10,'refund','paid'),
    ('2026-01-06','Studio','other','USD',10,'expense','paid');").unwrap();
        fs::write(
            paths.settings(),
            json!({"life_ops_ledger_path":path}).to_string(),
        )
        .unwrap();
        let rows = invoices(&paths).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].review, Some("amount"));
        assert_eq!(rows[1].review, Some("duplicate"));
        assert!(
            !serde_json::to_string(&rows)
                .unwrap()
                .contains("private-tag")
        );
        let receipt =
            json!({"provider":"Studio","date":"2026-01-01","currency":"AUD","cents":1234});
        fs::write(paths.state_dir().join("billing_receipts.json"),json!({
        "replaced":[["2026-01-01","Studio","USD",1000],["2026-01-02","Studio","USD",1200]],
        "receipts":[receipt,receipt],
        "plans":[{"provider":"Studio","status":"active","amount":50,"currency":"AUD","cadence":"yearly","checked":"2026-01-02"}]
    }).to_string()).unwrap();
        let rows = invoices(&paths).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].currency, "AUD");
        assert!(rows[0].receipt);
        assert_eq!(rows[0].review, None);
        assert_eq!(plans(&paths.settings()).unwrap()[0].amount, Some(10.));
        assert_eq!(cents(59.05), Some(5905));
        assert_eq!(cents(10.002), None);
    }
    #[test]
    #[ignore = "read only local ledger counts"]
    fn local_billing_counts() {
        let paths = AppPaths::new(std::env::var_os("HOME").unwrap());
        let plans = plans(&paths.settings()).unwrap();
        let rows = invoices(&paths).unwrap();
        println!(
            "plans={} paid_rows={} matched={} review={}",
            plans.len(),
            rows.len(),
            rows.iter().filter(|i| i.receipt).count(),
            rows.iter().filter(|i| i.review.is_some()).count()
        );
        assert!(!plans.is_empty() && !rows.is_empty());
    }
}
