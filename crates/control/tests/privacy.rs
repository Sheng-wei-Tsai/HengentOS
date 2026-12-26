//! Plants personal data in every source and checks that none of it comes out.

use hengentos_control::actions::ActionGate;
use hengentos_control::ai_usage::{AiUsageAdapter, load_quotas};
use hengentos_control::attribution::{AttributionReport, parse_codexbar};
use hengentos_control::budget;
use hengentos_control::catalog::{Catalog, Tools};
use hengentos_control::command::SystemRunner;
use hengentos_control::git::RepoDir;
use hengentos_control::local_modules::{CareerCounts, LearningCounts, career, learning};
use hengentos_control::mission::{MissionPaths, MissionSources};
use hengentos_control::security::{SecurityAdapter, default_db};
use hengentos_control::security_detail::read_detail;
use hengentos_control::spend_history::{load_history, record_month};
use hengentos_control::subscriptions::{SubscriptionsAdapter, load_editor};
use hengentos_control::sync::read_repos;
use hengentos_control::today::top_three;
use hengentos_control::{ModuleId, PlannedModule, Registry, SourceError};
use learnforge_core::AppPaths;
use serde_json::json;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use hengentos_control::confirm::{Confirm, ConfirmRequest, Lang, confirm_text};

/// Clicks "Run" in the native dialog and keeps what it showed.
#[derive(Default)]
struct Yes(Mutex<Vec<ConfirmRequest>>);

impl Confirm for Yes {
    fn confirm(&self, request: &ConfirmRequest) -> bool {
        self.0.lock().unwrap().push(request.clone());
        true
    }
}

const NOW: i64 = 1_797_750_600;
const PLANTED: &[&str] = &[
    "fake.person@example.com",
    "sk-ant-fake000",
    "Synthetic Hidden Pty Ltd",
    "Synthetic Hidden Subscription",
    "SYNTHETIC RESUME BODY",
    "/Users/",
    "fakeuser",
    "Library/",
];

fn assert_clean(what: &str, value: &impl serde::Serialize) {
    let text = serde_json::to_string(value).unwrap();
    for planted in PLANTED {
        assert!(!text.contains(planted), "{what} leaks {planted:?}: {text}");
    }
}

fn plant(home: &Path) {
    let paths = AppPaths::new(home);
    let db = default_db(home);
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::create_dir_all(paths.state_dir()).unwrap();

    let scan = json!({
        "score": 50,
        "findings": [{"severity": "critical", "category": "secrets",
            "title": "sk-ant-fake000 in /Users/fakeuser/app", "detail": "fake.person@example.com",
            "remediation": "SYNTHETIC RESUME BODY"},
            {"severity": "high", "category": "network",
            "title": "Listener for fake.person@example.com",
            "detail": "/Users/fakeuser/bin/server --key sk-ant-fake000",
            "remediation": "lsof -nP -iTCP:8080 in /Users/fakeuser"}],
        "packages": [{"name": "/Users/fakeuser/pkg", "outdated": true, "source": "brew"}],
        "intel": [{"severity": "high", "matched_assets": ["/Users/fakeuser/pkg"]}],
        "apps": [{"name": "Synthetic Hidden Pty Ltd", "path": "/Users/fakeuser/Library/x"}]
    });
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE snapshots (id INTEGER PRIMARY KEY, created_at TEXT, mode TEXT, payload TEXT)",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO snapshots VALUES (1, '2026-12-20 07:00:00', 'manual', ?1)",
        [scan.to_string()],
    )
    .unwrap();

    let write = |path: std::path::PathBuf, value: serde_json::Value| {
        std::fs::write(path, value.to_string()).unwrap();
    };
    write(
        paths.state_dir().join("codexbar-quotas.json"),
        json!({
            "claude": {"at": NOW, "windows": [[98, 300, NOW + 60]], "email": "fake.person@example.com"},
            "fake.person@example.com": {"at": NOW, "windows": [[99, 300, 0]]}
        }),
    );
    write(
        paths.subscriptions(),
        json!([
            {"name": "fake.person@example.com", "price": 5, "currency": "AUD", "frequency": "monthly",
             "renewalDate": "2026-12-22", "paymentMethod": "sk-ant-fake000"},
            {"name": "Synthetic Hidden Subscription", "price": 5, "currency": "AUD", "frequency": "monthly",
             "renewalDate": "2026-12-22", "paymentMethod": "sk-ant-fake000"}
        ]),
    );
    write(
        paths.settings(),
        json!({"monthly_budget_aud": 4.0, "life_ops_ledger_path": null}),
    );
}

#[test]
fn planted_personal_data_never_reaches_the_ui() {
    let home = std::env::temp_dir().join(format!("hengentos-privacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    plant(&home);
    let paths = AppPaths::new(&home);

    let spend = SubscriptionsAdapter::new(&paths);
    let mut registry = Registry::default();
    registry.register(SecurityAdapter::new(default_db(&home)));
    registry.register(AiUsageAdapter::new(paths.state_dir()));
    registry.register(spend.clone());
    registry.register(learning(|| {
        Ok(LearningCounts {
            due_now: 1,
            domains: vec![("/Users/fakeuser".into(), 0)],
            ..LearningCounts::default()
        })
    }));
    registry.register(career(|| {
        Ok(CareerCounts {
            followups_due: 1,
            missing_skills: vec!["fake.person@example.com".into()],
            ..CareerCounts::default()
        })
    }));
    registry.register(PlannedModule(ModuleId::Mailroom));

    let cards = registry.collect(NOW);
    assert_eq!(cards.len(), 6);
    assert!(
        cards
            .iter()
            .all(|c| c.error.is_none() || c.error == Some(SourceError::Planned)),
        "every planted source must actually be read: {cards:?}"
    );
    assert_clean("cards", &cards);
    assert_eq!(top_three(&cards).len(), 3);
    assert_clean("today", &top_three(&cards));

    // The local drawer shows mac-sentinel's own text, so its advice may appear,
    // but never a key, an email, a home folder or a secret's command line.
    let detail = read_detail(&default_db(&home), &home).unwrap();
    assert_eq!(detail.findings.len(), 2);
    let text = serde_json::to_string(&detail).unwrap();
    for leak in [
        "sk-ant-fake000",
        "fake.person@example.com",
        "/Users/",
        "fakeuser",
    ] {
        assert!(!text.contains(leak), "drawer leaks {leak:?}: {text}");
    }
    assert_clean("quotas", &load_quotas(&paths.state_dir(), NOW).unwrap());
    let summary = spend.summary(NOW).unwrap();
    assert_eq!(summary.renewals.len(), 2);
    // An email address used as a subscription name must still be hidden in `spend`,
    // and payment fields must never leak there either.
    let spend_text = serde_json::to_string(&summary).unwrap();
    for leak in [
        "fake.person@example.com",
        "sk-ant-fake000",
        "/Users/",
        "fakeuser",
        "Library/",
    ] {
        assert!(
            !spend_text.contains(leak),
            "spend leaks {leak:?}: {spend_text}"
        );
    }
    // Renewal names stay in the local window. Cards, today, history and budget
    // are the shapes that could leak into an export, and they carry none.
    let history = record_month(&paths, &summary, NOW).unwrap();
    assert_clean("history", &history);
    assert_clean(
        "history file",
        &load_history(&paths.spend_history()).unwrap(),
    );
    let budget = spend.budget_status(Some(&summary));
    assert_clean("budget", &budget);
    assert_eq!(budget::load_limit(&paths.settings()), Some(4.0));
    let editor = load_editor(&paths).unwrap();
    assert!(
        editor
            .rows
            .iter()
            .any(|row| row.name == "Synthetic Hidden Subscription")
    );

    let day = "2026-12-20".parse().unwrap();
    let usage = parse_codexbar(
        &json!([{"provider": "claude", "daily": [{"date": "2026-12-20", "totalTokens": 9,
                 "modelBreakdowns": [{"modelName": "sk-ant-fake000", "totalTokens": 9}]}],
                 "projects": [
                    {"path": "/Users/fakeuser", "name": "fakeuser", "daily": [{"date": "2026-12-20", "totalTokens": 3}]},
                    {"path": "/Users/fakeuser/fake.person@example.com", "daily": [{"date": "2026-12-20", "totalTokens": 3}]},
                    {"path": "/Users/fakeuser/projects/alpha", "daily": [{"date": "2026-12-20", "totalTokens": 3}]}
                 ]}])
        .to_string(),
        day,
        day,
        Path::new("/Users/fakeuser"),
    )
    .unwrap();
    assert_clean("attribution", &AttributionReport::build(7, &[usage]));

    let gate = ActionGate::new(
        Catalog::new(&Tools {
            uv: Some("/synthetic/uv".into()),
            sentinel_project: Some("/Users/fakeuser/mac-sentinel".into()),
            ..Tools::default()
        }),
        Box::new(SystemRunner::new(&home)),
        paths.action_audit(),
        "/Users/fakeuser".into(),
    );
    assert_clean("actions", &gate.actions());
    assert_clean("preview", &gate.preview("security.rescan", NOW).unwrap());

    std::fs::remove_dir_all(&home).unwrap();
}

const GIT: &str = "/usr/bin/git";

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new(GIT)
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=fakeuser",
            "-c",
            "user.email=fake.person@example.com",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", "2026-12-01T12:00:00Z")
        .env("GIT_AUTHOR_DATE", "2026-12-01T12:00:00Z")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// Mission Control shows sentences from private notes, so secrets inside those
/// sentences must be cut out while the rest stays readable.
#[test]
fn secrets_inside_notes_and_commits_never_reach_mission_control_or_the_audit_log() {
    let secret =
        "with sk-ant-fake000aaaabbbbccccdddd for fake.person@example.com in /Users/fakeuser/app";
    let home = std::env::temp_dir().join(format!("hengentos-mission-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let paths = MissionPaths {
        pm_dir: home.join("pm"),
        home: home.clone(),
        projects_dir: home.join("projects"),
        courses_dir: home.join("courses"),
    };
    let with_notes = paths.projects_dir.join("with-notes");
    let without_notes = paths.projects_dir.join("without-notes");
    let course = paths.courses_dir.join("course");
    for repo in [&with_notes, &without_notes, &course] {
        std::fs::create_dir_all(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "").unwrap();
        git(repo, &["add", "."]);
        git(repo, &["commit", "-q", "-m", &format!("Deploy {secret}")]);
    }
    std::fs::write(
        with_notes.join("HANDOFF.md"),
        format!("## Shipped Features\n- 2026-12-19: Signed in {secret}\n\n## Immediate Next Action\n- Rotate {secret}\n"),
    )
    .unwrap();
    std::fs::write(
        without_notes.join("PLAN.md"),
        format!("- [x] Start\n- [ ] Call {secret}\n"),
    )
    .unwrap();

    let runner = SystemRunner::new(&home);
    let mission = MissionSources {
        runner: &runner,
        git: Path::new(GIT),
        orca: None,
        paths: &paths,
        reviews: &[],
        tracks: &[],
    }
    .collect(NOW);
    let text = serde_json::to_string(&mission).unwrap();
    for word in ["Deploy", "Signed in", "Rotate", "Call"] {
        assert!(text.contains(word), "{word} must be read: {text}");
    }
    assert_clean("mission control", &mission);

    let repo = RepoDir {
        name: "with-notes".into(),
        path: with_notes,
    };
    let synced = read_repos(&runner, Path::new(GIT), std::slice::from_ref(&repo));
    assert_clean("sync", &synced);

    // A fetch from a remote that isn't there fails, and is still recorded.
    let audit = home.join("state/audit.jsonl");
    let gate = ActionGate::new(
        Catalog::new(&Tools {
            git: Some(GIT.into()),
            sync_repos: vec![repo],
            ..Tools::default()
        }),
        Box::new(SystemRunner::new(&home)),
        audit.clone(),
        home.clone(),
    );
    let preview = gate.preview("sync.with-notes.check", NOW).unwrap();
    let dialog = Yes::default();
    let outcome = gate
        .approve(&preview.approval.unwrap().token, NOW, &dialog)
        .unwrap();
    assert!(!outcome.success);
    let shown = dialog.0.lock().unwrap().clone();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].command.contains("fetch"), "{shown:?}");
    assert_clean("native dialog", &shown);
    for lang in [Lang::En, Lang::Zh] {
        assert_clean("native dialog text", &confirm_text(&shown[0], lang));
    }
    assert_eq!(gate.recent(5).len(), 1);
    assert_clean("recent actions", &gate.recent(5));
    let log = std::fs::read_to_string(&audit).unwrap();
    assert!(!log.contains(home.to_str().unwrap()), "{log}");

    std::fs::remove_dir_all(&home).unwrap();
}
