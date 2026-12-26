//! Push and merge against real repos in a temporary folder. The "remote" is a
//! bare repo next to them, and agentos-pm is only recorded, never run.

use hengentos_control::actions::{ActionError, ActionGate, ActionPreview};
use hengentos_control::catalog::{Catalog, Tools};
use hengentos_control::command::{
    CommandError, CommandOutput, CommandRunner, CommandSpec, SystemRunner,
};
use hengentos_control::confirm::{Confirm, ConfirmRequest};
use hengentos_control::git::RepoDir;
use hengentos_control::plan::{Blocked, UndoKind};
use hengentos_control::project_tests::TestTools;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_800_000_000;

/// Clicks "Run" in the native dialog.
struct Yes;

impl Confirm for Yes {
    fn confirm(&self, _: &ConfirmRequest) -> bool {
        true
    }
}
const GIT: &str = "/usr/bin/git";

struct Recorder {
    git: SystemRunner,
    calls: Arc<Mutex<Vec<String>>>,
}

impl CommandRunner for Recorder {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        self.calls.lock().unwrap().push(spec.display());
        if spec.program.ends_with("git") {
            return self.git.run(spec);
        }
        if spec.program.ends_with("cargo") {
            let dir = spec.dir.as_ref().unwrap();
            // Stands in for work that lands while the tests run.
            if dir.join("edit-during-tests").exists() {
                std::fs::write(dir.join("a.txt"), "late edit").unwrap();
            }
            return Ok(CommandOutput {
                exit_code: Some(if dir.join("broken").exists() { 101 } else { 0 }),
                stdout: "test result".into(),
                stderr: String::new(),
            });
        }
        assert!(spec.program.ends_with("agentos-pm"), "{spec:?}");
        Ok(CommandOutput {
            exit_code: Some(0),
            stdout: "merged".into(),
            stderr: String::new(),
        })
    }
}

struct World {
    dir: PathBuf,
    gate: ActionGate,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl World {
    /// `app` on `main`, pushed to a bare `origin`.
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("hengentos-repo-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let repo = RepoDir {
            name: "app".into(),
            path: dir.join("app"),
        };
        let tools = Tools {
            git: Some(GIT.into()),
            agentos_pm: Some("/synthetic/agentos-pm".into()),
            sync_repos: vec![repo.clone()],
            projects: vec![repo],
            board: dir.join("board.json"),
            tests: TestTools {
                cargo: Some("/synthetic/cargo".into()),
                ..TestTools::default()
            },
            ..Tools::default()
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runner = Recorder {
            git: SystemRunner::new(&dir),
            calls: calls.clone(),
        };
        let gate = ActionGate::new(
            Catalog::new(&tools),
            Box::new(runner),
            dir.join("state/audit.jsonl"),
            dir.clone(),
        );
        let world = Self { dir, gate, calls };
        world.git(".", &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        world.git(".", &["init", "-q", "-b", "main", "app"]);
        world.commit("app", "a.txt", "one\n", "feat: start");
        world.git("app", &["remote", "add", "origin", "../origin.git"]);
        world.git("app", &["push", "-q", "origin", "main"]);
        world
    }

    fn git(&self, folder: &str, args: &[&str]) -> String {
        let output = Command::new(GIT)
            .arg("-C")
            .arg(self.dir.join(folder))
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=s@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    fn commit(&self, folder: &str, file: &str, text: &str, subject: &str) {
        std::fs::write(self.dir.join(folder).join(file), text).unwrap();
        self.git(folder, &["add", file]);
        self.git(folder, &["commit", "-q", "-m", subject]);
    }

    fn preview(&self, action: &str) -> ActionPreview {
        self.gate.preview(action, NOW).unwrap()
    }

    fn remote(&self, branch: &str) -> Option<String> {
        let list = self.git(
            "origin.git",
            &["branch", "--format=%(refname:short) %(objectname)"],
        );
        let line = list
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{branch} ")))?;
        Some(line.to_string())
    }

    /// A child worktree with one commit.
    fn child(&self, text: &str) {
        self.git(
            "app",
            &["worktree", "add", "-q", "-b", "orca/login", "../login"],
        );
        self.commit("login", "a.txt", text, "feat(auth): add login");
    }
}

const PUSH: &str = "sync.app.push";
const MERGE: &str = "project.app.merge.login";

#[test]
fn a_backup_of_main_goes_to_another_branch() {
    let world = World::new();
    let before = world.remote("main");
    world.commit("app", "b.txt", "two\n", "feat: second");
    world.commit("app", "c.txt", "three\n", "feat: third");
    std::fs::write(world.dir.join("app/open.txt"), "").unwrap();

    let preview = world.preview(PUSH);
    assert!(preview.plan[0].starts_with("main → origin/backup/main (2 commits)"));
    assert!(preview.plan[1].ends_with("feat: third"));
    assert_eq!(preview.notes, ["Not included: 1 uncommitted files"]);
    assert_eq!(preview.undo.kind, UndoKind::Published);
    assert_eq!(world.remote("backup/main"), None, "a preview sends nothing");

    let outcome = world
        .gate
        .approve(&preview.approval.unwrap().token, NOW, &Yes)
        .unwrap();
    assert!(outcome.success, "{outcome:?}");
    assert_eq!(world.remote("main"), before);
    assert_eq!(
        world.remote("backup/main"),
        Some(world.git("app", &["rev-parse", "HEAD"]))
    );
    assert!(
        !world
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.contains("force"))
    );

    let again = world.preview(PUSH);
    assert_eq!(
        (again.approval, again.blocked),
        (None, None),
        "nothing left to send"
    );
}

#[test]
fn a_feature_branch_keeps_its_name() {
    let world = World::new();
    world.git("app", &["switch", "-q", "-c", "feat/x"]);
    world.commit("app", "b.txt", "two\n", "feat: second");
    let preview = world.preview(PUSH);
    assert!(preview.plan[0].starts_with("feat/x → origin/feat/x (1 commits)"));
}

#[test]
fn commits_that_seem_to_hold_a_key_are_not_sent() {
    let world = World::new();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    world.commit("app", "conf.txt", &key, "chore: config");
    // Removing it later doesn't take it out of the history.
    world.commit("app", "conf.txt", "", "chore: clean");
    let preview = world.preview(PUSH);
    assert_eq!(preview.blocked, Some(Blocked::LooksLikeKeys));
    assert_eq!(preview.approval, None);
    assert!(!serde_json::to_string(&preview).unwrap().contains(&key));
}

#[test]
fn push_needs_a_branch_a_remote_and_one_comparison() {
    let blocked = |change: &dyn Fn(&World)| {
        let world = World::new();
        world.commit("app", "b.txt", "two\n", "feat: second");
        change(&world);
        world.preview(PUSH).blocked
    };
    let never = blocked(&|w| {
        w.git("app", &["update-ref", "-d", "refs/remotes/origin/main"]);
    });
    assert_eq!(never, Some(Blocked::NeverCompared));
    let no_remote = blocked(&|w| {
        w.git("app", &["remote", "remove", "origin"]);
    });
    assert_eq!(no_remote, Some(Blocked::NoRemote));
    let detached = blocked(&|w| {
        w.git("app", &["switch", "-q", "--detach"]);
    });
    assert_eq!(detached, Some(Blocked::NoBranch));
}

#[test]
fn a_commit_made_after_the_preview_voids_the_push() {
    let world = World::new();
    world.commit("app", "b.txt", "two\n", "feat: second");
    let token = world.preview(PUSH).approval.unwrap().token;
    world.commit("app", "c.txt", "three\n", "feat: unseen");
    assert_eq!(
        world.gate.approve(&token, NOW, &Yes),
        Err(ActionError::PlanChanged)
    );
    assert_eq!(world.remote("backup/main"), None);
}

#[test]
fn a_merge_goes_through_agentos_pm_without_starting_an_agent() {
    let world = World::new();
    world.child("one\ntwo\n");
    std::fs::write(world.dir.join("login/HANDOFF.md"), "").unwrap();
    let preview = world.preview(MERGE);
    assert_eq!(preview.blocked, None);
    assert_eq!(
        preview.command,
        "agentos-pm approve --repo=app --child=login --feature=add login --no-launch --no-notify"
    );
    assert!(preview.plan[0].starts_with("orca/login → main (1 commits"));
    assert!(preview.plan.iter().any(|line| line.contains("a.txt")));
    let calls = world.calls.lock().unwrap().clone();
    assert!(
        !calls.iter().any(|call| call.contains("agentos-pm")),
        "a preview only reads"
    );

    // The card's title, so agentos-pm closes that card.
    std::fs::write(
        world.dir.join("board.json"),
        r#"{"cards":[{"repo":"app","title":"Login screen","column":"in_review","child_worktree":"login"}]}"#,
    )
    .unwrap();
    let preview = world.preview(MERGE);
    assert!(preview.command.contains("--feature=Login screen "));
    let outcome = world
        .gate
        .approve(&preview.approval.unwrap().token, NOW, &Yes)
        .unwrap();
    assert!(outcome.success);
    assert_eq!(world.gate.recent(1)[0].action, MERGE);
}

#[test]
fn a_merge_that_could_lose_work_is_blocked() {
    let blocked = |change: &dyn Fn(&World)| {
        let world = World::new();
        world.child("child\n");
        change(&world);
        let preview = world.preview(MERGE);
        assert_eq!(preview.approval.is_none(), preview.blocked.is_some());
        preview.blocked
    };
    assert_eq!(blocked(&|_| ()), None);
    assert_eq!(
        blocked(&|w| w.commit("app", "a.txt", "main\n", "fix: same line")),
        Some(Blocked::Conflicts)
    );
    assert_eq!(
        blocked(&|w| std::fs::write(w.dir.join("app/a.txt"), "edit").unwrap()),
        Some(Blocked::MainHasChanges)
    );
    assert_eq!(
        blocked(&|w| std::fs::write(w.dir.join("login/new.txt"), "").unwrap()),
        Some(Blocked::ChildHasChanges)
    );
    assert_eq!(
        blocked(&|w| {
            w.git("app", &["switch", "-q", "-c", "other"]);
        }),
        Some(Blocked::MainOnOtherBranch)
    );
}

#[test]
fn new_work_after_the_preview_voids_the_merge() {
    let world = World::new();
    world.child("child\n");
    let token = world.preview(MERGE).approval.unwrap().token;
    world.commit("login", "a.txt", "child 2\n", "feat: unseen");
    assert_eq!(
        world.gate.approve(&token, NOW, &Yes),
        Err(ActionError::PlanChanged)
    );
}

#[test]
fn only_real_child_worktrees_can_be_merged() {
    let world = World::new();
    for id in [
        "project.app.merge.",
        "project.other.merge.login",
        "project.app.merge.--help",
    ] {
        assert_eq!(
            world.gate.preview(id, NOW),
            Err(ActionError::UnknownAction),
            "{id}"
        );
    }
    assert_eq!(
        world.gate.preview(MERGE, NOW),
        Err(ActionError::UnknownAction)
    );
}

/// Whether agentos-pm merged, after the child got these files.
fn merge_with(files: &[&str]) -> (bool, World) {
    let world = World::new();
    world.child("child\n");
    for file in files {
        world.commit("login", file, "", "chore: add file");
    }
    let preview = world.preview(MERGE);
    assert!(preview.command.contains("cargo test --workspace"));
    let token = preview.approval.unwrap().token;
    let outcome = world.gate.approve(&token, NOW, &Yes).unwrap();
    let calls = world.calls.lock().unwrap().clone();
    let has_merged = calls.iter().any(|call| call.starts_with("agentos-pm"));
    assert_eq!(outcome.success, has_merged);
    (has_merged, world)
}

#[test]
fn a_merge_runs_the_tests_first() {
    let (has_merged, world) = merge_with(&["Cargo.toml"]);
    assert!(has_merged);
    let calls = world.calls.lock().unwrap().clone();
    let at = |text: &str| calls.iter().position(|call| call.contains(text)).unwrap();
    assert!(at("cargo test") < at("agentos-pm approve"));
}

#[test]
fn failed_tests_stop_the_merge() {
    assert!(!merge_with(&["Cargo.toml", "broken"]).0);
}

#[test]
fn work_that_was_not_tested_stops_the_merge() {
    assert!(!merge_with(&["Cargo.toml", "edit-during-tests"]).0);
}

#[test]
fn the_preview_says_what_the_tests_do_not_cover() {
    let world = World::new();
    world.child("child\n");
    assert!(world.preview(MERGE).notes[0].starts_with("No tests found"));
    world.commit("login", "Cargo.toml", "", "chore: crate");
    assert!(world.preview(MERGE).notes.is_empty());
    world.commit("app", "other.txt", "", "feat: newer");
    assert!(world.preview(MERGE).notes[0].starts_with("main has 1 commits"));
    // A project with tests is never merged untested.
    world.commit("login", "go.mod", "", "chore: go");
    assert_eq!(world.preview(MERGE).blocked, Some(Blocked::TestToolMissing));
}
