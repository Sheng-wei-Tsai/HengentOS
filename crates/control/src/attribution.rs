//! Where AI tokens and estimated cost went: per project, agent and model.
//!
//! Each agent's daily totals are authoritative. Project and model rows only
//! divide those totals, and whatever they don't explain stays visible as
//! unattributed.

use crate::SourceError;
use crate::ai_usage::agent_name;
use crate::command::{CommandRunner, CommandSpec};
use crate::redact::safe_label;
use crate::subscriptions::local_today;
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Providers whose logs CodexBar reads on this Mac without signing in anywhere.
const LOCAL_LOG_PROVIDERS: &[&str] = &["claude", "codex", "antigravity"];
const CODEXBAR_TIMEOUT_SECS: u64 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SliceKind {
    Named,
    /// Use that the source could not tie to a project or model.
    Unattributed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Slice {
    pub kind: SliceKind,
    /// Empty for unattributed use.
    pub label: String,
    pub tokens: u64,
    pub token_share_pct: f64,
    /// Estimated API price. `None` when nothing in the slice has a price.
    pub cost_usd: Option<f64>,
    pub cost_share_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttributionReport {
    pub days: u32,
    pub total_tokens: u64,
    pub cache_read_tokens: u64,
    pub cost_usd: Option<f64>,
    pub by_project: Vec<Slice>,
    pub by_agent: Vec<Slice>,
    pub by_model: Vec<Slice>,
    /// Agents whose use could not be split by project.
    pub agents_without_projects: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Amount {
    tokens: u64,
    cost_usd: Option<f64>,
}

/// One agent's use over the period.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentUsage {
    agent: String,
    total: Amount,
    cache_read_tokens: u64,
    projects: BTreeMap<String, Amount>,
    models: BTreeMap<String, Amount>,
    has_projects: bool,
}

/// Parses `codexbar cost --provider <id> --group-by project --json`, keeping
/// days from `start` to `end` inclusive.
pub fn parse_codexbar(
    json: &str,
    start: NaiveDate,
    end: NaiveDate,
    home: &Path,
) -> Result<AgentUsage, SourceError> {
    #[derive(Deserialize)]
    struct Provider {
        provider: String,
        #[serde(default)]
        daily: Vec<DayRow>,
        #[serde(default)]
        projects: Vec<Project>,
    }
    #[derive(Deserialize)]
    struct Project {
        path: Option<String>,
        #[serde(default)]
        daily: Vec<DayRow>,
    }

    let providers: Vec<Provider> =
        serde_json::from_str(json).map_err(|_| SourceError::Unreadable)?;
    let provider = providers
        .into_iter()
        .find(|p| !p.daily.is_empty())
        .ok_or(SourceError::Missing)?;
    let mut usage = AgentUsage {
        agent: agent_name(&provider.provider).ok_or(SourceError::Unreadable)?,
        has_projects: !provider.projects.is_empty(),
        ..AgentUsage::default()
    };
    for row in rows_between(&provider.daily, start, end) {
        usage.total.add(row.amount());
        usage.cache_read_tokens += row.cache_read_tokens.unwrap_or(0);
        for model in row.model_breakdowns.iter().flatten() {
            if let Some(name) = safe_label(&model.model_name) {
                usage.models.entry(name).or_default().add(Amount {
                    tokens: model.total_tokens.unwrap_or(0),
                    cost_usd: model.cost,
                });
            }
        }
    }
    for project in &provider.projects {
        let Some(label) = project.path.as_deref().and_then(|p| project_label(p, home)) else {
            continue;
        };
        for row in rows_between(&project.daily, start, end) {
            usage
                .projects
                .entry(label.clone())
                .or_default()
                .add(row.amount());
        }
    }
    Ok(usage)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DayRow {
    date: String,
    #[serde(default)]
    total_tokens: u64,
    cache_read_tokens: Option<u64>,
    total_cost: Option<f64>,
    model_breakdowns: Option<Vec<ModelRow>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelRow {
    model_name: String,
    total_tokens: Option<u64>,
    cost: Option<f64>,
}

impl DayRow {
    fn amount(&self) -> Amount {
        Amount {
            tokens: self.total_tokens,
            cost_usd: self.total_cost,
        }
    }
}

/// Rows in the period, with a repeated day used once.
fn rows_between(
    rows: &[DayRow],
    start: NaiveDate,
    end: NaiveDate,
) -> impl Iterator<Item = &DayRow> {
    let mut seen = BTreeSet::new();
    rows.iter().filter(move |row| {
        row.date
            .parse::<NaiveDate>()
            .is_ok_and(|day| (start..=end).contains(&day) && seen.insert(day))
    })
}

impl Amount {
    fn add(&mut self, other: Amount) {
        self.tokens += other.tokens;
        if let Some(cost) = other.cost_usd {
            *self.cost_usd.get_or_insert(0.0) += cost;
        }
    }
}

/// Repo name for a working directory, or `None` if it names no project.
fn project_label(path: &str, home: &Path) -> Option<String> {
    /// Folders that hold projects rather than being one.
    const CONTAINERS: &[&str] = &[
        "projects",
        "code",
        "repos",
        "src",
        "workspace",
        "workspaces",
    ];

    let path = Path::new(path);
    if home.starts_with(path) {
        return None;
    }
    let mut parts: Vec<&str> = path
        .strip_prefix(home)
        .unwrap_or(path)
        .iter()
        .filter_map(|part| part.to_str())
        .filter(|part| *part != "/")
        .collect();
    // Agent worktrees inside a repo: <repo>/.claude/worktrees/<task>.
    if let Some(at) = parts.windows(2).position(|w| w == [".claude", "worktrees"]) {
        parts.truncate(at);
    }
    // Orca worktrees: orca/workspaces/<repo>/<task>.
    if let Some(at) = parts.windows(2).position(|w| w == ["orca", "workspaces"]) {
        return parts.get(at + 2).copied().and_then(safe_label);
    }
    // A folder inside a project: projects/<repo>/...
    if let Some(at) = parts.iter().position(|p| *p == "projects") {
        return parts.get(at + 1).copied().and_then(safe_label);
    }
    // Scratch folders named by a hash say nothing, so use what holds them.
    while parts
        .last()
        .is_some_and(|p| p.len() >= 16 && p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        parts.pop();
    }
    let name = parts.last()?;
    if CONTAINERS.contains(name) {
        return None;
    }
    safe_label(name)
}

impl AttributionReport {
    pub fn build(days: u32, usages: &[AgentUsage]) -> Self {
        let mut total = Amount::default();
        let mut projects: BTreeMap<String, Amount> = BTreeMap::new();
        let mut agents: BTreeMap<String, Amount> = BTreeMap::new();
        let mut models: BTreeMap<String, Amount> = BTreeMap::new();
        for usage in usages {
            total.add(usage.total);
            agents
                .entry(usage.agent.clone())
                .or_default()
                .add(usage.total);
            for (name, amount) in &usage.projects {
                projects.entry(name.clone()).or_default().add(*amount);
            }
            for (name, amount) in &usage.models {
                models.entry(name.clone()).or_default().add(*amount);
            }
        }
        Self {
            days,
            total_tokens: total.tokens,
            cache_read_tokens: usages.iter().map(|u| u.cache_read_tokens).sum(),
            cost_usd: total.cost_usd,
            by_project: slices(projects, total),
            by_agent: slices(agents, total),
            by_model: slices(models, total),
            agents_without_projects: usages
                .iter()
                .filter(|u| !u.has_projects)
                .map(|u| u.agent.clone())
                .collect(),
        }
    }
}

/// Reads local CodexBar cost logs only. API price estimates never enter billing.
pub struct AttributionSources<'a> {
    pub runner: &'a dyn CommandRunner,
    pub codexbar: PathBuf,
    pub home: PathBuf,
}

impl AttributionSources<'_> {
    pub fn collect(&self, days: u32, now: i64) -> Result<AttributionReport, SourceError> {
        let end = local_today(now).ok_or(SourceError::Unreadable)?;
        let start = end - Days::new(u64::from(days.max(1)) - 1);
        let read = |provider: &str| {
            let args = [
                "cost",
                "--provider",
                provider,
                "--days",
                &days.to_string(),
                "--group-by",
                "project",
                "--json",
            ];
            let spec = CommandSpec::new(&self.codexbar, &args, CODEXBAR_TIMEOUT_SECS);
            let output = self.runner.run(&spec).ok()?;
            if !output.success() {
                return None;
            }
            let usage = parse_codexbar(&output.stdout, start, end, &self.home).ok()?;
            (usage.agent == agent_name(provider)?).then_some(usage)
        };
        let usages: Vec<AgentUsage> = std::thread::scope(|scope| {
            let reads: Vec<_> = LOCAL_LOG_PROVIDERS
                .iter()
                .map(|provider| scope.spawn(move || read(provider)))
                .collect();
            reads
                .into_iter()
                .filter_map(|handle| handle.join().ok().flatten())
                .collect()
        });

        if usages.is_empty() {
            return Err(SourceError::Missing);
        }
        Ok(AttributionReport::build(days, &usages))
    }
}

/// Turns amounts into shares of `total`, adding a slice for what is left over.
/// If the parts add up to more than the total, shares are of the parts instead,
/// so they never exceed 100%.
fn slices(parts: BTreeMap<String, Amount>, total: Amount) -> Vec<Slice> {
    let mut named = Amount::default();
    parts.values().for_each(|a| named.add(*a));
    let all_tokens = total.tokens.max(named.tokens);
    let named_cost = named.cost_usd.unwrap_or(0.0);
    let all_cost = total.cost_usd.unwrap_or(0.0).max(named_cost);

    let slice = |kind, label, amount: Amount| Slice {
        kind,
        label,
        tokens: amount.tokens,
        token_share_pct: if all_tokens == 0 {
            0.0
        } else {
            amount.tokens as f64 / all_tokens as f64 * 100.0
        },
        cost_usd: amount.cost_usd,
        cost_share_pct: amount
            .cost_usd
            .filter(|_| all_cost > 0.0)
            .map(|cost| cost / all_cost * 100.0),
    };

    let mut out: Vec<Slice> = parts
        .into_iter()
        .filter(|(_, a)| a.tokens > 0 || a.cost_usd.is_some_and(|c| c > 0.0))
        .map(|(label, amount)| slice(SliceKind::Named, label, amount))
        .collect();
    out.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.label.cmp(&b.label)));

    // Below half a cent is rounding, not a real remainder.
    let cost_left = Some(all_cost - named_cost).filter(|cost| *cost >= 0.005);
    let tokens_left = all_tokens - named.tokens;
    if tokens_left > 0 || cost_left.is_some() {
        let rest = Amount {
            tokens: tokens_left,
            cost_usd: cost_left,
        };
        out.push(slice(SliceKind::Unattributed, String::new(), rest));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandError, CommandOutput};
    use serde_json::{Value, json};

    const HOME: &str = "/Users/fakeuser";

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn parse(value: Value) -> AgentUsage {
        parse_codexbar(
            &value.to_string(),
            day("2026-12-14"),
            day("2026-12-20"),
            Path::new(HOME),
        )
        .unwrap()
    }

    fn row(date: &str, tokens: u64, cost: f64) -> Value {
        json!({"date": date, "totalTokens": tokens, "cacheReadTokens": tokens / 2, "totalCost": cost,
               "modelBreakdowns": [{"modelName": "model-a", "totalTokens": tokens, "cost": cost}]})
    }

    fn claude() -> Value {
        json!([{
            "provider": "claude",
            "daily": [row("2026-12-13", 9999, 99.0), row("2026-12-14", 600, 6.0), row("2026-12-20", 400, 4.0)],
            "projects": [
                {"path": "/Users/fakeuser/projects/alpha", "daily": [row("2026-12-13", 9999, 99.0), row("2026-12-14", 500, 5.0)]},
                {"path": "/Users/fakeuser/orca/workspaces/alpha/some-task", "daily": [row("2026-12-20", 200, 2.0)]},
                {"path": "/Users/fakeuser/projects/beta/web", "daily": [row("2026-12-20", 100, 1.0)]},
                {"path": "/Users/fakeuser", "daily": [row("2026-12-20", 50, 0.5)]}
            ]
        }])
    }

    fn slice<'a>(slices: &'a [Slice], label: &str) -> &'a Slice {
        slices
            .iter()
            .find(|s| s.label == label)
            .unwrap_or_else(|| panic!("no slice {label:?} in {slices:?}"))
    }

    #[test]
    fn days_outside_the_period_are_left_out() {
        let report = AttributionReport::build(7, &[parse(claude())]);
        assert_eq!(report.total_tokens, 1000);
        assert_eq!(report.cache_read_tokens, 500);
        assert_eq!(report.cost_usd, Some(10.0));
    }

    #[test]
    fn worktrees_count_toward_their_repo() {
        let report = AttributionReport::build(7, &[parse(claude())]);
        let alpha = slice(&report.by_project, "alpha");
        assert_eq!((alpha.tokens, alpha.cost_usd), (700, Some(7.0)));
        assert_eq!(alpha.token_share_pct, 70.0);
        assert_eq!(alpha.cost_share_pct, Some(70.0));
        assert_eq!(slice(&report.by_project, "beta").tokens, 100);
    }

    #[test]
    fn use_without_a_project_stays_visible() {
        let report = AttributionReport::build(7, &[parse(claude())]);
        let rest = slice(&report.by_project, "");
        assert_eq!(rest.kind, SliceKind::Unattributed);
        assert_eq!((rest.tokens, rest.cost_usd), (200, Some(2.0)));
        let total: u64 = report.by_project.iter().map(|s| s.tokens).sum();
        assert_eq!(total, report.total_tokens);
    }

    #[test]
    fn named_slices_come_first_largest_first() {
        let report = AttributionReport::build(7, &[parse(claude())]);
        let labels: Vec<_> = report.by_project.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["alpha", "beta", ""]);
    }

    #[test]
    fn a_repeated_day_is_counted_once() {
        let usage = parse(json!([{
            "provider": "codex",
            "daily": [row("2026-12-20", 100, 1.0), row("2026-12-20", 100, 1.0)],
            "projects": []
        }]));
        assert_eq!(usage.total.tokens, 100);
    }

    #[test]
    fn project_rows_above_the_total_never_give_negative_or_over_100_shares() {
        let report = AttributionReport::build(
            7,
            &[parse(json!([{
                "provider": "codex",
                "daily": [row("2026-12-20", 100, 1.0)],
                "projects": [
                    {"path": "/Users/fakeuser/projects/a", "daily": [row("2026-12-20", 100, 1.0)]},
                    {"path": "/Users/fakeuser/projects/b", "daily": [row("2026-12-20", 100, 1.0)]}
                ]
            }]))],
        );
        assert_eq!(report.by_project.len(), 2);
        assert!(report.by_project.iter().all(|s| s.token_share_pct == 50.0));
        assert!(
            report
                .by_project
                .iter()
                .all(|s| s.cost_share_pct == Some(50.0))
        );
    }

    #[test]
    fn unpriced_use_has_unknown_cost_not_zero() {
        let report = AttributionReport::build(
            7,
            &[parse(json!([{
                "provider": "codex",
                "daily": [{"date": "2026-12-20", "totalTokens": 100}],
                "projects": [{"path": "/Users/fakeuser/projects/a", "daily": [{"date": "2026-12-20", "totalTokens": 100}]}]
            }]))],
        );
        assert_eq!(report.cost_usd, None);
        assert_eq!(report.by_project[0].cost_usd, None);
        assert_eq!(report.by_project[0].cost_share_pct, None);
    }

    #[test]
    fn local_agent_without_project_data_stays_unattributed() {
        let other = parse(
            json!([{"provider":"antigravity","daily":[{"date":"2026-12-18","totalTokens":3000,"totalCost":30.0}]}]),
        );
        let report = AttributionReport::build(7, &[parse(claude()), other]);
        assert_eq!(report.total_tokens, 4000);
        assert_eq!(report.cost_usd, Some(40.0));
        assert_eq!(slice(&report.by_project, "").tokens, 3200);
        assert_eq!(report.agents_without_projects, ["Antigravity"]);
    }

    #[test]
    fn project_names_never_reveal_the_user_or_a_path() {
        let home = Path::new(HOME);
        for (path, expected) in [
            ("/Users/fakeuser/projects/alpha/src", Some("alpha")),
            (
                "/Users/fakeuser/orca/workspaces/alpha/task-1",
                Some("alpha"),
            ),
            (
                "/Users/fakeuser/code/gamma/.claude/worktrees/fix-1",
                Some("gamma"),
            ),
            ("/Users/fakeuser/code/delta/", Some("delta")),
            (
                "/Users/fakeuser/scratch/9190343359fc6dd1e26f88f5b2df8a3a",
                Some("scratch"),
            ),
            ("/Users/fakeuser", None),
            ("/Users/fakeuser/", None),
            ("/Users/fakeuser/projects", None),
            ("/Users", None),
            ("/", None),
            ("", None),
            ("/Users/fakeuser/fake.person@example.com", None),
        ] {
            assert_eq!(project_label(path, home).as_deref(), expected, "{path:?}");
        }
    }

    #[test]
    fn empty_and_malformed_output_are_told_apart() {
        let parse =
            |text| parse_codexbar(text, day("2026-12-14"), day("2026-12-20"), Path::new(HOME));
        assert_eq!(parse("[]"), Err(SourceError::Missing));
        assert_eq!(
            parse(r#"[{"provider": "codex", "error": {"message": "x"}}]"#),
            Err(SourceError::Missing)
        );
        assert_eq!(parse("Usage: codexbar"), Err(SourceError::Unreadable));
    }

    struct Codexbar(Option<Value>);

    impl CommandRunner for Codexbar {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            let is_claude = spec.args.iter().any(|a| a == "claude");
            match (&self.0, is_claude) {
                (Some(value), true) => Ok(CommandOutput {
                    exit_code: Some(0),
                    stdout: value.to_string(),
                    stderr: String::new(),
                }),
                _ => Err(CommandError::NotStarted),
            }
        }
    }

    // 2026-12-20 01:00 in Brisbane, still the 19th in UTC.
    const NOW: i64 = 1_797_692_400;

    fn collect(codexbar: Option<Value>) -> Result<AttributionReport, SourceError> {
        AttributionSources {
            runner: &Codexbar(codexbar),
            codexbar: "/synthetic/codexbar".into(),
            home: HOME.into(),
        }
        .collect(7, NOW)
    }

    #[test]
    fn period_ends_today_in_brisbane() {
        let report = collect(Some(claude())).unwrap();
        assert_eq!(report.total_tokens, 1000, "14 to 20 December");
    }

    #[test]
    fn provider_mismatch_and_missing_cli_do_not_fabricate_usage() {
        let mut wrong = claude();
        wrong[0]["provider"] = json!("codex");
        assert_eq!(collect(Some(wrong)), Err(SourceError::Missing));
        assert_eq!(collect(None), Err(SourceError::Missing));
    }

    #[test]
    #[ignore = "reads local CodexBar cost logs, no account quota requests"]
    fn local_codexbar_counts() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let sources = AttributionSources {
            runner: &crate::command::SystemRunner::new(&home),
            codexbar: crate::ai_usage::codexbar_binary(&home),
            home,
        };
        let report = sources
            .collect(7, learnforge_core::unix_seconds_now())
            .unwrap();
        println!(
            "providers={} projects={} models={} estimated={}",
            report.by_agent.len(),
            report.by_project.len(),
            report.by_model.len(),
            report.cost_usd.is_some()
        );
        assert!(!report.by_agent.is_empty());
    }

    #[test]
    fn report_without_any_use_is_empty_not_nan() {
        let report = AttributionReport::build(7, &[]);
        assert_eq!(report.total_tokens, 0);
        assert!(report.by_project.is_empty());
    }
}
