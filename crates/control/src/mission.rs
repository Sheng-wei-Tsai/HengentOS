//! One answer per project and course: where did I leave off, and what is next?
//!
//! Text here comes from private repos. It is for the local window only and must
//! never reach `agentos.json` or the web export.

use crate::SourceError;
use crate::ai_usage::read_json;
use crate::catalog::merge_action_id;
use crate::command::{CommandRunner, CommandSpec};
use crate::git::{Git, RepoDir, modified_at};
use crate::notes::{
    Handoff, Progress, chapter_title, checkboxes, clean, is_filler, match_chapter, parse_handoff,
    words,
};
use crate::redact::safe_label;
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const DAY: i64 = 86_400;
const MAX_FOCUS: usize = 2;
/// A course untouched for longer than this gets a reminder.
const DECAY_DAYS: i64 = 5;
/// Past this, a project is worth revisiting and a course is no longer active.
const DORMANT_DAYS: i64 = 30;
const READERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    P0,
    P1,
    P2,
}

/// Where a note was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Handoff,
    Board,
    Git,
    Plan,
    Readme,
    Lessons,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub text: String,
    pub source: Source,
    /// Unix seconds, if known.
    pub at: Option<i64>,
}

/// The single next action. Never empty: without a note, the state of the repo
/// decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Next {
    Text {
        text: String,
        source: Source,
    },
    /// Finished work in a child worktree is waiting.
    Review {
        count: usize,
    },
    /// Uncommitted files.
    Commit {
        count: usize,
    },
    PickNext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bar {
    #[serde(flatten)]
    pub progress: Progress,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectCard {
    pub name: String,
    pub tier: Tier,
    pub phase: Option<String>,
    pub left_off: Option<Note>,
    pub progress: Option<Bar>,
    pub next: Next,
    pub days_since: Option<i64>,
    pub uncommitted: usize,
    pub approvals: usize,
    pub dormant: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CourseCard {
    /// Folder below the courses folder, such as `bootdev/bookbot`.
    pub id: String,
    pub name: String,
    pub provider: Option<String>,
    /// Current chapter, or the last thing worked on.
    pub current: Option<Note>,
    pub progress: Option<Bar>,
    pub next: Next,
    pub last_practiced: Option<i64>,
    pub days_since: Option<i64>,
    pub active: bool,
    pub needs_nudge: bool,
    /// LearnForge reviews on the same topic that are due within a week.
    pub reviews_due: usize,
}

/// A child worktree with commits its main branch lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingApproval {
    pub repo: String,
    pub child: String,
    pub title: String,
    pub commits: usize,
    pub uncommitted: usize,
    /// Marked for review on the board or in Orca, or its agent is done.
    pub finished: bool,
    pub action_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissionControl {
    pub approvals: Vec<PendingApproval>,
    pub focus: Vec<ProjectCard>,
    pub vault: Vec<ProjectCard>,
    pub courses: Vec<CourseCard>,
    /// False if Orca could not say which agents are still working.
    pub orca_available: bool,
}

/// A LearnForge review due within a week.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReview {
    pub title: String,
    pub skill_domain: String,
}

/// A course tracked in LearnForge's `courses.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseTrack {
    pub id: String,
    pub skill_domain: String,
}

/// Where everything is read from.
#[derive(Debug, Clone)]
pub struct MissionPaths {
    pub home: PathBuf,
    pub pm_dir: PathBuf,
    pub projects_dir: PathBuf,
    pub courses_dir: PathBuf,
}

/// What a person can open from a card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    Project { name: String },
    Course { id: String },
    Child { repo: String, child: String },
}

impl MissionPaths {
    fn agentos(&self, file: &str) -> PathBuf {
        self.pm_dir.join(file)
    }

    pub fn board(&self) -> PathBuf {
        self.agentos("board.json")
    }

    /// Git repos in the projects folder and in agentos-pm's other folders.
    pub fn projects(&self) -> Vec<RepoDir> {
        let mut roots = vec![self.projects_dir.clone()];
        roots.extend(self.config().scan_roots);
        let mut repos: Vec<RepoDir> = Vec::new();
        for repo in roots.iter().flat_map(|root| repos_in(root)) {
            if !repos.iter().any(|known| known.name == repo.name) {
                repos.push(repo);
            }
        }
        repos.sort_by_key(|repo| repo.name.to_lowercase());
        repos
    }

    /// P0 and P1 projects, in the order agentos-pm lists them.
    pub fn key_projects(&self) -> Vec<RepoDir> {
        let repos = self.projects();
        let Tiers { p0, p1 } = self.config().tiers;
        p0.iter()
            .chain(&p1)
            .filter_map(|name| repos.iter().find(|repo| repo.name == *name).cloned())
            .collect()
    }

    fn config(&self) -> AgentosConfig {
        read_json(&self.agentos("config.json")).unwrap_or_default()
    }

    /// Course folders. A folder without its own repo groups the ones inside it.
    pub fn courses(&self) -> Vec<RepoDir> {
        let mut courses = repos_in(&self.courses_dir);
        for group in folders_in(&self.courses_dir) {
            if is_repo(&group.path) {
                continue;
            }
            courses.extend(repos_in(&group.path).into_iter().map(|course| RepoDir {
                name: format!("{}/{}", group.name, course.name),
                ..course
            }));
        }
        courses
    }

    /// The folder for `place`, only if it is one that is shown.
    pub fn resolve(
        &self,
        runner: &dyn CommandRunner,
        git: &Path,
        place: &Place,
    ) -> Option<PathBuf> {
        let find = |repos: Vec<RepoDir>, name: &str| {
            let repo = repos.into_iter().find(|repo| repo.name == name)?;
            Some(repo.path)
        };
        match place {
            Place::Project { name } => find(self.projects(), name),
            Place::Course { id } => find(self.courses(), id),
            Place::Child { repo, child } => {
                let git = Git {
                    runner,
                    program: git,
                    dir: &find(self.projects(), repo)?,
                };
                let children = git.child_worktrees().ok()?;
                let found = children
                    .into_iter()
                    .find(|worktree| worktree.name == *child)?;
                Some(found.path)
            }
        }
    }
}

/// Subfolders whose names are safe to show.
fn folders_in(dir: &Path) -> Vec<RepoDir> {
    let mut folders: Vec<RepoDir> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            Some(RepoDir {
                name: safe_label(entry.file_name().to_str()?)?,
                path: entry.path(),
            })
        })
        .collect();
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    folders
}

/// In a linked worktree `.git` is a file. Those belong to another project and
/// show up as its child worktrees.
fn is_repo(dir: &Path) -> bool {
    dir.join(".git").is_dir()
}

fn repos_in(dir: &Path) -> Vec<RepoDir> {
    let mut folders = folders_in(dir);
    folders.retain(|folder| is_repo(&folder.path));
    folders
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AgentosConfig {
    scan_roots: Vec<PathBuf>,
    tiers: Tiers,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Tiers {
    p0: Vec<String>,
    p1: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Board {
    cards: Vec<BoardCard>,
}

#[derive(Debug, Deserialize)]
struct BoardCard {
    repo: String,
    title: String,
    column: String,
    #[serde(default)]
    child_worktree: Option<String>,
    #[serde(default)]
    updated_at: Option<DateTime<Local>>,
}

/// The last snapshot agentos-pm wrote.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Portfolio {
    projects: Vec<PortfolioProject>,
}

#[derive(Debug, Deserialize)]
struct PortfolioProject {
    name: String,
    #[serde(default)]
    phase: String,
    #[serde(default)]
    next_ticket: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChildState {
    Working,
    Finished,
    Idle,
}

/// State of every worktree Orca knows, by folder. `None` if the output can't be
/// read.
fn parse_orca(output: &str) -> Option<BTreeMap<PathBuf, ChildState>> {
    #[derive(Deserialize)]
    struct Output {
        result: Listing,
    }
    #[derive(Deserialize)]
    struct Listing {
        worktrees: Vec<Row>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        path: PathBuf,
        #[serde(default)]
        status: String,
        #[serde(default)]
        workspace_status: String,
        #[serde(default)]
        agents: Vec<Agent>,
    }
    #[derive(Deserialize)]
    struct Agent {
        #[serde(default)]
        state: String,
    }
    let output: Output = serde_json::from_str(output).ok()?;
    let state = |row: &Row| {
        let is_done = !row.agents.is_empty() && row.agents.iter().all(|a| a.state == "done");
        if row.status == "working" {
            ChildState::Working
        } else if is_done || matches!(row.workspace_status.as_str(), "in-review" | "completed") {
            ChildState::Finished
        } else {
            ChildState::Idle
        }
    };
    let rows = output.result.worktrees.into_iter();
    Some(rows.map(|row| (row.path.clone(), state(&row))).collect())
}

pub struct MissionSources<'a> {
    pub runner: &'a dyn CommandRunner,
    pub git: &'a Path,
    pub orca: Option<&'a Path>,
    pub paths: &'a MissionPaths,
    pub reviews: &'a [DueReview],
    pub tracks: &'a [CourseTrack],
}

impl MissionSources<'_> {
    pub fn collect(&self, now: i64) -> MissionControl {
        let orca = self.orca.and_then(|orca| {
            let list = CommandSpec::new(orca, &["worktree", "ps", "--json"], 15);
            let output = self.runner.run(&list).ok()?;
            parse_orca(&output.stdout)
        });
        let reader = Reader {
            sources: self,
            board: read_json(&self.paths.board()).unwrap_or_default(),
            portfolio: read_json(
                &self
                    .paths
                    .home
                    .join("Library/Application Support/AgentOS/portfolio.json"),
            )
            .unwrap_or_default(),
            children: orca.clone().unwrap_or_default(),
            tiers: self.paths.config().tiers,
            now,
        };
        let (projects, courses) = std::thread::scope(|scope| {
            let courses = scope.spawn(|| in_parallel(&self.paths.courses(), |c| reader.course(c)));
            let projects = in_parallel(&self.paths.projects(), |repo| reader.project(repo));
            (projects, courses.join().unwrap_or_default())
        });

        let (mut cards, approvals): (Vec<_>, Vec<_>) = projects.into_iter().unzip();
        let mut approvals: Vec<PendingApproval> = approvals.into_iter().flatten().collect();
        approvals.sort_by_key(|approval| !approval.finished);

        let days = |card: &ProjectCard| card.days_since.unwrap_or(i64::MAX);
        let order = |card: &ProjectCard| {
            let listed = reader.tiers.p0.iter().position(|name| *name == card.name);
            (card.tier, listed, days(card))
        };
        cards.sort_by_key(order);
        // Without any P0 the two projects touched last take their place.
        if reader.tiers.p0.is_empty() {
            cards.sort_by_key(days);
        }
        let in_focus = cards
            .iter()
            .take_while(|card| card.tier == Tier::P0 || reader.tiers.p0.is_empty())
            .take(MAX_FOCUS)
            .count();
        let mut vault = cards.split_off(in_focus);
        vault.sort_by_key(order);

        let mut courses = courses;
        courses.sort_by_key(|course| std::cmp::Reverse(course.last_practiced));
        MissionControl {
            approvals,
            focus: cards,
            vault,
            courses,
            orca_available: orca.is_some(),
        }
    }
}

/// Runs `read` on every repo, a few at a time, and keeps their order.
fn in_parallel<T: Send>(repos: &[RepoDir], read: impl Fn(&RepoDir) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, T)> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS)
            .map(|_| {
                scope.spawn(|| {
                    let mut results = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(repo) = repos.get(at) else { break };
                        results.push((at, read(repo)));
                    }
                    results
                })
            })
            .collect();
        readers
            .into_iter()
            .flat_map(|reader| reader.join().unwrap_or_default())
            .collect()
    });
    results.sort_by_key(|(at, _)| *at);
    results.into_iter().map(|(_, result)| result).collect()
}

/// What git says about a repo's last work.
#[derive(Default)]
struct LastWork {
    /// Time and subject of the last commit, skipping merges if possible.
    commit: Option<(i64, String)>,
    touched_at: Option<i64>,
    changed_files: Vec<String>,
}

/// Plan files in the order they are trusted.
const PLANS: [(&str, Source); 2] = [("PLAN.md", Source::Plan), ("README.md", Source::Readme)];

/// Where courses keep their numbered lessons.
const LESSON_FOLDERS: [&str; 6] = [
    "",
    "notes",
    "notes/chapters",
    "lessons",
    "chapters",
    "exercises",
];

/// Words in course names that don't say what the course is about.
const GENERIC_WORDS: [&str; 18] = [
    "build",
    "code",
    "coding",
    "course",
    "crash",
    "development",
    "exercise",
    "fundamentals",
    "game",
    "learn",
    "masters",
    "practical",
    "practice",
    "project",
    "starter",
    "system",
    "using",
    "web",
];

struct Reader<'a> {
    sources: &'a MissionSources<'a>,
    board: Board,
    portfolio: Portfolio,
    children: BTreeMap<PathBuf, ChildState>,
    tiers: Tiers,
    now: i64,
}

impl Reader<'_> {
    fn clean(&self, text: &str) -> Option<String> {
        clean(text, &self.sources.paths.home)
    }

    fn git<'b>(&'b self, dir: &'b Path) -> Git<'b> {
        Git {
            runner: self.sources.runner,
            program: self.sources.git,
            dir,
        }
    }

    fn days_since(&self, at: Option<i64>) -> Option<i64> {
        at.map(|at| ((self.now - at) / DAY).max(0))
    }

    fn last_work(&self, git: Git) -> LastWork {
        let log = git.read(&["log", "-n", "3", "--format=%ct%x09%s"]);
        let log = log.ok().flatten().unwrap_or_default();
        let commits: Vec<(i64, &str)> = log
            .lines()
            .filter_map(|line| {
                let (at, subject) = line.split_once('\t')?;
                Some((at.parse().ok()?, subject))
            })
            .collect();
        let commit = commits
            .iter()
            .find(|(_, subject)| !subject.starts_with("Merge "))
            .or(commits.first());
        LastWork {
            commit: commit
                .and_then(|(at, subject)| Some((*at, self.clean(commit_subject(subject))?))),
            touched_at: commits.first().map(|(at, _)| *at),
            changed_files: git.changed_files().ok().flatten().unwrap_or_default(),
        }
    }

    fn handoff(&self, dir: &Path) -> Handoff {
        let text = std::fs::read_to_string(dir.join("HANDOFF.md")).unwrap_or_default();
        parse_handoff(&text, &self.sources.paths.home)
    }

    /// Checkbox progress of the first plan file that has any, and its next step.
    fn plan(&self, dir: &Path) -> Option<(Bar, Option<String>)> {
        PLANS.iter().find_map(|(file, source)| {
            let text = std::fs::read_to_string(dir.join(file)).ok()?;
            let (progress, next) = checkboxes(&text, &self.sources.paths.home);
            let bar = Bar {
                progress,
                source: *source,
            };
            // One box is a note, not a plan.
            (progress.total >= 2).then_some((bar, next))
        })
    }

    fn cards<'b>(&'b self, repo: &'b str, column: &'b str) -> impl Iterator<Item = &'b BoardCard> {
        let cards = self.board.cards.iter();
        cards.filter(move |card| card.repo == repo && card.column == column)
    }

    fn project(&self, repo: &RepoDir) -> (ProjectCard, Vec<PendingApproval>) {
        let git = self.git(&repo.path);
        let work = self.last_work(git);
        let handoff = self.handoff(&repo.path);
        let plan = self.plan(&repo.path);
        let snapshot = self.portfolio.projects.iter().find(|p| p.name == repo.name);
        let approvals = self.approvals(repo, git).unwrap_or_default();
        let finished = approvals
            .iter()
            .filter(|approval| approval.finished)
            .count();
        let days_since = self.days_since(work.touched_at);
        let uncommitted = work.changed_files.len();

        let shipped: Vec<String> = self
            .cards(&repo.name, "completed")
            .filter_map(|card| self.clean(&card.title))
            .chain(handoff.shipped.iter().map(|(_, text)| text.clone()))
            .collect();
        let noted = || {
            let planned = ["in_progress", "ready", "backlog"]
                .iter()
                .flat_map(|column| self.cards(&repo.name, column))
                .map(|card| card.title.as_str());
            let ticket = snapshot.map(|project| {
                // A marker agentos-pm puts before work that has started.
                project.next_ticket.trim_start_matches("[進行中] ")
            });
            let from_board = planned
                .chain(ticket)
                .filter_map(|text| Some((self.clean(text)?, Source::Board)));
            let from_handoff = handoff
                .next
                .iter()
                .map(|text| (text.clone(), Source::Handoff));
            let from_plan = plan
                .iter()
                .filter_map(|(bar, next)| Some((next.clone()?, bar.source)));
            from_handoff
                .chain(from_board)
                .chain(from_plan)
                .find(|(text, _)| !is_filler(text) && !shipped.contains(text))
                .map(|(text, source)| Next::Text { text, source })
        };
        let next = if finished > 0 {
            Next::Review { count: finished }
        } else {
            noted().unwrap_or(match uncommitted {
                0 => Next::PickNext,
                count => Next::Commit { count },
            })
        };

        let on_board = self
            .board
            .cards
            .iter()
            .filter(|card| card.repo == repo.name)
            .count();
        let board_bar = (on_board >= 2).then(|| Bar {
            progress: Progress {
                done: self.cards(&repo.name, "completed").count(),
                total: on_board,
            },
            source: Source::Board,
        });
        let plan_bar = plan.map(|(bar, _)| bar);
        // A README's boxes are often a feature list, so the board goes first.
        let progress = match plan_bar {
            Some(bar) if bar.source == Source::Plan => Some(bar),
            bar => board_bar.or(bar),
        };

        let phase = handoff.phase.clone().or_else(|| {
            let phase = snapshot.map(|project| project.phase.as_str())?;
            // agentos-pm's own placeholders.
            let is_placeholder = ["Has ", "`", "Untracked"]
                .iter()
                .any(|start| phase.starts_with(start));
            (!is_placeholder).then(|| self.clean(phase))?
        });
        let card = ProjectCard {
            name: repo.name.clone(),
            tier: if self.tiers.p0.contains(&repo.name) {
                Tier::P0
            } else if self.tiers.p1.contains(&repo.name) {
                Tier::P1
            } else {
                Tier::P2
            },
            phase,
            left_off: self.left_off(repo, &handoff, work.commit),
            progress,
            next,
            days_since,
            uncommitted,
            approvals: finished,
            dormant: days_since.is_some_and(|days| days > DORMANT_DAYS),
        };
        (card, approvals)
    }

    /// The handoff or board, unless git has work from a later day.
    fn left_off(
        &self,
        repo: &RepoDir,
        handoff: &Handoff,
        commit: Option<(i64, String)>,
    ) -> Option<Note> {
        let shipped = handoff.shipped.first().map(|(date, text)| Note {
            text: text.clone(),
            source: Source::Handoff,
            at: date.or(handoff.updated).and_then(noon),
        });
        let completed = self
            .cards(&repo.name, "completed")
            .max_by_key(|card| card.updated_at)
            .and_then(|card| {
                Some(Note {
                    text: self.clean(&card.title)?,
                    source: Source::Board,
                    at: card.updated_at.map(|at| at.timestamp()),
                })
            });
        let commit = commit.map(|(at, text)| Note {
            text,
            source: Source::Git,
            at: Some(at),
        });
        // On a tie the first wins, so the order here is the order of trust.
        [shipped, completed, commit]
            .into_iter()
            .flatten()
            .reduce(|best, note| {
                if day(note.at) > day(best.at) {
                    note
                } else {
                    best
                }
            })
    }

    fn approvals(&self, repo: &RepoDir, git: Git) -> Result<Vec<PendingApproval>, SourceError> {
        let children = git.child_worktrees()?;
        if children.is_empty() {
            return Ok(Vec::new());
        }
        let base = git.base_branch()?;
        let mut approvals = Vec::new();
        for child in children {
            let state = self.children.get(&child.path);
            let range = format!("{base}..{}", child.branch);
            let commits = git.count(&["rev-list", "--count", &range])?.unwrap_or(0);
            if commits == 0 || state == Some(&ChildState::Working) {
                continue;
            }
            let Some(name) = safe_label(&child.name) else {
                continue;
            };
            let in_review = self
                .cards(&repo.name, "in_review")
                .find(|card| card.child_worktree.as_deref() == Some(&child.name));
            let in_child = self.git(&child.path);
            let title = match in_review {
                Some(card) => self.clean(&card.title),
                None => self.last_work(in_child).commit.map(|(_, subject)| subject),
            };
            approvals.push(PendingApproval {
                action_id: merge_action_id(&repo.name, &name),
                repo: repo.name.clone(),
                title: title.unwrap_or_else(|| name.clone()),
                child: name,
                commits,
                uncommitted: in_child.uncommitted()?.unwrap_or(0),
                finished: in_review.is_some() || state == Some(&ChildState::Finished),
            });
        }
        Ok(approvals)
    }

    fn course(&self, course: &RepoDir) -> CourseCard {
        let work = self.last_work(self.git(&course.path));
        let handoff = self.handoff(&course.path);
        let (provider, name) = match course.name.split_once('/') {
            Some((provider, name)) => (Some(provider.to_string()), name),
            None => (None, course.name.as_str()),
        };
        // Cloned courses carry their author's commits, so the local history of
        // HEAD and edited files say more about practice than the commit date.
        let last_practiced = work
            .changed_files
            .iter()
            .map(|file| modified_at(&course.path.join(file.trim_matches('"'))))
            .chain([last_head_move(&course.path).or(work.touched_at)])
            .max()
            .flatten();
        let days_since = self.days_since(last_practiced);
        let active = days_since.is_some_and(|days| days <= DORMANT_DAYS);

        let lessons = lessons(&course.path);
        let last_subject = work.commit.as_ref().map_or("", |(_, subject)| subject);
        let lesson = match_chapter(&lessons, last_subject);
        let lesson_title = |at: usize| lessons.get(at).and_then(|name| chapter_title(name));
        let plan = self.plan(&course.path);
        let current = match lesson.and_then(lesson_title) {
            Some(text) => Some(Note {
                text,
                source: Source::Lessons,
                at: last_practiced,
            }),
            None => self.left_off(course, &handoff, work.commit.clone()),
        };
        let next = lesson
            .and_then(|at| Some((lesson_title(at + 1)?, Source::Lessons)))
            .or_else(|| Some((handoff.next.first()?.clone(), Source::Handoff)))
            .or_else(|| {
                plan.as_ref()
                    .and_then(|(bar, next)| Some((next.clone()?, bar.source)))
            })
            .map(|(text, source)| Next::Text { text, source });
        CourseCard {
            id: course.name.clone(),
            name: name.to_string(),
            current,
            progress: lesson
                .map(|at| Bar {
                    progress: Progress {
                        done: at + 1,
                        total: lessons.len(),
                    },
                    source: Source::Lessons,
                })
                .or(plan.map(|(bar, _)| bar)),
            next: next.unwrap_or(match work.changed_files.len() {
                0 => Next::PickNext,
                count => Next::Commit { count },
            }),
            last_practiced,
            days_since,
            active,
            needs_nudge: active && days_since > Some(DECAY_DAYS),
            reviews_due: self.reviews_for(name, provider.as_deref().unwrap_or(name)),
            provider,
        }
    }

    /// Reviews in the skill domain LearnForge gives the course's provider, or
    /// that share a telling word with the course's name.
    fn reviews_for(&self, course: &str, provider: &str) -> usize {
        let track = self
            .sources
            .tracks
            .iter()
            .find(|track| track.id == provider);
        let stems = |text: &str| -> Vec<String> {
            let words = words(text).into_iter();
            words
                .map(|word| word.trim_end_matches('s').to_string())
                .collect()
        };
        let mut topics = stems(course);
        topics.retain(|word| !GENERIC_WORDS.contains(&word.as_str()));
        let reviews = self.sources.reviews.iter();
        reviews
            .filter(|review| {
                track.is_some_and(|track| track.skill_domain == review.skill_domain)
                    || stems(&review.title)
                        .iter()
                        .any(|word| topics.contains(word))
            })
            .count()
    }
}

/// File names of the numbered lessons, in order. Empty if there are too few to
/// tell them from other numbered files.
fn lessons(course: &Path) -> Vec<String> {
    LESSON_FOLDERS
        .iter()
        .map(|folder| {
            let entries = std::fs::read_dir(course.join(folder)).into_iter().flatten();
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| chapter_title(name).is_some() && safe_label(name).is_some())
                .collect();
            let number = |name: &String| -> Option<u16> {
                name.split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse()
                    .ok()
            };
            names.sort_by_key(|name| (number(name), name.clone()));
            names
        })
        .find(|names| names.len() >= 3)
        .unwrap_or_default()
}

/// When HEAD last moved on this Mac: a commit, checkout, pull or clone.
fn last_head_move(repo: &Path) -> Option<i64> {
    let log = std::fs::read_to_string(repo.join(".git/logs/HEAD")).ok()?;
    // `<old> <new> <name> <email> <seconds> <zone>\t<what>`
    let (who, _) = log.lines().last()?.split_once('\t')?;
    who.rsplit(' ').nth(1)?.parse().ok()
}

fn noon(date: NaiveDate) -> Option<i64> {
    let noon = Local.from_local_datetime(&date.and_hms_opt(12, 0, 0)?);
    Some(noon.earliest()?.timestamp())
}

fn day(at: Option<i64>) -> Option<NaiveDate> {
    Some(Local.timestamp_opt(at?, 0).earliest()?.date_naive())
}

/// Title of the card that is in review for this child worktree.
pub(crate) fn board_title(board: &Path, repo: &str, child: &str) -> Option<String> {
    let board: Board = read_json(board).ok()?;
    let card = board.cards.into_iter().find(|card| {
        card.repo == repo
            && card.column == "in_review"
            && card.child_worktree.as_deref() == Some(child)
    })?;
    (!card.title.chars().any(char::is_control)).then_some(card.title)
}

/// `feat(ui): add filters` becomes `add filters`.
pub(crate) fn commit_subject(subject: &str) -> &str {
    let is_kind = |kind: &str| {
        let name = kind.split('(').next().unwrap_or(kind).trim_end_matches('!');
        !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-')
    };
    match subject.split_once(": ") {
        Some((kind, rest)) if is_kind(kind) && !rest.trim().is_empty() => rest,
        _ => subject,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::SystemRunner;
    use crate::test_support::TempDir;
    use std::process::Command;

    /// Builds real repos with real git in a temporary home.
    struct World {
        dir: TempDir,
        now: i64,
    }

    const GIT: &str = "/usr/bin/git";

    impl World {
        fn new() -> Self {
            let world = Self {
                dir: TempDir::new("mission"),
                now: 1_800_000_000,
            };
            world.write(
                "pm/config.json",
                r#"{"tiers":{"p0":["alpha","beta","gamma"],"p1":["delta"]}}"#,
            );
            world
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.path(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn git(&self, repo: &str, days_ago: i64, args: &[&str]) {
            let date = format!("{} +0000", self.now - days_ago * DAY);
            let status = Command::new(GIT)
                .arg("-C")
                .arg(self.path(repo))
                .args([
                    "-c",
                    "user.name=Synthetic",
                    "-c",
                    "user.email=s@example.invalid",
                ])
                .args(args)
                .env("GIT_AUTHOR_DATE", &date)
                .env("GIT_COMMITTER_DATE", &date)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        }

        fn commit(&self, repo: &str, days_ago: i64, subject: &str) {
            self.git(
                repo,
                days_ago,
                &["commit", "--allow-empty", "-q", "-m", subject],
            );
        }

        fn repo(&self, repo: &str, days_ago: i64, subject: &str) {
            std::fs::create_dir_all(self.path(repo)).unwrap();
            self.git(repo, days_ago, &["init", "-q", "-b", "main"]);
            self.commit(repo, days_ago, subject);
        }

        fn paths(&self) -> MissionPaths {
            MissionPaths {
                home: self.dir.path().to_path_buf(),
                pm_dir: self.path("pm"),
                projects_dir: self.path("projects"),
                courses_dir: self.path("courses"),
            }
        }

        fn collect_with(&self, reviews: &[DueReview], tracks: &[CourseTrack]) -> MissionControl {
            MissionSources {
                runner: &SystemRunner::new(self.dir.path()),
                git: Path::new(GIT),
                orca: None,
                paths: &self.paths(),
                reviews,
                tracks,
            }
            .collect(self.now)
        }

        fn collect(&self) -> MissionControl {
            self.collect_with(&[], &[])
        }
    }

    fn find<'a>(mission: &'a MissionControl, name: &str) -> &'a ProjectCard {
        let mut cards = mission.focus.iter().chain(&mission.vault);
        cards.find(|card| card.name == name).expect(name)
    }

    fn text(next: &Next) -> &str {
        match next {
            Next::Text { text, .. } => text,
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn two_p0_projects_at_most_are_in_focus() {
        let world = World::new();
        for name in ["alpha", "beta", "gamma", "delta", "extra"] {
            world.repo(&format!("projects/{name}"), 1, "feat: start");
        }
        world.write("projects/not-a-repo/README.md", "");
        let mission = world.collect();
        let names = |cards: &[ProjectCard]| -> Vec<(String, Tier)> {
            cards.iter().map(|c| (c.name.clone(), c.tier)).collect()
        };
        assert_eq!(
            names(&mission.focus),
            [
                ("alpha".to_string(), Tier::P0),
                ("beta".to_string(), Tier::P0)
            ]
        );
        assert_eq!(
            names(&mission.vault),
            [
                ("gamma".to_string(), Tier::P0),
                ("delta".to_string(), Tier::P1),
                ("extra".to_string(), Tier::P2),
            ]
        );
    }

    #[test]
    fn handoff_and_board_answer_first() {
        let world = World::new();
        world.repo("projects/alpha", 3, "chore: tidy");
        let shipped = Local.timestamp_opt(world.now - DAY, 0).unwrap();
        world.write(
            "projects/alpha/HANDOFF.md",
            &format!(
                "- **Current Phase**: Phase 2\n## Shipped Features\n- ✅ **{}**: CSV import\n\
                 ## Immediate Next Actions\n1. CSV import\n2. CSV export\n",
                shipped.format("%Y-%m-%d")
            ),
        );
        world.write(
            "pm/board.json",
            r#"{"cards":[
                {"repo":"alpha","title":"Done one","column":"completed"},
                {"repo":"alpha","title":"Done two","column":"completed"},
                {"repo":"alpha","title":"Later","column":"backlog","child_worktree":null},
                {"repo":"delta","title":"Ready card","column":"ready"},
                {"repo":"delta","title":"Started card","column":"in_progress"}
            ]}"#,
        );
        world.repo("projects/delta", 1, "feat: start");
        let mission = world.collect();

        let alpha = find(&mission, "alpha");
        assert_eq!(alpha.phase.as_deref(), Some("Phase 2"));
        let left_off = alpha.left_off.as_ref().unwrap();
        assert_eq!(
            (left_off.text.as_str(), left_off.source),
            ("CSV import", Source::Handoff)
        );
        assert_eq!(text(&alpha.next), "CSV export", "shipped work is not next");
        assert_eq!(
            alpha.progress,
            Some(Bar {
                progress: Progress { done: 2, total: 3 },
                source: Source::Board
            })
        );
        assert_eq!(text(&find(&mission, "delta").next), "Started card");
    }

    #[test]
    fn a_repo_without_a_handoff_still_answers_both_questions() {
        let world = World::new();
        world.repo("projects/alpha", 2, "feat: login form");
        world.write(
            "projects/alpha/PLAN.md",
            "- [x] Login form\n- [x] Session\n- [ ] Password reset\n- [ ] Docs\n",
        );
        world.git("projects/alpha", 2, &["add", "."]);
        world.commit("projects/alpha", 2, "Merge branch 'x'");
        world.commit("projects/alpha", 2, "docs: add plan");
        world.repo("projects/beta", 1, "fix: crash");
        world.write("projects/beta/a.txt", "");
        world.write("projects/beta/b.txt", "");
        world.repo("projects/delta", 40, "feat: last touch");
        let mission = world.collect();

        let alpha = find(&mission, "alpha");
        let left_off = alpha.left_off.as_ref().unwrap();
        assert_eq!(
            (left_off.text.as_str(), left_off.source),
            ("add plan", Source::Git)
        );
        assert_eq!(
            alpha.next,
            Next::Text {
                text: "Password reset".into(),
                source: Source::Plan
            }
        );
        assert_eq!(
            alpha.progress.as_ref().unwrap().progress,
            Progress { done: 2, total: 4 }
        );

        let beta = find(&mission, "beta");
        assert_eq!(beta.next, Next::Commit { count: 2 });
        assert_eq!(
            (beta.uncommitted, beta.dormant, beta.days_since),
            (2, false, Some(1))
        );

        let delta = find(&mission, "delta");
        assert_eq!(delta.next, Next::PickNext);
        assert!(delta.dormant);
        assert_eq!(delta.left_off.as_ref().unwrap().text, "last touch");
    }

    #[test]
    fn newer_commits_beat_an_old_handoff() {
        let world = World::new();
        world.repo("projects/alpha", 1, "feat: new screen");
        world.write(
            "projects/alpha/HANDOFF.md",
            "## Shipped Features\n- ✅ **2020-01-01**: Ancient feature\n",
        );
        let mission = world.collect();
        let left_off = find(&mission, "alpha").left_off.as_ref().unwrap();
        assert_eq!(
            (left_off.text.as_str(), left_off.source),
            ("new screen", Source::Git)
        );
    }

    #[test]
    fn child_worktrees_with_new_commits_wait_for_approval() {
        let world = World::new();
        world.repo("projects/alpha", 2, "feat: start");
        for (name, branch) in [
            ("done-one", "orca/done-one"),
            ("idle", "orca/idle"),
            ("same", "orca/same"),
        ] {
            let path = world.path(&format!("children/{name}"));
            world.git(
                "projects/alpha",
                2,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    branch,
                    path.to_str().unwrap(),
                ],
            );
        }
        world.commit("children/done-one", 1, "feat: finished work");
        world.write("children/done-one/HANDOFF.md", "");
        world.commit("children/idle", 1, "wip");
        world.write("children/idle/open.txt", "");
        world.write(
            "pm/board.json",
            r#"{"cards":[{"repo":"alpha","title":"The finished work","column":"in_review","child_worktree":"done-one"}]}"#,
        );
        let mission = world.collect();
        let seen: Vec<_> = mission
            .approvals
            .iter()
            .map(|a| {
                (
                    a.child.as_str(),
                    a.title.as_str(),
                    a.finished,
                    a.commits,
                    a.uncommitted,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("done-one", "The finished work", true, 1, 0),
                ("idle", "wip", false, 1, 1)
            ]
        );
        assert_eq!(
            mission.approvals[0].action_id,
            "project.alpha.merge.done-one"
        );
        let alpha = find(&mission, "alpha");
        assert_eq!(alpha.approvals, 1, "only finished work needs approval");
        assert_eq!(alpha.next, Next::Review { count: 1 });
    }

    #[test]
    fn a_working_agent_is_not_waiting_and_a_done_one_is_finished() {
        let list = r#"{"result":{"worktrees":[
            {"path":"/synthetic/a","status":"working","workspaceStatus":"in-progress","agents":[{"state":"working"}]},
            {"path":"/synthetic/b","status":"active","workspaceStatus":"in-progress","agents":[{"state":"done"}]},
            {"path":"/synthetic/c","status":"inactive","workspaceStatus":"in-review"},
            {"path":"/synthetic/d","status":"inactive","workspaceStatus":"in-progress","agents":[]}
        ]}}"#;
        let states = parse_orca(list).unwrap();
        let state = |name: &str| states[Path::new("/synthetic").join(name).as_path()];
        assert_eq!(state("a"), ChildState::Working);
        assert_eq!(state("b"), ChildState::Finished);
        assert_eq!(state("c"), ChildState::Finished);
        assert_eq!(state("d"), ChildState::Idle);
        assert!(parse_orca("not json").is_none());
    }

    #[test]
    fn courses_show_chapter_decay_and_matching_reviews() {
        let world = World::new();
        world.repo("courses/ai/agents-v2", 8, "calling a tool");
        for lesson in [
            "01-Intro.md",
            "02-Tool-Calling.md",
            "03-Evals.md",
            "04-Loop.md",
        ] {
            world.write(&format!("courses/ai/agents-v2/notes/{lesson}"), "");
        }
        world.git("courses/ai/agents-v2", 8, &["add", "."]);
        world.git(
            "courses/ai/agents-v2",
            8,
            &["commit", "-q", "--amend", "--no-edit"],
        );
        world.repo("courses/solo", 2, "notes: Browser Automation chapter guide");
        world.repo("courses/bootdev/bookbot", 90, "finish this project");
        world.write("courses/empty-group/readme.txt", "");
        let review = |title: &str, domain: &str| DueReview {
            title: title.into(),
            skill_domain: domain.into(),
        };
        let mission = world.collect_with(
            &[
                review("Evaluating agents", "ai_workflow"),
                review("B-trees", "system_design"),
            ],
            &[CourseTrack {
                id: "bootdev".into(),
                skill_domain: "system_design".into(),
            }],
        );
        let ids: Vec<_> = mission.courses.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["solo", "ai/agents-v2", "bootdev/bookbot"],
            "latest first"
        );

        let solo = &mission.courses[0];
        assert_eq!(
            (solo.active, solo.needs_nudge, solo.days_since),
            (true, false, Some(2))
        );
        assert_eq!(
            solo.current.as_ref().unwrap().text,
            "Browser Automation chapter guide"
        );
        assert_eq!((solo.next.clone(), solo.reviews_due), (Next::PickNext, 0));

        let agents = &mission.courses[1];
        assert_eq!(agents.provider.as_deref(), Some("ai"));
        let current = agents.current.as_ref().unwrap();
        assert_eq!(
            (current.text.as_str(), current.source),
            ("2 · Tool Calling", Source::Lessons)
        );
        assert_eq!(text(&agents.next), "3 · Evals");
        assert_eq!(
            agents.progress.as_ref().unwrap().progress,
            Progress { done: 2, total: 4 }
        );
        assert!(agents.active && agents.needs_nudge);
        assert_eq!(agents.reviews_due, 1);

        let bookbot = &mission.courses[2];
        assert!(
            !bookbot.active && !bookbot.needs_nudge,
            "dormant, so no daily nagging"
        );
        assert_eq!(bookbot.reviews_due, 1, "same domain as its provider");
    }

    #[test]
    fn working_on_a_course_without_committing_counts_as_practice() {
        let world = World::new();
        world.repo("courses/solo", 60, "upstream commit");
        world.write("courses/solo/exercise.ts", "");
        let file = std::fs::File::options()
            .write(true)
            .open(world.path("courses/solo/exercise.ts"))
            .unwrap();
        let edited =
            std::time::UNIX_EPOCH + std::time::Duration::from_secs((world.now - 3 * DAY) as u64);
        file.set_modified(edited).unwrap();
        assert_eq!(world.collect().courses[0].days_since, Some(3));
    }

    #[test]
    fn only_shown_folders_can_be_opened() {
        let world = World::new();
        world.repo("projects/alpha", 1, "feat: start");
        world.repo("courses/ai/mcp", 1, "start");
        let child = world.path("children/one");
        world.git(
            "projects/alpha",
            1,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "one",
                child.to_str().unwrap(),
            ],
        );
        let runner = SystemRunner::new(world.dir.path());
        let paths = world.paths();
        let open = |place| paths.resolve(&runner, Path::new(GIT), &place);
        let project = |name: &str| Place::Project { name: name.into() };
        assert_eq!(open(project("alpha")), Some(world.path("projects/alpha")));
        assert_eq!(
            open(Place::Course {
                id: "ai/mcp".into()
            }),
            Some(world.path("courses/ai/mcp"))
        );
        let found = open(Place::Child {
            repo: "alpha".into(),
            child: "one".into(),
        })
        .unwrap();
        assert_eq!(found.canonicalize().unwrap(), child.canonicalize().unwrap());
        for name in ["../alpha", "/etc", "", "nope"] {
            assert_eq!(open(project(name)), None);
            assert_eq!(open(Place::Course { id: name.into() }), None);
            let child = Place::Child {
                repo: "alpha".into(),
                child: name.into(),
            };
            assert_eq!(open(child), None);
        }
    }

    #[test]
    fn missing_tools_and_files_leave_an_empty_board_not_an_error() {
        let world = World::new();
        std::fs::create_dir_all(world.path("projects")).unwrap();
        let mission = world.collect();
        assert!(mission.focus.is_empty() && mission.vault.is_empty());
        assert!(!mission.orca_available);
    }
}
