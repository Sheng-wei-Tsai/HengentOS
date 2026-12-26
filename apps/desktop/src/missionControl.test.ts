import assert from "node:assert/strict";
import test from "node:test";
import {
  countByFilter,
  DEMO_MISSION,
  filterVault,
  lastTouched,
  MISSION_COPY,
  nextText,
  percentDone,
  splitCourses,
  splitVault,
  type CourseCard,
  type ProjectCard,
} from "./missionControl.ts";

const project = (name: string, over: Partial<ProjectCard> = {}): ProjectCard => ({
  name,
  tier: "p2",
  phase: null,
  left_off: null,
  progress: null,
  next: { kind: "pick_next" },
  days_since: 1,
  uncommitted: 0,
  approvals: 0,
  dormant: false,
  ...over,
});

const VAULT = [
  project("warm", { tier: "p1" }),
  project("waiting", { approvals: 1 }),
  project("dirty", { uncommitted: 3 }),
  project("old-and-dirty", { uncommitted: 1, dormant: true, days_since: 60 }),
];
const names = (cards: ProjectCard[]) => cards.map((card) => card.name);

test("each filter keeps only the projects it names", () => {
  assert.deepEqual(names(filterVault(VAULT, "all")), names(VAULT));
  assert.deepEqual(names(filterVault(VAULT, "approval")), ["waiting"]);
  assert.deepEqual(names(filterVault(VAULT, "dirty")), ["dirty", "old-and-dirty"]);
  assert.deepEqual(names(filterVault(VAULT, "dormant")), ["old-and-dirty"]);
  assert.deepEqual(countByFilter(VAULT), { all: 4, approval: 1, dirty: 2, dormant: 1 });
});

test("without a filter only P1 is open, and a filter shows every match", () => {
  const all = splitVault(VAULT, "all");
  assert.deepEqual(names(all.open), ["warm"]);
  assert.deepEqual(names(all.collapsed), ["waiting", "dirty", "old-and-dirty"]);
  const dirty = splitVault(VAULT, "dirty");
  assert.deepEqual(names(dirty.open), ["dirty", "old-and-dirty"]);
  assert.deepEqual(dirty.collapsed, []);
});

const course = (id: string, active: boolean): CourseCard => ({
  id,
  name: id,
  provider: null,
  current: null,
  progress: null,
  next: { kind: "pick_next" },
  last_practiced: null,
  days_since: null,
  active,
  needs_nudge: false,
  reviews_due: 0,
});

test("at most two active courses join the focus cards and none is lost", () => {
  const ids = (cards: CourseCard[]) => cards.map((card) => card.id);
  const { focus, track, paused } = splitCourses([
    course("a", true),
    course("b", false),
    course("c", true),
    course("d", true),
  ]);
  assert.deepEqual(ids(focus), ["a", "c"]);
  assert.deepEqual(ids(track), ["a", "c", "d"]);
  assert.deepEqual(ids(paused), ["b"]);
});

test("every project answers what is next, even without a note", () => {
  assert.equal(nextText({ kind: "text", text: "Ship it", source: "handoff" }, "en"), "Ship it");
  assert.equal(nextText({ kind: "review", count: 1 }, "en"), "Review 1 finished branch");
  assert.equal(nextText({ kind: "commit", count: 2 }, "en"), "Commit or drop 2 changed files");
  for (const lang of ["zh", "en"] as const) {
    assert.ok(nextText({ kind: "pick_next" }, lang).length > 0);
  }
});

test("progress is full only when everything is done", () => {
  assert.equal(percentDone({ done: 0, total: 0, source: "plan" }), 0);
  assert.equal(percentDone({ done: 1, total: 3, source: "plan" }), 33);
  assert.equal(percentDone({ done: 999, total: 1000, source: "plan" }), 99);
  assert.equal(percentDone({ done: 3, total: 3, source: "plan" }), 100);
});

test("an unknown date is not shown as today", () => {
  assert.equal(lastTouched(0, "en"), "Today");
  assert.equal(lastTouched(1, "en"), "1 day ago");
  assert.equal(lastTouched(12, "zh"), "12 天前");
  assert.equal(lastTouched(null, "en"), "Date unknown");
});

test("every source and filter has copy in both languages", () => {
  for (const copy of Object.values(MISSION_COPY)) {
    for (const source of ["handoff", "board", "git", "plan", "readme", "lessons"] as const) {
      assert.ok(copy.sources[source]);
    }
    for (const filter of ["all", "approval", "dirty", "dormant"] as const) {
      assert.ok(copy.filters[filter]);
    }
  }
});

test("demo projects are synthetic and stay within the focus limit", () => {
  assert.doesNotMatch(
    JSON.stringify(DEMO_MISSION),
    /\/Users|~\/|sk-|[\w.]+@[a-z]+\.[a-z]{2,}|learnforge|sample-project|sample-tracker|job-search/i,
  );
  assert.ok(DEMO_MISSION.focus.length <= 2);
  const named = [...DEMO_MISSION.focus, ...DEMO_MISSION.vault, ...DEMO_MISSION.courses];
  assert.ok(named.every((item) => item.name.startsWith("Example") || item.name.startsWith("example")));
});
