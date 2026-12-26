//! The findings behind the security card, for a drawer in the local app only.
//!
//! None of this goes into `get_dashboard_state`, `agentos.json` or the web
//! export. Every text is redacted and cut short, and a leaked secret's process
//! arguments are never passed on, even in mac-sentinel's redacted form.

use crate::SourceError;
use crate::redact::redact_output;
use crate::security::{Scan, latest_deep_payload, latest_payload, open_read_only};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The drawer lists the worst first and stops here.
pub const MAX_FINDINGS: usize = 100;
/// Per kind within a level, so dozens of advisories can't hide everything else.
pub const MAX_PER_KIND: usize = 10;
const MAX_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingLevel {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Secrets,
    Network,
    Eol,
    Persistence,
    Updater,
    Outdated,
    Posture,
    Intel,
    Malware,
    DeepScan,
    Other,
}

/// A System Settings page. Only these can be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPane {
    Firewall,
    FileVault,
    Airdrop,
    Sharing,
}

impl SettingsPane {
    pub fn url(self) -> &'static str {
        match self {
            Self::Firewall => {
                "x-apple.systempreferences:com.apple.Network-Settings.extension?Firewall"
            }
            Self::Airdrop => {
                "x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension"
            }
            Self::Sharing => "x-apple.systempreferences:com.apple.Sharing-Settings.extension",
            Self::FileVault => {
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?FileVault"
            }
        }
    }
}

/// What the drawer can offer beyond mac-sentinel's own advice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fix {
    /// A catalog action, previewed and approved through the gate.
    Action { action_id: String },
    /// Opens System Settings. Changes nothing by itself.
    Settings { pane: SettingsPane },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FindingView {
    pub level: FindingLevel,
    pub kind: FindingKind,
    pub title: String,
    pub detail: Option<String>,
    pub remediation: Option<String>,
    pub fix: Option<Fix>,
    pub from_deep_scan: bool,
}

/// Findings per level, including those not shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LevelCounts {
    pub critical: usize,
    pub high: usize,
    pub medium: usize,
    pub low: usize,
    pub info: usize,
}

impl LevelCounts {
    fn add(&mut self, level: FindingLevel) {
        let count = match level {
            FindingLevel::Critical => &mut self.critical,
            FindingLevel::High => &mut self.high,
            FindingLevel::Medium => &mut self.medium,
            FindingLevel::Low => &mut self.low,
            FindingLevel::Info => &mut self.info,
        };
        *count += 1;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SecurityDetail {
    pub scanned_at: i64,
    pub score: Option<f64>,
    pub deep_scan_at: Option<i64>,
    /// Worst first, at most `MAX_FINDINGS`.
    pub findings: Vec<FindingView>,
    /// Findings left out by `MAX_PER_KIND` or `MAX_FINDINGS`.
    pub hidden: usize,
    pub counts: LevelCounts,
}

/// The id of the action that upgrades one outdated Homebrew formula.
pub fn package_action_id(name: &str) -> String {
    format!("security.package.{name}.upgrade")
}

/// The formula named by a package action id, if the name is one Homebrew could
/// have: letters, digits and `@+._-`, not starting with a dash or a dot.
pub(crate) fn package_from_action_id(id: &str) -> Option<&str> {
    let name = id
        .strip_prefix("security.package.")?
        .strip_suffix(".upgrade")?;
    is_formula_name(name).then_some(name)
}

pub(crate) fn is_formula_name(name: &str) -> bool {
    name.len() <= 100
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '+' | '.' | '_' | '-'))
}

/// Reads the latest scan and deep scan. Opens the database read-only.
pub fn read_detail(db: &Path, home: &Path) -> Result<SecurityDetail, SourceError> {
    let conn = open_read_only(db)?;
    let (scanned_at, payload) = latest_payload(&conn)?;
    let raw: RawFindings = serde_json::from_str(&payload).map_err(|_| SourceError::Unreadable)?;
    let scan: Scan = serde_json::from_str(&payload).map_err(|_| SourceError::Unreadable)?;
    let deep = latest_deep_payload(&conn);
    let deep_findings = deep
        .as_ref()
        .and_then(|(_, payload)| serde_json::from_str::<RawFindings>(payload).ok())
        .map(|raw| raw.findings)
        .unwrap_or_default();

    let reader = Reader { scan, home };
    let mut findings: Vec<FindingView> = raw
        .findings
        .iter()
        .map(|f| reader.view(f, false))
        .chain(deep_findings.iter().map(|f| reader.view(f, true)))
        .collect();
    // Stable, so mac-sentinel's own order holds within a level.
    findings.sort_by_key(|f| f.level);
    let total = findings.len();
    let mut counts = LevelCounts::default();
    for finding in &findings {
        counts.add(finding.level);
    }
    let mut shown_per_kind = std::collections::BTreeMap::new();
    findings.retain(|f| {
        let shown = shown_per_kind.entry((f.level, f.kind)).or_insert(0);
        *shown += 1;
        *shown <= MAX_PER_KIND
    });
    findings.truncate(MAX_FINDINGS);
    let hidden = total - findings.len();
    Ok(SecurityDetail {
        scanned_at,
        score: raw.score,
        deep_scan_at: deep.map(|(at, _)| at),
        findings,
        hidden,
        counts,
    })
}

#[derive(Deserialize)]
struct RawFindings {
    #[serde(default)]
    score: Option<f64>,
    #[serde(default)]
    findings: Vec<RawFinding>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawFinding {
    severity: String,
    category: String,
    title: String,
    detail: String,
    remediation: String,
    fingerprint: String,
}

struct Reader<'a> {
    scan: Scan,
    home: &'a Path,
}

impl Reader<'_> {
    fn view(&self, raw: &RawFinding, from_deep_scan: bool) -> FindingView {
        let kind = kind_of(&raw.category);
        FindingView {
            level: level_of(&raw.severity),
            kind,
            title: self.clean(&raw.title).unwrap_or_default(),
            // Even redacted, a command line can hold part of a secret.
            detail: (kind != FindingKind::Secrets)
                .then(|| self.clean(&raw.detail))
                .flatten(),
            remediation: self.clean(&raw.remediation),
            fix: if from_deep_scan {
                None
            } else {
                self.fix(kind, raw)
            },
            from_deep_scan,
        }
    }

    fn fix(&self, kind: FindingKind, raw: &RawFinding) -> Option<Fix> {
        let action = |id: String| Some(Fix::Action { action_id: id });
        match kind {
            FindingKind::Outdated => {
                let name = raw.fingerprint.strip_prefix("pkg:")?;
                (is_formula_name(name) && self.scan.has_outdated_formula(name))
                    .then(|| package_action_id(name))
                    .and_then(action)
            }
            FindingKind::Intel => {
                let patchable = self.scan.patchable_names();
                raw.detail
                    .split(',')
                    .any(|asset| patchable.contains(&asset.trim().to_lowercase()))
                    .then(|| "security.patch".to_string())
                    .and_then(action)
            }
            FindingKind::Posture => {
                let pane = match raw.fingerprint.as_str() {
                    "posture:firewall" => SettingsPane::Firewall,
                    "posture:filevault" => SettingsPane::FileVault,
                    _ => return None,
                };
                Some(Fix::Settings { pane })
            }
            _ => None,
        }
    }

    fn clean(&self, text: &str) -> Option<String> {
        let text = redact_output(text.trim(), self.home);
        if text.is_empty() {
            return None;
        }
        if text.chars().count() <= MAX_CHARS {
            return Some(text);
        }
        let mut short: String = text.chars().take(MAX_CHARS - 1).collect();
        short.push('…');
        Some(short)
    }
}

fn level_of(severity: &str) -> FindingLevel {
    match severity.trim().to_ascii_lowercase().as_str() {
        "critical" => FindingLevel::Critical,
        "high" => FindingLevel::High,
        "medium" => FindingLevel::Medium,
        "low" => FindingLevel::Low,
        _ => FindingLevel::Info,
    }
}

fn kind_of(category: &str) -> FindingKind {
    match category {
        "secrets" => FindingKind::Secrets,
        "network" => FindingKind::Network,
        "eol" => FindingKind::Eol,
        "persistence" => FindingKind::Persistence,
        "updater" => FindingKind::Updater,
        "outdated" => FindingKind::Outdated,
        "posture" => FindingKind::Posture,
        "intel" => FindingKind::Intel,
        "malware" => FindingKind::Malware,
        "deep-scan" => FindingKind::DeepScan,
        _ => FindingKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::tests::{SCAN_AT, write_db};
    use crate::test_support::TempDir;

    const HOME: &str = "/Users/fakeuser";

    const SCAN: &str = r#"{
        "score": 46,
        "packages": [
            {"name": "jq", "outdated": true, "source": "brew"},
            {"name": "openssl@3", "outdated": true, "source": "brew"},
            {"name": "firefox", "outdated": true, "source": "brew-cask"},
            {"name": "-rf", "outdated": true, "source": "brew"}
        ],
        "intel": [{"severity": "critical", "matched_assets": ["openssl@3"]}],
        "findings": [
            {"severity": "medium", "category": "outdated", "title": "Outdated brew package jq",
             "detail": "1.6 -> 1.7.1", "remediation": "brew upgrade jq", "fingerprint": "pkg:jq"},
            {"severity": "critical", "category": "secrets", "title": "Secret in process argv (pid 42)",
             "detail": "node --token=sk-ant-fake000 /Users/fakeuser/app", "remediation": "Rotate it.",
             "fingerprint": "secret:42:anthropic"},
            {"severity": "high", "category": "intel", "title": "CVE-2026-0001 in OpenSSL",
             "detail": "openssl@3", "remediation": "https://example.org/advisory",
             "fingerprint": "intel:CVE-2026-0001"},
            {"severity": "medium", "category": "outdated", "title": "Outdated brew-cask package firefox",
             "detail": "1 -> 2", "remediation": "brew upgrade firefox", "fingerprint": "pkg:firefox"},
            {"severity": "medium", "category": "posture", "title": "Application Firewall is disabled",
             "remediation": "Turn on the firewall.", "fingerprint": "posture:firewall"},
            {"severity": "high", "category": "posture", "title": "FileVault is off",
             "fingerprint": "posture:filevault"},
            {"severity": "critical", "category": "posture", "title": "System Integrity Protection is disabled",
             "fingerprint": "posture:sip"},
            {"severity": "high", "category": "eol", "title": "EOL app Old 1.0",
             "detail": "/Users/fakeuser/Applications/Old.app", "fingerprint": "eol:x"},
            {"severity": "medium", "category": "outdated", "title": "Outdated brew package -rf",
             "remediation": "brew upgrade -rf", "fingerprint": "pkg:-rf"},
            {"severity": "weird", "category": "something-new", "title": "Mail fake.person@example.com"}
        ]
    }"#;

    fn detail(payload: &str) -> SecurityDetail {
        let dir = TempDir::new("security-detail");
        read_detail(&write_db(dir.path(), payload), Path::new(HOME)).unwrap()
    }

    fn find<'a>(detail: &'a SecurityDetail, title: &str) -> &'a FindingView {
        detail
            .findings
            .iter()
            .find(|f| f.title.starts_with(title))
            .unwrap_or_else(|| panic!("{title} missing"))
    }

    fn action(id: &str) -> Option<Fix> {
        Some(Fix::Action {
            action_id: id.into(),
        })
    }

    #[test]
    fn lists_findings_worst_first_with_the_scan_time() {
        let detail = detail(SCAN);
        assert_eq!(detail.scanned_at, SCAN_AT);
        assert_eq!(detail.score, Some(46.0));
        assert_eq!(detail.findings.len(), 10);
        let levels: Vec<_> = detail.findings.iter().map(|f| f.level).collect();
        assert!(levels.is_sorted(), "{levels:?}");
        assert_eq!(levels[0], FindingLevel::Critical);
        let odd = find(&detail, "Mail");
        assert_eq!(
            (odd.level, odd.kind),
            (FindingLevel::Info, FindingKind::Other)
        );
    }

    #[test]
    fn outdated_formula_gets_its_own_upgrade_but_a_cask_does_not() {
        let detail = detail(SCAN);
        let jq = find(&detail, "Outdated brew package jq");
        assert_eq!(jq.kind, FindingKind::Outdated);
        assert_eq!(jq.fix, action("security.package.jq.upgrade"));
        assert_eq!(find(&detail, "Outdated brew-cask").fix, None);
        assert_eq!(find(&detail, "Outdated brew package -rf").fix, None);
    }

    #[test]
    fn advisory_for_a_patchable_package_offers_the_security_patch() {
        let detail = detail(SCAN);
        let cve = find(&detail, "CVE-2026-0001");
        assert_eq!(cve.fix, action("security.patch"));
        assert_eq!(
            cve.remediation.as_deref(),
            Some("https://example.org/advisory")
        );
    }

    #[test]
    fn posture_opens_the_matching_settings_page_except_sip() {
        let detail = detail(SCAN);
        let settings = |pane| Some(Fix::Settings { pane });
        assert_eq!(
            find(&detail, "Application Firewall").fix,
            settings(SettingsPane::Firewall)
        );
        assert_eq!(
            find(&detail, "FileVault").fix,
            settings(SettingsPane::FileVault)
        );
        assert_eq!(find(&detail, "System Integrity").fix, None);
    }

    #[test]
    fn secret_arguments_are_never_passed_on_and_paths_are_shortened() {
        let detail = detail(SCAN);
        let secret = find(&detail, "Secret in process argv");
        assert_eq!(secret.detail, None);
        let text = serde_json::to_string(&detail).unwrap();
        for leak in [
            "sk-ant-fake000",
            "fake.person@example.com",
            "/Users/",
            "fakeuser",
        ] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
        assert_eq!(
            find(&detail, "EOL app").detail.as_deref(),
            Some("~/Applications/Old.app")
        );
    }

    #[test]
    fn long_text_is_cut_and_long_lists_are_capped() {
        const LEVELS: [&str; 5] = ["critical", "high", "medium", "low", "info"];
        const KINDS: [&str; 6] = ["network", "eol", "persistence", "updater", "malware", "x"];
        // Few of each kind, so only the overall limit applies.
        let many: Vec<String> = (0..MAX_FINDINGS + 5)
            .map(|i| {
                let (level, kind) = (LEVELS[i % 5], KINDS[(i / 5) % 6]);
                format!(
                    r#"{{"severity": "{level}", "category": "{kind}", "title": "{i} {}"}}"#,
                    "x".repeat(1000)
                )
            })
            .collect();
        let detail = detail(&format!(r#"{{"findings": [{}]}}"#, many.join(",")));
        assert_eq!(detail.findings.len(), MAX_FINDINGS);
        assert_eq!(detail.hidden, 5);
        assert!(detail.findings[0].title.chars().count() <= MAX_CHARS);
        assert_eq!(detail.score, None);
    }

    #[test]
    fn a_flood_of_one_kind_does_not_push_the_others_out() {
        let advisories = (0..80).map(|i| {
            format!(r#"{{"severity": "high", "category": "intel", "title": "advisory {i}"}}"#)
        });
        let outdated = r#"{"severity": "medium", "category": "outdated", "title": "Outdated brew package jq",
            "fingerprint": "pkg:jq"}"#;
        let findings: Vec<String> = advisories.chain([outdated.to_string()]).collect();
        let detail = detail(&format!(
            r#"{{"packages": [{{"name": "jq", "outdated": true, "source": "brew"}}],
                "findings": [{}]}}"#,
            findings.join(",")
        ));
        let intel = detail
            .findings
            .iter()
            .filter(|f| f.kind == FindingKind::Intel)
            .count();
        assert_eq!(intel, MAX_PER_KIND);
        assert_eq!(detail.hidden, 80 - MAX_PER_KIND);
        assert_eq!(
            detail.counts,
            LevelCounts {
                high: 80,
                medium: 1,
                ..LevelCounts::default()
            },
            "totals include what is not shown"
        );
        let jq = find(&detail, "Outdated brew package jq");
        assert_eq!(jq.fix, action("security.package.jq.upgrade"));
    }

    #[test]
    fn latest_deep_scan_findings_are_included_and_marked() {
        let dir = TempDir::new("security-detail-deep");
        let path = write_db(dir.path(), r#"{"findings": []}"#);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                r#"INSERT INTO deep_scans VALUES (1, '2026-12-19 06:00:00', '{"findings": [{"severity": "low", "category": "deep-scan", "title": "old"}]}');
                   INSERT INTO deep_scans VALUES (2, '2026-12-20 06:00:00', '{"findings": [{"severity": "high", "category": "deep-scan", "title": "rule · a.dmg", "detail": "/Users/fakeuser/Downloads/a.dmg"}]}');"#,
            )
            .unwrap();
        let detail = read_detail(&path, Path::new(HOME)).unwrap();
        assert_eq!(detail.deep_scan_at, Some(SCAN_AT - 3600));
        assert_eq!(detail.findings.len(), 1);
        let deep = &detail.findings[0];
        assert!(deep.from_deep_scan);
        assert_eq!(
            (deep.kind, deep.level),
            (FindingKind::DeepScan, FindingLevel::High)
        );
        assert_eq!(deep.detail.as_deref(), Some("~/Downloads/a.dmg"));
    }

    #[test]
    fn missing_database_is_reported() {
        let dir = TempDir::new("security-detail-missing");
        let missing = dir.path().join("sentinel.db");
        assert_eq!(
            read_detail(&missing, Path::new(HOME)),
            Err(SourceError::Missing)
        );
        assert!(!missing.exists());
    }

    #[test]
    fn package_action_ids_only_name_plausible_formulae() {
        for name in ["jq", "openssl@3", "gtk+3", "python-3.12", "a_b"] {
            assert_eq!(package_from_action_id(&package_action_id(name)), Some(name));
        }
        for id in [
            "security.package.-rf.upgrade",
            "security.package..upgrade",
            "security.package.a/b.upgrade",
            "security.package.a b.upgrade",
            "security.package.jq.remove",
            "security.patch",
        ] {
            assert_eq!(package_from_action_id(id), None, "{id}");
        }
    }

    #[test]
    fn settings_pages_are_fixed_system_urls() {
        for pane in [
            SettingsPane::Firewall,
            SettingsPane::FileVault,
            SettingsPane::Airdrop,
            SettingsPane::Sharing,
        ] {
            assert!(
                pane.url()
                    .starts_with("x-apple.systempreferences:com.apple.")
            );
        }
    }
}
