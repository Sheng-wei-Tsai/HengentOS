//! Trigger gate: decides *when* the radar may inspect a project.
//!
//! A project is only inspected after a meaningful boundary:
//! - (a) git HEAD / branch change in `.git/HEAD` (after a short settle window, so a
//!   rebase that flips HEAD many times yields one trigger),
//! - (b) a genuinely new file is created (immediate), or
//! - (c) a file has been quiet for `quiet` (default 120s) after its last save.
//!
//! Rapid consecutive saves keep resetting the quiet timer and produce at most one
//! evaluation; a file evaluated recently is not re-evaluated until `reeval_cooldown`.
//! The clock is injected (`now: Instant`) so all of this is unit-testable.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateConfig {
    /// Quiet window after the last save before a file is inspected.
    pub quiet: Duration,
    /// Minimum gap between two evaluations of the same file.
    pub reeval_cooldown: Duration,
    /// HEAD must be stable this long before a branch switch triggers.
    pub branch_settle: Duration,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(120),
            reeval_cooldown: Duration::from_secs(10 * 60),
            branch_settle: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerReason {
    NewFile,
    QuietAfterSave,
    BranchSwitch,
}

impl TriggerReason {
    pub fn label(self) -> &'static str {
        match self {
            TriggerReason::NewFile => "new-file",
            TriggerReason::QuietAfterSave => "quiet-after-save",
            TriggerReason::BranchSwitch => "branch-switch",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    File {
        path: PathBuf,
        reason: TriggerReason,
    },
    Branch {
        project_dir: PathBuf,
        head: String,
    },
}

impl Trigger {
    pub fn reason(&self) -> TriggerReason {
        match self {
            Trigger::File { reason, .. } => *reason,
            Trigger::Branch { .. } => TriggerReason::BranchSwitch,
        }
    }
}

#[derive(Debug, Default)]
pub struct TriggerGate {
    cfg: GateConfig,
    pending_saves: HashMap<PathBuf, Instant>,
    last_eval: HashMap<PathBuf, Instant>,
    known_heads: HashMap<PathBuf, String>,
    pending_heads: HashMap<PathBuf, (String, Instant)>,
}

impl TriggerGate {
    pub fn new(cfg: GateConfig) -> Self {
        Self {
            cfg,
            ..Default::default()
        }
    }

    pub fn config(&self) -> GateConfig {
        self.cfg
    }

    /// Records the HEAD a project had when the watcher started (no trigger).
    pub fn prime_head(&mut self, project_dir: &Path, head: &str) {
        self.known_heads
            .insert(project_dir.to_path_buf(), head.trim().to_string());
    }

    /// A save of an existing file: (re)start its quiet window.
    pub fn on_saved(&mut self, path: &Path, now: Instant) {
        self.pending_saves.insert(path.to_path_buf(), now);
    }

    /// A newly created file triggers immediately unless it was evaluated recently.
    pub fn on_created(&mut self, path: &Path, now: Instant) -> Option<Trigger> {
        if self.recently_evaluated(path, now) {
            self.on_saved(path, now);
            return None;
        }
        self.pending_saves.remove(path);
        self.last_eval.insert(path.to_path_buf(), now);
        Some(Trigger::File {
            path: path.to_path_buf(),
            reason: TriggerReason::NewFile,
        })
    }

    /// `.git/HEAD` was written; only a different HEAD (after settling) triggers.
    pub fn on_head_changed(&mut self, project_dir: &Path, head: &str, now: Instant) {
        let head = head.trim().to_string();
        let unchanged = self.known_heads.get(project_dir) == Some(&head);
        if unchanged && !self.pending_heads.contains_key(project_dir) {
            return;
        }
        self.pending_heads
            .insert(project_dir.to_path_buf(), (head, now));
    }

    /// Emits every trigger whose window has elapsed at `now` (sorted, deterministic).
    pub fn poll(&mut self, now: Instant) -> Vec<Trigger> {
        let mut out = Vec::new();

        let due: Vec<PathBuf> = self
            .pending_saves
            .iter()
            .filter(|(_, last)| now.saturating_duration_since(**last) >= self.cfg.quiet)
            .map(|(p, _)| p.clone())
            .collect();
        for path in due {
            self.pending_saves.remove(&path);
            if self.recently_evaluated(&path, now) {
                continue;
            }
            self.last_eval.insert(path.clone(), now);
            out.push(Trigger::File {
                path,
                reason: TriggerReason::QuietAfterSave,
            });
        }

        let settled: Vec<PathBuf> = self
            .pending_heads
            .iter()
            .filter(|(_, (_, at))| now.saturating_duration_since(*at) >= self.cfg.branch_settle)
            .map(|(p, _)| p.clone())
            .collect();
        for project_dir in settled {
            let Some((head, _)) = self.pending_heads.remove(&project_dir) else {
                continue;
            };
            let previous = self.known_heads.insert(project_dir.clone(), head.clone());
            // Unknown previous HEAD (repo cloned after start) only primes; no hint.
            if previous.is_some_and(|prev| prev != head) {
                out.push(Trigger::Branch { project_dir, head });
            }
        }

        let cooldown = self.cfg.reeval_cooldown;
        self.last_eval
            .retain(|_, at| now.saturating_duration_since(*at) < cooldown);

        out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        out
    }

    /// Like [`Self::poll`] but keeps only the most recent due change. Used after a
    /// pause, so a backlog of saves cannot turn into a burst of hints.
    pub fn poll_latest(&mut self, now: Instant) -> Option<Trigger> {
        let quiet = self.cfg.quiet;
        let due = |at: &Instant| now.saturating_duration_since(*at) >= quiet;
        let newest = self
            .pending_saves
            .iter()
            .filter(|(_, at)| due(at))
            .max_by_key(|(_, at)| **at)
            .map(|(p, _)| p.clone());
        self.pending_saves
            .retain(|p, at| !due(at) || Some(p) == newest.as_ref());
        // Files sort after branches; a saved file says more than a branch name.
        self.poll(now).pop()
    }

    /// Number of files currently waiting for their quiet window.
    pub fn pending_files(&self) -> usize {
        self.pending_saves.len()
    }

    fn recently_evaluated(&self, path: &Path, now: Instant) -> bool {
        self.last_eval
            .get(path)
            .is_some_and(|at| now.saturating_duration_since(*at) < self.cfg.reeval_cooldown)
    }
}

/// Branch name from a `.git/HEAD` body (`ref: refs/heads/x` → `x`; detached → short sha).
pub fn branch_from_head(head: &str) -> String {
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref:") {
        let r = r.trim();
        return r.strip_prefix("refs/heads/").unwrap_or(r).to_string();
    }
    head.chars().take(12).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn rapid_consecutive_saves_yield_one_evaluation_after_quiet_window() {
        let mut gate = TriggerGate::new(GateConfig::default());
        let t0 = Instant::now();
        let f = Path::new("/p/app/src/retry_queue.rs");

        // Ten saves, 10s apart (typing + Cmd-S spam for ~90s).
        for i in 0..10 {
            gate.on_saved(f, t0 + secs(i * 10));
            assert!(
                gate.poll(t0 + secs(i * 10 + 5)).is_empty(),
                "no trigger while typing"
            );
        }
        // Last save at t=90; 119s later still quiet window.
        assert!(gate.poll(t0 + secs(90 + 119)).is_empty());
        let fired = gate.poll(t0 + secs(90 + 120));
        assert_eq!(
            fired,
            vec![Trigger::File {
                path: f.to_path_buf(),
                reason: TriggerReason::QuietAfterSave
            }]
        );
        // Nothing more without new activity.
        assert!(gate.poll(t0 + secs(1000)).is_empty());
    }

    #[test]
    fn saves_right_after_an_evaluation_do_not_re_evaluate_within_cooldown() {
        let mut gate = TriggerGate::new(GateConfig::default());
        let t0 = Instant::now();
        let f = Path::new("/p/app/src/a.rs");
        gate.on_saved(f, t0);
        assert_eq!(gate.poll(t0 + secs(120)).len(), 1);
        // Another burst finishing 3 minutes later is still within the 10-min cooldown.
        gate.on_saved(f, t0 + secs(180));
        assert!(gate.poll(t0 + secs(300)).is_empty());
        // After the cooldown a fresh quiet window evaluates again.
        gate.on_saved(f, t0 + secs(800));
        assert_eq!(gate.poll(t0 + secs(920)).len(), 1);
    }

    #[test]
    fn new_file_triggers_immediately_once_and_follow_up_saves_stay_quiet() {
        let mut gate = TriggerGate::new(GateConfig::default());
        let t0 = Instant::now();
        let f = Path::new("/p/app/src/agent_workflow.ts");
        let first = gate.on_created(f, t0);
        assert_eq!(
            first,
            Some(Trigger::File {
                path: f.to_path_buf(),
                reason: TriggerReason::NewFile
            })
        );
        for i in 1..6 {
            gate.on_saved(f, t0 + secs(i * 5));
        }
        // A duplicate "created" flag (FSEvents coalescing) does not re-trigger.
        assert!(gate.on_created(f, t0 + secs(31)).is_none());
        assert!(gate.poll(t0 + secs(400)).is_empty());
    }

    #[test]
    fn branch_switch_triggers_once_after_settle_and_ignores_same_head() {
        let mut gate = TriggerGate::new(GateConfig::default());
        let t0 = Instant::now();
        let proj = Path::new("/p/app");
        gate.prime_head(proj, "ref: refs/heads/main\n");

        // Same HEAD rewritten (e.g. `git checkout main` while on main) → nothing.
        gate.on_head_changed(proj, "ref: refs/heads/main", t0);
        assert!(gate.poll(t0 + secs(60)).is_empty());

        // Rebase-like flapping settles on the final HEAD → one trigger.
        gate.on_head_changed(proj, "ref: refs/heads/feature/retry-queue", t0 + secs(100));
        gate.on_head_changed(proj, "0123456789abcdef", t0 + secs(102));
        gate.on_head_changed(proj, "ref: refs/heads/feature/retry-queue", t0 + secs(104));
        assert!(gate.poll(t0 + secs(110)).is_empty(), "still settling");
        let fired = gate.poll(t0 + secs(114));
        assert_eq!(
            fired,
            vec![Trigger::Branch {
                project_dir: proj.to_path_buf(),
                head: "ref: refs/heads/feature/retry-queue".into()
            }]
        );
        assert!(gate.poll(t0 + secs(200)).is_empty());

        // Flip and flip back within the settle window → no net change → nothing.
        gate.on_head_changed(proj, "ref: refs/heads/main", t0 + secs(300));
        gate.on_head_changed(proj, "ref: refs/heads/feature/retry-queue", t0 + secs(301));
        assert!(gate.poll(t0 + secs(400)).is_empty());
    }

    #[test]
    fn unprimed_repo_head_only_primes() {
        let mut gate = TriggerGate::new(GateConfig::default());
        let t0 = Instant::now();
        let proj = Path::new("/p/new-clone");
        gate.on_head_changed(proj, "ref: refs/heads/main", t0);
        assert!(gate.poll(t0 + secs(30)).is_empty());
        gate.on_head_changed(proj, "ref: refs/heads/dev", t0 + secs(40));
        assert_eq!(gate.poll(t0 + secs(60)).len(), 1);
    }

    #[test]
    fn parses_branch_names() {
        assert_eq!(branch_from_head("ref: refs/heads/feature/x\n"), "feature/x");
        assert_eq!(branch_from_head("0123456789abcdef0123"), "0123456789ab");
    }
}
