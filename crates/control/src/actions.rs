//! The gate in front of every action, and the record of what was approved.
//!
//! An action runs only with a token from a preview of that same action. The
//! token works once, expires, and is refused if the plan has changed since.

use crate::catalog::{ActionDescriptor, Catalog, Effect};
use crate::command::{CommandError, CommandOutput, CommandRunner};
use crate::confirm::{Confirm, ConfirmRequest};
use crate::load::{Load, LoadCheck};
use crate::plan::{Blocked, Found, Step, Undo};
use crate::redact::redact_output;
use learnforge_core::agentos::ensure_private_dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// How long an approval stays valid after its preview.
const TOKEN_TTL_SECS: i64 = 5 * 60;
const MAX_LINES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionError {
    UnknownAction,
    /// The tool this action needs is not installed.
    Unavailable,
    PreviewFailed,
    /// No preview, or its approval was already used.
    NotPreviewed,
    Expired,
    PlanChanged,
    /// The user said no in the native dialog, or no one answered it.
    Declined,
    Busy,
    /// Memory, heat or battery got worse after the preview.
    MacTooBusy,
    AuditFailed,
    NotStarted,
    TimedOut,
}

impl From<CommandError> for ActionError {
    fn from(err: CommandError) -> Self {
        match err {
            CommandError::NotStarted => Self::NotStarted,
            CommandError::TimedOut => Self::TimedOut,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionPreview {
    pub action_id: String,
    pub effect: Effect,
    /// One command per line.
    pub command: String,
    /// False when the tool has no dry run and only the command can be shown.
    pub is_dry_run: bool,
    pub plan: Vec<String>,
    pub truncated: bool,
    /// Facts worth knowing that don't decide what runs.
    pub notes: Vec<String>,
    pub undo: Undo,
    /// Why it can't be approved now, if something else must happen first.
    pub blocked: Option<Blocked>,
    /// `None` when blocked or when there is nothing to do.
    pub approval: Option<Approval>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Approval {
    pub token: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionOutcome {
    pub action_id: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub output: Vec<String>,
    pub truncated: bool,
    pub undo: Undo,
}

/// How an approved action ended. `Started` without an end means the app
/// stopped before it could tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditEvent {
    Started,
    Succeeded,
    Failed,
    TimedOut,
    NotStarted,
}

/// One line of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub at: i64,
    /// Shared by the two lines of one run.
    pub run: String,
    pub action: String,
    pub event: AuditEvent,
    pub command: String,
    pub undo: Undo,
    pub plan_sha256: String,
    pub exit_code: Option<i32>,
}

struct Pending {
    action_id: String,
    digest: String,
    expires_at: i64,
}

pub struct ActionGate {
    catalog: Catalog,
    runner: Box<dyn CommandRunner>,
    audit: PathBuf,
    home: PathBuf,
    load: LoadCheck,
    pending: Mutex<HashMap<String, Pending>>,
    running: AtomicBool,
}

impl ActionGate {
    pub fn new(
        catalog: Catalog,
        runner: Box<dyn CommandRunner>,
        audit: PathBuf,
        home: PathBuf,
    ) -> Self {
        Self {
            catalog,
            runner,
            audit,
            home,
            load: Box::new(Load::default),
            pending: Mutex::default(),
            running: AtomicBool::new(false),
        }
    }

    /// Asks `check` before heavy work.
    pub fn with_load_check(mut self, check: LoadCheck) -> Self {
        self.load = check;
        self
    }

    /// `None` for work that is light enough to run at any time.
    fn load_for(&self, action_id: &str, found: &Found) -> Option<Load> {
        (found.is_heavy || is_heavy(action_id)).then(|| (self.load)())
    }

    pub fn actions(&self) -> Vec<ActionDescriptor> {
        self.catalog.descriptors()
    }

    /// Works out what the action would do. Changes nothing.
    pub fn preview(&self, action_id: &str, now: i64) -> Result<ActionPreview, ActionError> {
        let (effect, plan) = self.catalog.find(action_id)?;
        let mut found = plan.work_out(self.runner.as_ref())?;
        if found.has_work
            && found.blocked.is_none()
            && let Some(load) = self.load_for(action_id, &found)
            && !load.reasons.is_empty()
        {
            if load.too_busy {
                found.blocked = Some(Blocked::MacTooBusy);
            }
            found
                .notes
                .push(format!("This Mac is busy: {}", load.reasons.join(", ")));
        }
        let approval = (found.has_work && found.blocked.is_none()).then(|| {
            let token = uuid::Uuid::new_v4().to_string();
            let expires_at = now + TOKEN_TTL_SECS;
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.retain(|_, p| p.action_id != action_id && now <= p.expires_at);
            pending.insert(
                token.clone(),
                Pending {
                    action_id: action_id.to_string(),
                    digest: digest(&found.steps, &found.text),
                    expires_at,
                },
            );
            Approval { token, expires_at }
        });
        let (plan, truncated) = self.lines(&found.text);
        let (notes, _) = self.lines(&found.notes.join("\n"));
        Ok(ActionPreview {
            action_id: action_id.to_string(),
            effect,
            command: self.command_text(&found.steps),
            is_dry_run: found.is_dry_run,
            plan,
            truncated,
            notes,
            undo: self.shown_undo(found.undo),
            blocked: found.blocked,
            approval,
        })
    }

    fn command_text(&self, steps: &[Step]) -> String {
        let commands: Vec<_> = steps.iter().map(Step::display).collect();
        redact_output(&commands.join("\n"), &self.home)
    }

    fn shown_undo(&self, undo: Undo) -> Undo {
        Undo {
            command: undo.command.map(|text| redact_output(&text, &self.home)),
            ..undo
        }
    }

    fn lines(&self, text: &str) -> (Vec<String>, bool) {
        let text = redact_output(text, &self.home);
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let shown = lines.by_ref().take(MAX_LINES).map(String::from).collect();
        (shown, lines.next().is_some())
    }

    /// Runs a previewed action once `confirm` says yes. The token is spent
    /// whatever happens next.
    ///
    /// `confirm` is asked only after the plan has been recomputed and still
    /// matches, and is shown that recomputed plan. In the app it is a native
    /// dialog, so a call from the web view alone can't run anything.
    pub fn approve(
        &self,
        token: &str,
        now: i64,
        confirm: &dyn Confirm,
    ) -> Result<ActionOutcome, ActionError> {
        let _running = Running::start(&self.running).ok_or(ActionError::Busy)?;
        let approved = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token)
            .ok_or(ActionError::NotPreviewed)?;
        if now > approved.expires_at {
            return Err(ActionError::Expired);
        }
        let (effect, plan) = self.catalog.find(&approved.action_id)?;
        let found = plan.work_out(self.runner.as_ref())?;
        if found.blocked.is_some() || digest(&found.steps, &found.text) != approved.digest {
            return Err(ActionError::PlanChanged);
        }
        let load = self.load_for(&approved.action_id, &found);
        if load.is_some_and(|load| load.too_busy) {
            return Err(ActionError::MacTooBusy);
        }

        let undo = self.shown_undo(found.undo);
        let command = self.command_text(&found.steps);
        let (plan_lines, truncated) = self.lines(&found.text);
        let request = ConfirmRequest {
            action_id: approved.action_id.clone(),
            effect,
            command: command.clone(),
            undo: undo.clone(),
            plan: plan_lines,
            truncated,
        };
        if !confirm.confirm(&request) {
            return Err(ActionError::Declined);
        }

        let mut entry = AuditEntry {
            at: now,
            run: uuid::Uuid::new_v4().to_string(),
            action: approved.action_id,
            event: AuditEvent::Started,
            command,
            undo: undo.clone(),
            plan_sha256: approved.digest,
            exit_code: None,
        };
        self.record(&entry).map_err(|_| ActionError::AuditFailed)?;
        let result = if found.keep_going {
            Ok(self.run_each(&found.steps))
        } else {
            self.run_all(&found.steps)
        };
        (entry.event, entry.exit_code) = match &result {
            Ok(output) if output.success() => (AuditEvent::Succeeded, output.exit_code),
            Ok(output) => (AuditEvent::Failed, output.exit_code),
            Err(CommandError::TimedOut) => (AuditEvent::TimedOut, None),
            Err(CommandError::NotStarted) => (AuditEvent::NotStarted, None),
        };
        // The action already ran. Losing this line leaves "started" on record.
        let _ = self.record(&entry);

        let output = result?;
        let (lines, truncated) = self.lines(&format!("{}\n{}", output.stdout, output.stderr));
        Ok(ActionOutcome {
            action_id: entry.action,
            success: output.success(),
            exit_code: output.exit_code,
            output: lines,
            truncated,
            undo,
        })
    }

    /// Runs the steps in order and stops at the first that fails.
    fn run_all(&self, steps: &[Step]) -> Result<CommandOutput, CommandError> {
        let mut all = CommandOutput {
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
        };
        for step in steps {
            let output = step.run(self.runner.as_ref())?;
            all.exit_code = output.exit_code;
            all.stdout.push_str(&output.stdout);
            all.stderr.push_str(&output.stderr);
            if !all.success() {
                break;
            }
        }
        Ok(all)
    }

    /// Runs every step, even after one fails. The output starts with one line
    /// per step, and the exit code is that of the first failure.
    fn run_each(&self, steps: &[Step]) -> CommandOutput {
        let mut summary = String::new();
        let mut details = String::new();
        let mut failure = None;
        for step in steps {
            let name = step.display();
            let (exit_code, state) = match step.run(self.runner.as_ref()) {
                Ok(output) => {
                    details.push_str(&format!(
                        "--- {name}\n{}\n{}\n",
                        output.stdout, output.stderr
                    ));
                    let code = output.exit_code.unwrap_or(-1);
                    (code, if code == 0 { "done" } else { "failed" })
                }
                Err(CommandError::TimedOut) => (-1, "stopped, took too long"),
                Err(CommandError::NotStarted) => (-1, "did not start"),
            };
            if exit_code != 0 {
                failure = failure.or(Some(exit_code));
            }
            let mark = if exit_code == 0 { "✓" } else { "✗" };
            summary.push_str(&format!("{mark} {name}: {state}\n"));
        }
        CommandOutput {
            exit_code: Some(failure.unwrap_or(0)),
            stdout: summary + &details,
            stderr: String::new(),
        }
    }

    /// Appends one line. Never holds command output.
    fn record(&self, entry: &AuditEntry) -> std::io::Result<()> {
        let dir = self.audit.parent().unwrap_or(Path::new("/"));
        ensure_private_dir(dir).map_err(std::io::Error::other)?;
        let mut line = serde_json::to_string(entry)?;
        line.push('\n');
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.audit)?;
        file.write_all(line.as_bytes())?;
        file.sync_all()
    }

    /// The latest approved actions, newest first, each with how it ended.
    pub fn recent(&self, limit: usize) -> Vec<AuditEntry> {
        let text = std::fs::read_to_string(&self.audit).unwrap_or_default();
        let mut runs: Vec<AuditEntry> = Vec::new();
        for entry in text
            .lines()
            .filter_map(|line| serde_json::from_str::<AuditEntry>(line).ok())
        {
            match runs.iter_mut().rev().find(|run| run.run == entry.run) {
                Some(run) => *run = entry,
                None => runs.push(entry),
            }
        }
        runs.into_iter().rev().take(limit).collect()
    }
}

/// Heavy enough to freeze a Mac that is already short of memory. A merge is
/// heavy only when it runs tests, which its plan knows.
fn is_heavy(action_id: &str) -> bool {
    matches!(
        action_id,
        "security.rescan"
            | "security.patch"
            | "workstation.upgrade"
            | crate::updates::ALL
            | crate::updates::AGENTS
    )
}

/// Ties an approval to both the exact steps and the plan that was shown.
fn digest(steps: &[Step], plan: &str) -> String {
    let mut hash = Sha256::new();
    for step in steps {
        step.hash_into(&mut hash);
    }
    hash.update(plan);
    format!("{:x}", hash.finalize())
}

/// Marks an action as running until dropped, even if it panics.
struct Running<'a>(&'a AtomicBool);

impl<'a> Running<'a> {
    fn start(flag: &'a AtomicBool) -> Option<Self> {
        (!flag.swap(true, Ordering::AcqRel)).then(|| Self(flag))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{AgentTools, DEV_SERVICES, Tools};
    use crate::command::CommandSpec;
    use crate::git::RepoDir;
    use crate::launch_agents::plist_path;
    use crate::plan::{Plan, UndoKind};
    use crate::test_support::TempDir;
    use crate::updates::{ToolKind, UpdateTool, Via};
    use std::sync::{Arc, mpsc};

    const NOW: i64 = 1_800_000_000;
    const PLAN: &str = "dry-run: formulae jq\ncommand: brew upgrade jq\n";

    type Reply = Box<dyn Fn(&CommandSpec) -> Result<CommandOutput, CommandError> + Send + Sync>;

    /// Records calls instead of running anything.
    struct FakeRunner {
        calls: Arc<Mutex<Vec<String>>>,
        reply: Reply,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
            self.calls.lock().unwrap().push(spec.args.join(" "));
            (self.reply)(spec)
        }
    }

    /// Clicks "Run" in the native dialog.
    struct Yes;

    impl Confirm for Yes {
        fn confirm(&self, _: &ConfirmRequest) -> bool {
            true
        }
    }

    /// Stands in for the native dialog and remembers what it showed.
    struct Dialog {
        answer: bool,
        shown: Mutex<Vec<ConfirmRequest>>,
    }

    impl Dialog {
        fn answering(answer: bool) -> Self {
            Self {
                answer,
                shown: Mutex::default(),
            }
        }

        fn shown(&self) -> Vec<ConfirmRequest> {
            self.shown.lock().unwrap().clone()
        }
    }

    impl Confirm for Dialog {
        fn confirm(&self, request: &ConfirmRequest) -> bool {
            self.shown.lock().unwrap().push(request.clone());
            self.answer
        }
    }

    fn ok(stdout: &str) -> Result<CommandOutput, CommandError> {
        Ok(CommandOutput {
            exit_code: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
        })
    }

    fn update_tool(id: &'static str, via: Via) -> UpdateTool {
        UpdateTool {
            id,
            name: id,
            kind: ToolKind::Agent,
            program: Path::new("/synthetic/bin").join(id),
            via,
        }
    }

    fn tools(home: &Path) -> Tools {
        let tool = |name: &str| Some(PathBuf::from("/synthetic/bin").join(name));
        let repo = |name: &str| RepoDir {
            name: name.into(),
            path: home.join(name),
        };
        Tools {
            brew: tool("brew"),
            uv: tool("uv"),
            npm: tool("npm"),
            pnpm: tool("pnpm"),
            watchman: tool("watchman"),
            git: tool("git"),
            orca: tool("orca"),
            agentos_pm: tool("agentos-pm"),
            sentinel_project: Some("/synthetic/mac-sentinel".into()),
            sentinel_db: Some(home.join("sentinel.db")),
            google_drive: Some("/Applications/Google Drive.app".into()),
            sync_repos: vec![repo("dotfiles")],
            projects: vec![repo("app.nvim")],
            board: home.join("board.json"),
            updatable: vec![
                update_tool("codex", Via::Cask("codex".into())),
                update_tool("agy", Via::Itself(&["update"])),
                update_tool("gemini", Via::Elsewhere),
            ],
            tests: Default::default(),
            agents: Some(AgentTools {
                home: home.to_path_buf(),
                uid: 501,
                labels: vec!["com.synthetic.a".into()],
            }),
        }
    }

    struct Setup {
        gate: ActionGate,
        calls: Arc<Mutex<Vec<String>>>,
        dir: TempDir,
    }

    impl Setup {
        fn new(
            reply: impl Fn(&CommandSpec) -> Result<CommandOutput, CommandError> + Send + Sync + 'static,
        ) -> Self {
            Self::with(reply, |_, _| {})
        }

        /// `prepare` may change the tools and write files before the gate starts.
        fn with(
            reply: impl Fn(&CommandSpec) -> Result<CommandOutput, CommandError> + Send + Sync + 'static,
            prepare: impl FnOnce(&mut Tools, &Path),
        ) -> Self {
            let dir = TempDir::new("gate");
            let calls = Arc::new(Mutex::new(Vec::new()));
            let runner = FakeRunner {
                calls: calls.clone(),
                reply: Box::new(reply),
            };
            let mut tools = tools(dir.path());
            prepare(&mut tools, dir.path());
            let gate = ActionGate::new(
                Catalog::new(&tools),
                Box::new(runner),
                dir.path().join("state/audit.jsonl"),
                dir.path().to_path_buf(),
            );
            Self { gate, calls, dir }
        }

        /// Calls that were not dry runs or status checks.
        fn changes(&self) -> Vec<String> {
            let calls = self.calls.lock().unwrap();
            calls
                .iter()
                .filter(|c| !c.contains("--dry-run") && !c.contains("services info"))
                .cloned()
                .collect()
        }

        fn token(&self, action: &str) -> String {
            let preview = self.gate.preview(action, NOW).unwrap();
            preview.approval.expect("something to approve").token
        }

        fn audit(&self) -> Vec<serde_json::Value> {
            std::fs::read_to_string(self.dir.path().join("state/audit.jsonl"))
                .unwrap_or_default()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    #[test]
    fn preview_only_does_a_dry_run() {
        let s = Setup::new(|_| ok(PLAN));
        let preview = s.gate.preview("workstation.upgrade", NOW).unwrap();
        assert!(preview.is_dry_run);
        assert_eq!(
            preview.plan,
            ["dry-run: formulae jq", "command: brew upgrade jq"]
        );
        assert_eq!(preview.approval.unwrap().expires_at, NOW + 300);
        assert!(s.changes().is_empty());
        assert!(s.audit().is_empty());
    }

    #[test]
    fn approved_action_runs_once_and_is_audited() {
        let s = Setup::new(|_| ok(PLAN));
        let token = s.token("workstation.upgrade");
        let outcome = s.gate.approve(&token, NOW + 10, &Yes).unwrap();
        assert!(outcome.success);
        assert_eq!(s.changes().len(), 1);
        assert!(s.changes()[0].ends_with("mac-sentinel upgrade"));

        let audit = s.audit();
        assert_eq!(audit.len(), 2);
        assert_eq!(audit[0]["event"], "started");
        assert_eq!(audit[0]["action"], "workstation.upgrade");
        assert_eq!(audit[1]["event"], "succeeded");
        assert_eq!(audit[0]["plan_sha256"], audit[1]["plan_sha256"]);
    }

    #[test]
    fn nothing_runs_without_a_valid_token() {
        let s = Setup::new(|_| ok(PLAN));
        for token in ["", "made-up", "workstation.upgrade"] {
            assert_eq!(
                s.gate.approve(token, NOW, &Yes),
                Err(ActionError::NotPreviewed)
            );
        }
        assert!(s.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn token_cannot_be_used_twice() {
        let s = Setup::new(|_| ok(PLAN));
        let token = s.token("workstation.upgrade");
        s.gate.approve(&token, NOW, &Yes).unwrap();
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::NotPreviewed)
        );
        assert_eq!(s.changes().len(), 1);
    }

    #[test]
    fn token_expires() {
        let s = Setup::new(|_| ok(PLAN));
        let token = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&token, NOW + 301, &Yes),
            Err(ActionError::Expired)
        );
        assert!(s.changes().is_empty());
        let token = s.token("workstation.upgrade");
        assert!(s.gate.approve(&token, NOW + 300, &Yes).is_ok());
    }

    #[test]
    fn new_preview_replaces_the_older_approval() {
        let s = Setup::new(|_| ok(PLAN));
        let first = s.token("workstation.upgrade");
        let other = s.token("security.patch");
        let second = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&first, NOW, &Yes),
            Err(ActionError::NotPreviewed)
        );
        assert!(s.gate.approve(&second, NOW, &Yes).is_ok());
        assert!(s.gate.approve(&other, NOW, &Yes).is_ok());
    }

    #[test]
    fn nothing_runs_when_the_native_dialog_is_declined() {
        let s = Setup::new(|_| ok(PLAN));
        let token = s.token("workstation.upgrade");
        let no = Dialog::answering(false);
        assert_eq!(s.gate.approve(&token, NOW, &no), Err(ActionError::Declined));
        assert_eq!(no.shown().len(), 1);
        assert!(s.changes().is_empty());
        assert!(s.audit().is_empty());
        // The approval is spent: trying again needs a new preview.
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::NotPreviewed)
        );
    }

    #[test]
    fn native_dialog_shows_the_plan_that_will_run() {
        let s = Setup::new(|_| ok(PLAN));
        let preview = s.gate.preview("workstation.upgrade", NOW).unwrap();
        let yes = Dialog::answering(true);
        s.gate
            .approve(&preview.approval.unwrap().token, NOW, &yes)
            .unwrap();
        let shown = yes.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].action_id, "workstation.upgrade");
        assert_eq!(shown[0].effect, Effect::ChangesSoftware);
        assert_eq!(shown[0].command, preview.command);
        assert!(shown[0].command.ends_with("mac-sentinel upgrade"));
        assert_eq!(shown[0].plan, preview.plan);
        assert_eq!(shown[0].undo, preview.undo);
    }

    #[test]
    fn native_dialog_never_shows_for_an_approval_that_would_be_refused() {
        let previews = AtomicBool::new(false);
        let s = Setup::new(move |_| {
            if previews.swap(true, Ordering::SeqCst) {
                ok("dry-run: formulae jq, openssl\n")
            } else {
                ok(PLAN)
            }
        });
        let dialog = Dialog::answering(true);
        assert_eq!(
            s.gate.approve("made-up", NOW, &dialog),
            Err(ActionError::NotPreviewed)
        );
        let token = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&token, NOW, &dialog),
            Err(ActionError::PlanChanged)
        );
        assert!(dialog.shown().is_empty());
    }

    const OUTDATED: &str = r#"{"packages": [
        {"name": "jq", "outdated": true, "source": "brew"},
        {"name": "rust", "outdated": true, "source": "brew"},
        {"name": "firefox", "outdated": true, "source": "brew-cask"},
        {"name": "ripgrep", "outdated": false, "source": "brew"}
    ]}"#;

    /// Homebrew that would upgrade jq and nothing else.
    fn brew_upgrade(spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        match spec.args.join(" ").as_str() {
            "upgrade --formula --dry-run jq" => {
                ok("==> Would upgrade 1 outdated package:\njq 1.6 -> 1.7.1\n")
            }
            other if other.contains("--dry-run") => ok(""),
            _ => ok("upgraded"),
        }
    }

    fn with_scan(policy: Option<&'static str>) -> impl FnOnce(&mut Tools, &Path) {
        move |tools, home| {
            crate::security::tests::write_db(home, OUTDATED);
            let project = home.join("mac-sentinel");
            if let Some(policy) = policy {
                std::fs::create_dir_all(project.join("config")).unwrap();
                std::fs::write(project.join("config/upgrade_policy.toml"), policy).unwrap();
            }
            tools.sentinel_project = Some(project);
        }
    }

    #[test]
    fn one_outdated_formula_can_be_upgraded_after_approval() {
        let s = Setup::with(brew_upgrade, with_scan(None));
        let preview = s.gate.preview("security.package.jq.upgrade", NOW).unwrap();
        assert_eq!(preview.effect, Effect::ChangesSoftware);
        assert!(preview.is_dry_run);
        assert_eq!(
            preview.plan,
            ["==> Would upgrade 1 outdated package:", "jq 1.6 -> 1.7.1"]
        );
        assert_eq!(preview.undo.kind, UndoKind::ReinstallOlder);
        assert!(s.changes().is_empty());

        let token = preview.approval.unwrap().token;
        assert!(s.gate.approve(&token, NOW, &Yes).unwrap().success);
        assert_eq!(s.changes(), ["upgrade --formula jq"]);
    }

    #[test]
    fn only_a_formula_the_latest_scan_found_outdated_can_be_upgraded() {
        let s = Setup::with(brew_upgrade, with_scan(None));
        for name in ["ripgrep", "firefox", "unknown", "-rf", "a/b", ""] {
            let id = format!("security.package.{name}.upgrade");
            assert_eq!(
                s.gate.preview(&id, NOW).err(),
                Some(ActionError::UnknownAction),
                "{id}"
            );
        }
        assert!(s.calls.lock().unwrap().is_empty());

        let without_db = Setup::new(brew_upgrade);
        assert_eq!(
            without_db
                .gate
                .preview("security.package.jq.upgrade", NOW)
                .err(),
            Some(ActionError::UnknownAction)
        );
    }

    #[test]
    fn formula_mac_sentinel_skips_is_blocked() {
        // Without a policy file, mac-sentinel skips rust.
        let s = Setup::with(brew_upgrade, with_scan(None));
        let rust = s
            .gate
            .preview("security.package.rust.upgrade", NOW)
            .unwrap();
        assert_eq!(rust.blocked, Some(Blocked::SkippedByPolicy));
        assert!(rust.approval.is_none());

        let s = Setup::with(brew_upgrade, with_scan(Some("skip_packages = [\"JQ\"]\n")));
        let jq = s.gate.preview("security.package.jq.upgrade", NOW).unwrap();
        assert_eq!(jq.blocked, Some(Blocked::SkippedByPolicy));
        assert!(s.calls.lock().unwrap().is_empty());
        let rust = s
            .gate
            .preview("security.package.rust.upgrade", NOW)
            .unwrap();
        assert_eq!(rust.blocked, None, "the file replaces the default");

        let s = Setup::with(brew_upgrade, with_scan(Some("skip_packages = [")));
        assert_eq!(
            s.gate.preview("security.package.jq.upgrade", NOW).err(),
            Some(ActionError::PreviewFailed)
        );
    }

    #[test]
    fn formula_with_nothing_to_upgrade_has_nothing_to_approve() {
        let s = Setup::with(|_| ok(""), with_scan(None));
        let preview = s.gate.preview("security.package.jq.upgrade", NOW).unwrap();
        assert!(preview.approval.is_none());
    }

    #[test]
    fn changed_plan_needs_a_new_preview() {
        let previews = AtomicBool::new(false);
        let s = Setup::new(move |_| {
            if previews.swap(true, Ordering::SeqCst) {
                ok("dry-run: formulae jq, openssl\ncommand: brew upgrade jq openssl\n")
            } else {
                ok(PLAN)
            }
        });
        let token = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::PlanChanged)
        );
        assert!(s.changes().is_empty());
        assert!(s.audit().is_empty());
    }

    #[test]
    fn nothing_runs_when_the_audit_log_cannot_be_written() {
        let s = Setup::new(|_| ok(PLAN));
        std::fs::write(s.dir.path().join("state"), "a file, not a folder").unwrap();
        let token = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::AuditFailed)
        );
        assert!(s.changes().is_empty());
    }

    #[test]
    fn empty_plan_cannot_be_approved() {
        let sentinel = Setup::new(|_| ok("dry-run: no safe upgrades\n"));
        let preview = sentinel.gate.preview("security.patch", NOW).unwrap();
        assert_eq!(preview.approval, None);
        let cleanup = Setup::new(|_| ok("  \n"));
        let preview = cleanup
            .gate
            .preview("workstation.brew_cleanup", NOW)
            .unwrap();
        assert_eq!(preview.approval, None);
    }

    #[test]
    fn failed_dry_run_gives_no_approval() {
        let s = Setup::new(|_| {
            Ok(CommandOutput {
                exit_code: Some(1),
                stdout: PLAN.into(),
                stderr: String::new(),
            })
        });
        assert_eq!(
            s.gate.preview("workstation.upgrade", NOW),
            Err(ActionError::PreviewFailed)
        );
        let s = Setup::new(|_| Err(CommandError::TimedOut));
        assert_eq!(
            s.gate.preview("workstation.upgrade", NOW),
            Err(ActionError::TimedOut)
        );
    }

    #[test]
    fn failed_and_timed_out_runs_are_audited() {
        let s = Setup::new(|spec| {
            if spec.args.iter().any(|a| a == "--dry-run") {
                ok(PLAN)
            } else {
                Ok(CommandOutput {
                    exit_code: Some(3),
                    stdout: String::new(),
                    stderr: "synthetic failure".into(),
                })
            }
        });
        let token = s.token("workstation.upgrade");
        let outcome = s.gate.approve(&token, NOW, &Yes).unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.output, ["synthetic failure"]);
        assert_eq!(s.audit()[1]["event"], "failed");
        assert_eq!(s.audit()[1]["exit_code"], 3);

        let s = Setup::new(|spec| {
            if spec.args.iter().any(|a| a == "--dry-run") {
                ok(PLAN)
            } else {
                Err(CommandError::TimedOut)
            }
        });
        let token = s.token("workstation.upgrade");
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::TimedOut)
        );
        assert_eq!(s.audit()[1]["event"], "timed_out");
    }

    #[test]
    fn only_one_action_runs_at_a_time() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let s = Setup::new(move |spec| {
            if !spec.args.iter().any(|a| a == "--dry-run") {
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
            }
            ok(PLAN)
        });
        let first = s.token("workstation.upgrade");
        let second = s.token("security.patch");
        std::thread::scope(|scope| {
            let running = scope.spawn(|| s.gate.approve(&first, NOW, &Yes));
            entered_rx.recv().unwrap();
            assert_eq!(s.gate.approve(&second, NOW, &Yes), Err(ActionError::Busy));
            release_tx.send(()).unwrap();
            assert!(running.join().unwrap().is_ok());
        });
        // Being turned away does not spend the approval.
        release_tx.send(()).unwrap();
        assert!(s.gate.approve(&second, NOW, &Yes).is_ok());
    }

    #[test]
    fn action_without_a_dry_run_says_so() {
        let s = Setup::new(|_| ok("done"));
        let preview = s.gate.preview("security.rescan", NOW).unwrap();
        assert!(!preview.is_dry_run);
        assert!(preview.command.ends_with("mac-sentinel scan --offline"));
        assert!(s.calls.lock().unwrap().is_empty());
        assert!(
            s.gate
                .approve(&preview.approval.unwrap().token, NOW, &Yes)
                .is_ok()
        );
    }

    #[test]
    fn service_actions_depend_on_the_current_state() {
        let s = Setup::new(|_| {
            ok(
                r#"[{"name": "mysql", "running": true, "pid": 1, "file": "/Users/fakeuser/x.plist"}]"#,
            )
        });
        let stop = s
            .gate
            .preview("workstation.service.mysql.stop", NOW)
            .unwrap();
        assert_eq!(stop.plan, ["mysql: running"]);
        assert!(stop.approval.is_some());
        let run = s
            .gate
            .preview("workstation.service.mysql.run", NOW)
            .unwrap();
        assert_eq!(run.approval, None, "already running");
        s.gate
            .approve(&stop.approval.unwrap().token, NOW, &Yes)
            .unwrap();
        assert_eq!(s.changes(), ["services stop mysql"]);
    }

    #[test]
    fn shown_text_is_redacted_and_limited() {
        let home = Arc::new(Mutex::new(String::new()));
        let path = home.clone();
        let s = Setup::new(move |_| {
            let home = path.lock().unwrap();
            let line = format!("Would remove: {home}/Library/Caches/a fake.person@example.com\n");
            ok(&(line + &"x\n".repeat(500)))
        });
        *home.lock().unwrap() = s.dir.path().display().to_string();
        let preview = s.gate.preview("workstation.brew_cleanup", NOW).unwrap();
        assert_eq!(preview.plan[0], "Would remove: ~/Library/Caches/a [email]");
        assert_eq!(preview.plan.len(), MAX_LINES);
        assert!(preview.truncated);
    }

    #[test]
    fn unknown_and_unavailable_actions_are_refused() {
        let s = Setup::new(|_| ok(PLAN));
        for id in ["", "rm -rf /", "workstation.service.nginx.stop"] {
            assert_eq!(s.gate.preview(id, NOW), Err(ActionError::UnknownAction));
        }
        let dir = TempDir::new("gate-none");
        let gate = ActionGate::new(
            Catalog::new(&Tools::default()),
            Box::new(FakeRunner {
                calls: Arc::default(),
                reply: Box::new(|_| ok(PLAN)),
            }),
            dir.path().join("audit.jsonl"),
            "/Users/fakeuser".into(),
        );
        assert_eq!(
            gate.preview("workstation.upgrade", NOW),
            Err(ActionError::Unavailable)
        );
        assert!(gate.actions().iter().all(|a| !a.available));
    }

    const AGENT: &str = r#"{"Label":"com.synthetic.a",
        "ProgramArguments":["/synthetic/bin/job","--run"],
        "EnvironmentVariables":{"SECRET":"synthetic-value"}}"#;
    const AGENT_OFF: &str = "workstation.agent.com.synthetic.a.off";
    const AGENT_ON: &str = "workstation.agent.com.synthetic.a.on";

    /// An agent whose file is in the folder for `on`, and that launchd has
    /// loaded if `running`.
    fn agent_setup(
        on: bool,
        running: bool,
        reply: impl Fn(&str) -> Option<Result<CommandOutput, CommandError>> + Send + Sync + 'static,
    ) -> Setup {
        let s = Setup::new(move |spec| {
            let first = spec.args[0].as_str();
            reply(first).unwrap_or_else(|| match first {
                "list" if running => ok("PID\tStatus\tLabel\n-\t0\tcom.synthetic.a\n"),
                "-convert" => ok(AGENT),
                _ => ok(""),
            })
        });
        let file = plist_path(s.dir.path(), "com.synthetic.a", on);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "synthetic").unwrap();
        s
    }

    fn agent_is_in_folder(s: &Setup, on: bool) -> bool {
        plist_path(s.dir.path(), "com.synthetic.a", on).is_file()
    }

    #[test]
    fn switching_an_agent_off_stops_it_and_moves_its_file_away() {
        let s = agent_setup(true, true, |_| None);
        let preview = s.gate.preview(AGENT_OFF, NOW).unwrap();
        assert_eq!(
            preview.command,
            "launchctl bootout gui/501/com.synthetic.a\n\
             mv ~/Library/LaunchAgents/com.synthetic.a.plist \
             ~/Library/LaunchAgents-disabled/com.synthetic.a.plist"
        );
        assert_eq!(preview.plan[0], "com.synthetic.a: on, running");
        assert_eq!(preview.plan[1], "starts: /synthetic/bin/job --run");
        assert!(!preview.plan.join(" ").contains("synthetic-value"));
        assert_eq!(preview.undo.kind, UndoKind::RunCommand);
        assert!(agent_is_in_folder(&s, true), "a preview moves nothing");

        s.calls.lock().unwrap().clear();
        let token = preview.approval.unwrap().token;
        assert!(s.gate.approve(&token, NOW, &Yes).unwrap().success);
        assert_eq!(
            s.calls.lock().unwrap()[2..],
            ["bootout gui/501/com.synthetic.a"]
        );
        assert!(agent_is_in_folder(&s, false) && !agent_is_in_folder(&s, true));
    }

    #[test]
    fn switching_an_agent_on_moves_its_file_back_and_starts_it() {
        let s = agent_setup(false, false, |_| None);
        let token = s.token(AGENT_ON);
        s.calls.lock().unwrap().clear();
        assert!(s.gate.approve(&token, NOW, &Yes).unwrap().success);
        let file = plist_path(s.dir.path(), "com.synthetic.a", true);
        assert_eq!(
            s.calls.lock().unwrap()[2..],
            [
                "enable gui/501/com.synthetic.a".to_string(),
                format!("bootstrap gui/501 {}", file.display())
            ]
        );
        assert!(agent_is_in_folder(&s, true) && !agent_is_in_folder(&s, false));
    }

    #[test]
    fn an_agent_that_is_not_running_is_only_moved() {
        let s = agent_setup(true, false, |_| None);
        let preview = s.gate.preview(AGENT_OFF, NOW).unwrap();
        assert!(preview.command.starts_with("mv ") && !preview.command.contains("launchctl"));
    }

    #[test]
    fn agent_that_is_already_on_has_nothing_to_approve() {
        let s = agent_setup(true, true, |_| None);
        assert_eq!(s.gate.preview(AGENT_ON, NOW).unwrap().approval, None);
    }

    #[test]
    fn edited_agent_file_voids_the_approval() {
        let edited = Arc::new(AtomicBool::new(false));
        let flag = edited.clone();
        let s = agent_setup(false, false, move |first| {
            // Changes only the environment, which the preview doesn't show.
            (first == "-convert" && flag.load(Ordering::Relaxed))
                .then(|| ok(&AGENT.replace("synthetic-value", "other-value")))
        });
        let token = s.token(AGENT_ON);
        edited.store(true, Ordering::Relaxed);
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::PlanChanged)
        );
        assert!(agent_is_in_folder(&s, false));
    }

    #[test]
    fn agent_files_that_make_no_sense_are_refused() {
        let other = agent_setup(false, false, |first| {
            (first == "-convert").then(|| ok(r#"{"Label":"com.synthetic.other"}"#))
        });
        assert_eq!(
            other.gate.preview(AGENT_ON, NOW),
            Err(ActionError::PreviewFailed)
        );

        let both = agent_setup(true, true, |_| None);
        let copy = plist_path(both.dir.path(), "com.synthetic.a", false);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(copy, "another").unwrap();
        let preview = both.gate.preview(AGENT_OFF, NOW).unwrap();
        assert_eq!(preview.blocked, Some(Blocked::InBothFolders));
        assert_eq!(preview.approval, None);

        let gone = Setup::new(|_| ok(""));
        assert_eq!(
            gone.gate.preview(AGENT_OFF, NOW),
            Err(ActionError::PreviewFailed)
        );
    }

    #[test]
    fn a_failed_step_stops_the_ones_after_it() {
        let s = agent_setup(true, true, |first| {
            (first == "bootout").then(|| {
                Ok(CommandOutput {
                    exit_code: Some(5),
                    stdout: String::new(),
                    stderr: "synthetic failure".into(),
                })
            })
        });
        let token = s.token(AGENT_OFF);
        let outcome = s.gate.approve(&token, NOW, &Yes).unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.exit_code, Some(5));
        assert!(agent_is_in_folder(&s, true), "the file was not moved");
    }

    #[test]
    fn sync_check_never_changes_files_in_use() {
        let s = Setup::new(|_| ok(""));
        let preview = s.gate.preview("sync.dotfiles.check", NOW).unwrap();
        assert_eq!(preview.command, "git -C ~/dotfiles fetch origin");
        assert_eq!(preview.undo.kind, UndoKind::NotNeeded);
        assert!(s.gate.actions().iter().all(|a| !a.id.contains("pull")));
    }

    #[test]
    fn cache_size_is_shown_but_may_change_before_approval() {
        let s = Setup::new(|_| ok(""));
        let cache = s.dir.path().join(".npm/_cacache");
        std::fs::create_dir_all(&cache).unwrap();
        let preview = s.gate.preview("workstation.npm_cache_clean", NOW).unwrap();
        assert_eq!(preview.command, "npm cache clean --force");
        assert_eq!(preview.notes, ["~/.npm/_cacache: 0.0 GB"]);
        assert_eq!(preview.undo.kind, UndoKind::DownloadsAgain);
        std::fs::write(cache.join("new"), vec![0; 200_000_000]).unwrap();
        assert!(
            s.gate
                .approve(&preview.approval.unwrap().token, NOW, &Yes)
                .is_ok()
        );
    }

    #[test]
    fn emptying_the_trash_is_permanent_and_tied_to_its_contents() {
        let items = Arc::new(Mutex::new("3\n"));
        let count = items.clone();
        let s = Setup::new(move |_| ok(*count.lock().unwrap()));
        let preview = s.gate.preview("workstation.trash_empty", NOW).unwrap();
        assert_eq!(preview.plan, ["Trash: 3 items"]);
        assert_eq!(preview.undo.kind, UndoKind::Permanent);
        assert_eq!(preview.effect, Effect::DeletesFiles);
        *items.lock().unwrap() = "4\n";
        let token = preview.approval.unwrap().token;
        assert_eq!(
            s.gate.approve(&token, NOW, &Yes),
            Err(ActionError::PlanChanged)
        );
        *items.lock().unwrap() = "0\n";
        let empty = s.gate.preview("workstation.trash_empty", NOW).unwrap();
        assert_eq!(empty.approval, None);
    }

    #[test]
    fn recent_actions_show_how_each_one_ended() {
        let s = Setup::new(|spec| {
            let fails = spec.args.contains(&"--security-only".into())
                && !spec.args.contains(&"--dry-run".into());
            Ok(CommandOutput {
                exit_code: Some(i32::from(fails)),
                stdout: PLAN.into(),
                stderr: String::new(),
            })
        });
        for (action, at) in [("workstation.upgrade", NOW), ("security.patch", NOW + 60)] {
            let token = s.gate.preview(action, at).unwrap().approval.unwrap().token;
            s.gate.approve(&token, at, &Yes).unwrap();
        }
        let log = s.dir.path().join("state/audit.jsonl");
        let mut text = std::fs::read_to_string(&log).unwrap();
        let first_line = text.lines().next().unwrap().to_string();
        // A damaged line, and a run the app never saw the end of.
        text.push_str("{broken\n");
        let run = serde_json::from_str::<AuditEntry>(&first_line).unwrap().run;
        text.push_str(&first_line.replace(&run, "cut-short"));
        std::fs::write(&log, text).unwrap();

        let recent: Vec<_> = s
            .gate
            .recent(5)
            .into_iter()
            .map(|e| (e.action, e.event))
            .collect();
        assert_eq!(
            recent,
            [
                ("workstation.upgrade".to_string(), AuditEvent::Started),
                ("security.patch".to_string(), AuditEvent::Failed),
                ("workstation.upgrade".to_string(), AuditEvent::Succeeded),
            ]
        );
        assert_eq!(s.gate.recent(1).len(), 1);
        assert_eq!(s.gate.recent(2)[1].undo.kind, UndoKind::ReinstallOlder);
    }

    #[test]
    fn catalog_never_uses_a_shell_sudo_or_deletion() {
        let catalog = Catalog::new(&tools(Path::new("/Users/fakeuser")));
        assert!(catalog.plans().count() >= 10 + DEV_SERVICES.len() * 2);
        assert_eq!(catalog.plans().count(), catalog.descriptors().len());
        for (id, plan) in catalog.plans() {
            let commands: Vec<&CommandSpec> = match plan {
                Plan::ShowCommand { apply, .. } => vec![apply],
                Plan::SentinelUpgrade { dry_run, apply }
                | Plan::Lines { dry_run, apply }
                | Plan::UpgradeFormula { dry_run, apply, .. } => {
                    assert!(dry_run.args.iter().any(|a| a == "--dry-run"), "{id}");
                    vec![dry_run, apply]
                }
                Plan::Service {
                    info, apply, undo, ..
                } => {
                    assert!(info.args.starts_with(&["services".into(), "info".into()]));
                    vec![info, apply, undo]
                }
                Plan::Trash { count, empty } => {
                    assert!(count.args[1].ends_with("count items of trash"));
                    vec![count, empty]
                }
                // These build their steps from what they find. Tested above and
                // in tests/repo_actions.rs.
                Plan::SwitchAgent { .. } | Plan::Push { .. } | Plan::Merge { .. } => Vec::new(),
                Plan::Update { others, .. } => others
                    .iter()
                    .flat_map(|(dry_run, apply)| [dry_run, apply])
                    .collect(),
            };
            for command in commands {
                assert!(command.program.is_absolute(), "{id}");
                let program = command.program.file_name().unwrap().to_str().unwrap();
                for word in std::iter::once(program).chain(command.args.iter().map(String::as_str))
                {
                    assert!(
                        !["sudo", "rm", "trash", "sh", "bash", "zsh", "-c", "eval"].contains(&word),
                        "{id}: {word}",
                    );
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn audit_log_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let s = Setup::new(|_| ok(PLAN));
        s.gate
            .approve(&s.token("workstation.upgrade"), NOW, &Yes)
            .unwrap();
        let mode = |p: &str| {
            std::fs::metadata(s.dir.path().join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("state"), 0o700);
        assert_eq!(mode("state/audit.jsonl"), 0o600);
    }

    const NEWER_CODEX: &str = r#"{"formulae":[],"casks":[
        {"name":"codex","installed_versions":["0.1.0"],"current_version":"0.2.0"}]}"#;

    /// Homebrew knows a newer codex, `failing` exits with 7, codex is open.
    fn updater(failing: &'static str) -> Setup {
        Setup::new(move |spec| {
            let args = spec.args.join(" ");
            if spec.program.ends_with("ps") {
                return ok("/opt/x/codex\n/sbin/launchd\n");
            }
            if !failing.is_empty() && spec.display().contains(failing) {
                return Ok(CommandOutput {
                    exit_code: Some(7),
                    stdout: String::new(),
                    stderr: "no network".into(),
                });
            }
            match args.as_str() {
                "outdated --json=v2 --greedy" => ok(NEWER_CODEX),
                "--version" => ok("1.6.3"),
                _ => ok(PLAN),
            }
        })
    }

    #[test]
    fn update_all_lists_every_tool_and_leaves_out_what_it_cannot_update() {
        let s = updater("");
        let preview = s.gate.preview("updates.all", NOW).unwrap();
        assert_eq!(preview.plan[0], "codex: 0.1.0 → 0.2.0");
        assert_eq!(preview.plan[1], "agy: 1.6.3 → newest, if there is one");
        assert!(
            preview
                .plan
                .contains(&"command: brew upgrade jq".to_string())
        );
        assert!(!preview.plan.iter().any(|line| line.contains("gemini")));
        let commands: Vec<_> = preview.command.lines().collect();
        assert_eq!(commands[..2], ["brew upgrade --cask codex", "agy update"]);
        assert!(commands[2].ends_with("mac-sentinel upgrade"));
        assert!(preview.notes[0].starts_with("Open now: codex."));
        assert!(
            s.changes()
                .iter()
                .all(|c| !c.contains("update") && !c.contains("upgrade"))
        );
    }

    #[test]
    fn one_failed_update_does_not_stop_the_others() {
        let s = updater("agy update");
        let outcome = s.gate.approve(&s.token("updates.all"), NOW, &Yes).unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.exit_code, Some(7));
        assert_eq!(outcome.output[0], "✓ brew upgrade --cask codex: done");
        assert_eq!(outcome.output[1], "✗ agy update: failed");
        assert!(outcome.output[2].starts_with("✓") && outcome.output[2].contains("mac-sentinel"));
        assert_eq!(s.audit()[1]["event"], "failed");
    }

    #[test]
    fn a_single_tool_updates_alone() {
        let s = updater("");
        let preview = s.gate.preview("updates.tool.codex", NOW).unwrap();
        assert_eq!(preview.command, "brew upgrade --cask codex");
        assert_eq!(
            s.gate.preview("updates.tool.gemini", NOW),
            Err(ActionError::UnknownAction)
        );
    }

    #[test]
    fn nothing_to_approve_when_homebrew_has_nothing_newer() {
        let s = Setup::new(|spec| match spec.args[0].as_str() {
            "outdated" => ok(r#"{"formulae":[],"casks":[]}"#),
            _ => ok(""),
        });
        let preview = s.gate.preview("updates.tool.codex", NOW).unwrap();
        assert_eq!(preview.plan, ["codex: up to date"]);
        assert_eq!(preview.approval, None);
    }

    fn with_load(load: impl Fn() -> Load + Send + Sync + 'static) -> Setup {
        let mut s = Setup::new(|_| ok(PLAN));
        let gate = s.gate;
        s.gate = gate.with_load_check(Box::new(load));
        s
    }

    fn busy(too_busy: bool) -> Load {
        Load {
            too_busy,
            reasons: vec!["memory pressure is critical".into()],
        }
    }

    #[test]
    fn heavy_work_waits_when_the_mac_is_in_trouble() {
        let s = with_load(|| busy(true));
        let preview = s.gate.preview("security.rescan", NOW).unwrap();
        assert_eq!(preview.blocked, Some(Blocked::MacTooBusy));
        assert_eq!(preview.approval, None);
        assert!(preview.notes[0].contains("memory pressure is critical"));
        // Cleaning up is how to get out of trouble.
        let cleanup = s.gate.preview("workstation.brew_cleanup", NOW).unwrap();
        assert_eq!((cleanup.blocked, cleanup.notes.len()), (None, 0));
    }

    #[test]
    fn a_busy_mac_is_warned_about_but_not_blocked() {
        let s = with_load(|| busy(false));
        let preview = s.gate.preview("security.rescan", NOW).unwrap();
        assert!(preview.approval.is_some());
        assert_eq!(preview.notes.len(), 1);
    }

    #[test]
    fn heavy_work_is_checked_again_before_it_runs() {
        let asked = AtomicBool::new(false);
        let s = with_load(move || {
            if asked.swap(true, Ordering::SeqCst) {
                busy(true)
            } else {
                Load::default()
            }
        });
        let token = s.token("security.rescan");
        let dialog = Dialog::answering(true);
        assert_eq!(
            s.gate.approve(&token, NOW, &dialog),
            Err(ActionError::MacTooBusy)
        );
        assert!(dialog.shown().is_empty());
        assert!(s.changes().is_empty() && s.audit().is_empty());
    }
}
