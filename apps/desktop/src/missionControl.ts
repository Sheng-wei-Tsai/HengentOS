/**
 * Types, copy and view logic for Mission Control: projects and courses.
 * The types mirror `crates/control/src/mission.rs`.
 */
import type { Lang } from "./i18n";

export type Source = "handoff" | "board" | "git" | "plan" | "readme" | "lessons";
export type Note = { text: string; source: Source; at: number | null };
export type Next =
  | { kind: "text"; text: string; source: Source }
  | { kind: "review"; count: number }
  | { kind: "commit"; count: number }
  | { kind: "pick_next" };
export type Progress = { done: number; total: number; source: Source };

export type ProjectCard = {
  name: string;
  tier: "p0" | "p1" | "p2";
  phase: string | null;
  left_off: Note | null;
  progress: Progress | null;
  next: Next;
  days_since: number | null;
  uncommitted: number;
  /** Child worktrees waiting for a review. */
  approvals: number;
  dormant: boolean;
};

export type CourseCard = {
  /** Folder below the courses folder. */
  id: string;
  name: string;
  provider: string | null;
  /** Current chapter, or the last thing worked on. */
  current: Note | null;
  progress: Progress | null;
  next: Next;
  last_practiced: number | null;
  days_since: number | null;
  active: boolean;
  needs_nudge: boolean;
  reviews_due: number;
};

export type PendingApproval = {
  repo: string;
  child: string;
  title: string;
  commits: number;
  uncommitted: number;
  finished: boolean;
  action_id: string;
};

export type MissionData = {
  approvals: PendingApproval[];
  /** At most two. */
  focus: ProjectCard[];
  vault: ProjectCard[];
  courses: CourseCard[];
  /** False if Orca could not say which agents are still working. */
  orca_available: boolean;
};

/** What `open_place` can open. */
export type Place =
  | { kind: "project"; name: string }
  | { kind: "course"; id: string }
  | { kind: "child"; repo: string; child: string };
export type OpenIn = "orca" | "terminal";

export const FILTERS = ["all", "approval", "dirty", "dormant"] as const;
export type Filter = (typeof FILTERS)[number];

const MAX_FOCUS_COURSES = 2;

const en = {
  title: "Mission Control",
  inboxTitle: "Approval inbox",
  inboxEmpty: "No finished work is waiting for you.",
  inboxOpen: (n: number) => `Not marked as finished (${n})`,
  commits: (n: number) => `${n} ${n === 1 ? "commit" : "commits"}`,
  uncommitted: (n: number) => `${n} uncommitted ${n === 1 ? "file" : "files"}`,
  orcaOff: "Orca didn't answer, so this can't tell which agents are still working.",
  review: "Review",
  approve: "Approve",
  approvals: (n: number) => `${n} to approve`,
  focusTitle: "Focus",
  focusEmpty: "No project is in focus.",
  project: "Project",
  course: "Course",
  leftOff: "Where I left off",
  current: "Current chapter",
  progress: "Progress",
  steps: (done: number, total: number) => `${done} of ${total}`,
  noProgress: "No checklist found",
  nothingYet: "No notes or commits yet",
  next: "Next action",
  openOrca: "Continue in Orca",
  openTerminal: "Open Terminal",
  coursesTitle: "Courses",
  coursesEmpty: "No courses found.",
  noActive: "No course was touched in the last 30 days.",
  paused: (n: number) => `Paused courses (${n})`,
  nudge: "Time to practise",
  reviewsDue: (n: number) => `${n} ${n === 1 ? "review" : "reviews"} due`,
  vaultTitle: "Other projects",
  vaultMore: (n: number) => `P2 vault (${n})`,
  vaultEmpty: "No project matches this filter.",
  filters: {
    all: "All",
    approval: "Needs approval",
    dirty: "Uncommitted",
    dormant: "Untouched over 30 days",
  } as Record<Filter, string>,
  dormant: "Untouched over 30 days",
  sources: {
    handoff: "from HANDOFF.md",
    board: "from the board",
    git: "from git",
    plan: "from the plan",
    readme: "from the README",
    lessons: "from the lesson files",
  } as Record<Source, string>,
  nextReview: (n: number) => `Review ${n} finished ${n === 1 ? "branch" : "branches"}`,
  nextCommit: (n: number) => `Commit or drop ${n} changed ${n === 1 ? "file" : "files"}`,
  nextPick: "Pick the next step. No open task was found",
  today: "Today",
  daysAgo: (n: number) => `${n} ${n === 1 ? "day" : "days"} ago`,
  unknownDate: "Date unknown",
};

export type MissionCopy = typeof en;

const zh: MissionCopy = {
  title: "任務控制",
  inboxTitle: "待核准",
  inboxEmpty: "目前沒有等你檢視的完成項目。",
  inboxOpen: (n) => `尚未標示完成（${n}）`,
  commits: (n) => `${n} 個 commit`,
  uncommitted: (n) => `${n} 個檔案未提交`,
  orcaOff: "Orca 沒有回應，因此無法判斷哪些 Agent 仍在工作。",
  review: "檢視",
  approve: "核准",
  approvals: (n) => `${n} 項待核准`,
  focusTitle: "專注",
  focusEmpty: "目前沒有專注的專案。",
  project: "專案",
  course: "課程",
  leftOff: "上次做到哪裡",
  current: "目前章節",
  progress: "進度",
  steps: (done, total) => `${done} / ${total}`,
  noProgress: "找不到待辦清單",
  nothingYet: "還沒有筆記或 commit",
  next: "下一步",
  openOrca: "在 Orca 繼續",
  openTerminal: "開啟終端機",
  coursesTitle: "課程",
  coursesEmpty: "找不到課程。",
  noActive: "最近 30 天沒有碰過任何課程。",
  paused: (n) => `暫停的課程（${n}）`,
  nudge: "該練習了",
  reviewsDue: (n) => `${n} 項待複習`,
  vaultTitle: "其他專案",
  vaultMore: (n) => `P2 專案庫（${n}）`,
  vaultEmpty: "沒有符合這個篩選條件的專案。",
  filters: { all: "全部", approval: "待核准", dirty: "未提交", dormant: "超過 30 天沒動" },
  dormant: "超過 30 天沒動",
  sources: {
    handoff: "來自 HANDOFF.md",
    board: "來自看板",
    git: "來自 git",
    plan: "來自計畫",
    readme: "來自 README",
    lessons: "來自課程檔案",
  },
  nextReview: (n) => `檢視 ${n} 個已完成的分支`,
  nextCommit: (n) => `提交或捨棄 ${n} 個變更的檔案`,
  nextPick: "決定下一步，找不到未完成的項目",
  today: "今天",
  daysAgo: (n) => `${n} 天前`,
  unknownDate: "日期不明",
};

export const MISSION_COPY: Record<Lang, MissionCopy> = { zh, en };

const MATCHES: Record<Filter, (card: ProjectCard) => boolean> = {
  all: () => true,
  approval: (card) => card.approvals > 0,
  dirty: (card) => card.uncommitted > 0,
  dormant: (card) => card.dormant,
};

export function filterVault(vault: ProjectCard[], filter: Filter): ProjectCard[] {
  return vault.filter(MATCHES[filter]);
}

export function countByFilter(vault: ProjectCard[]): Record<Filter, number> {
  const count = (filter: Filter) => filterVault(vault, filter).length;
  return {
    all: count("all"),
    approval: count("approval"),
    dirty: count("dirty"),
    dormant: count("dormant"),
  };
}

/** P2 stays collapsed, unless someone asked for a kind of project. */
export function splitVault(vault: ProjectCard[], filter: Filter) {
  const cards = filterVault(vault, filter);
  if (filter !== "all") return { open: cards, collapsed: [] };
  return {
    open: cards.filter((card) => card.tier !== "p2"),
    collapsed: cards.filter((card) => card.tier === "p2"),
  };
}

export function splitCourses(courses: CourseCard[]) {
  const track = courses.filter((course) => course.active);
  return {
    focus: track.slice(0, MAX_FOCUS_COURSES),
    track,
    paused: courses.filter((course) => !course.active),
  };
}

export function nextText(next: Next, lang: Lang): string {
  const copy = MISSION_COPY[lang];
  switch (next.kind) {
    case "text":
      return next.text;
    case "review":
      return copy.nextReview(next.count);
    case "commit":
      return copy.nextCommit(next.count);
    case "pick_next":
      return copy.nextPick;
  }
}

/** Rounds down, so 100% means done. */
export function percentDone({ done, total }: Progress): number {
  return total === 0 ? 0 : Math.floor((done / total) * 100);
}

export function lastTouched(daysSince: number | null, lang: Lang): string {
  const copy = MISSION_COPY[lang];
  if (daysSince === null) return copy.unknownDate;
  return daysSince <= 0 ? copy.today : copy.daysAgo(daysSince);
}

// ---------------------------------------------------------------------------
// Synthetic data for the public web build and showcase mode.

const demoProject = (
  name: string,
  tier: ProjectCard["tier"],
  next: Next,
  over: Partial<ProjectCard> = {},
): ProjectCard => ({
  name,
  tier,
  phase: null,
  left_off: null,
  progress: null,
  next,
  days_since: 3,
  uncommitted: 0,
  approvals: 0,
  dormant: false,
  ...over,
});

const note = (text: string, source: Source): Note => ({ text, source, at: null });
const task = (text: string, source: Source): Next => ({ kind: "text", text, source });

export const DEMO_MISSION: MissionData = {
  approvals: [
    {
      repo: "example-api",
      child: "rate-limits",
      title: "Add rate limits to the public API",
      commits: 3,
      uncommitted: 0,
      finished: true,
      action_id: "project.example-api.merge.rate-limits",
    },
    {
      repo: "example-web",
      child: "dark-mode",
      title: "Dark mode for the settings page",
      commits: 1,
      uncommitted: 4,
      finished: false,
      action_id: "project.example-web.merge.dark-mode",
    },
  ],
  focus: [
    demoProject("example-api", "p0", { kind: "review", count: 1 }, {
      phase: "Phase 2: public launch",
      left_off: note("Added request logging and an error page", "handoff"),
      progress: { done: 7, total: 12, source: "plan" },
      days_since: 0,
      approvals: 1,
    }),
    demoProject("example-web", "p0", task("Connect the sign-up form to the API", "handoff"), {
      phase: "Beta",
      left_off: note("Finished the pricing page layout", "git"),
      progress: { done: 4, total: 9, source: "board" },
      days_since: 1,
      uncommitted: 4,
    }),
  ],
  vault: [
    demoProject("example-cli", "p1", task("Write the install guide", "readme"), {
      left_off: note("Release 0.3 with shell completion", "git"),
    }),
    demoProject("example-notes", "p1", { kind: "commit", count: 2 }, { uncommitted: 2 }),
    demoProject("example-game", "p2", task("Add a second level", "plan"), {
      days_since: 74,
      dormant: true,
    }),
    demoProject("example-theme", "p2", { kind: "pick_next" }, { days_since: 12 }),
  ],
  courses: [
    {
      id: "example-course-a",
      name: "Example Systems Course",
      provider: "Example School",
      current: note("Chapter 4: Queues", "lessons"),
      progress: { done: 3, total: 10, source: "lessons" },
      next: task("Chapter 5: Retries", "lessons"),
      last_practiced: null,
      days_since: 8,
      active: true,
      needs_nudge: true,
      reviews_due: 2,
    },
    {
      id: "example-course-b",
      name: "Example Testing Course",
      provider: null,
      current: note("Wrote the first integration test", "git"),
      progress: null,
      next: { kind: "pick_next" },
      last_practiced: null,
      days_since: 90,
      active: false,
      needs_nudge: false,
      reviews_due: 0,
    },
  ],
  orca_available: true,
};
