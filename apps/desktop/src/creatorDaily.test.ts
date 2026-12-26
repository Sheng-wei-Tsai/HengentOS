import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  brisbaneDateOf,
  CREATOR_DAILY_CONTRACT_PATH,
  CREATOR_DAILY_COPY,
  DAILY_FRESHNESS_STATES,
  demoCreatorDaily,
  EVENT_KINDS,
  filterEvents,
  formatBrisbaneStamp,
  formatBrisbaneTime,
  formatObservedCount,
  isSafeHttpUrl,
  isZeroConfirmed,
  LOAD_REASONS,
  MAX_CREATOR_EVENTS,
  partialSourceNames,
  sortEventsNewestFirst,
  SOURCE_STATUSES,
  summarizeEvents,
  unavailableSourceNames,
} from "./creatorDaily.ts";

test("bilingual copy covers every freshness state, load reason, event kind, and source status", () => {
  for (const lang of ["zh", "en"] as const) {
    const copy = CREATOR_DAILY_COPY[lang];
    assert.ok(copy.title.length > 0);
    for (const state of DAILY_FRESHNESS_STATES) {
      assert.ok(copy.freshness[state].length > 0, `${lang}.freshness.${state}`);
    }
    for (const reason of LOAD_REASONS) {
      assert.ok(copy.reasonCopy[reason].length > 0, `${lang}.reasonCopy.${reason}`);
    }
    for (const kind of EVENT_KINDS) {
      assert.ok(copy.kinds[kind].length > 0, `${lang}.kinds.${kind}`);
    }
    for (const status of SOURCE_STATUSES) {
      assert.ok(copy.sourceStatus[status].length > 0, `${lang}.sourceStatus.${status}`);
    }
    assert.match(copy.staleBanner(2, "2026-12-23", "2026-12-25"), /2026-12-23/);
    assert.match(copy.coverageBanner(["Email"], ["GitHub"]), /Email/);
  }
});

test("Brisbane day conversion uses fixed UTC+10 across UTC midnight boundary", () => {
  assert.equal(brisbaneDateOf("2026-12-25T13:59:59Z"), "2026-12-25");
  assert.equal(brisbaneDateOf("2026-12-25T14:00:00Z"), "2026-12-26");
  assert.equal(formatBrisbaneTime("2026-12-25T04:15:00Z"), "14:15 AEST");
  assert.equal(formatBrisbaneStamp("2026-12-25T14:05:00Z"), "2026-12-26 00:05 AEST");
  assert.equal(formatBrisbaneTime("2026-12-25T09:05:00+1000"), "09:05 AEST");
  assert.equal(brisbaneDateOf("not-a-date"), null);
  assert.equal(formatBrisbaneTime("not-a-date"), "—");
});

test("interviews are counted separately from LinkedIn connection requests and incoming invitations", () => {
  const current = demoCreatorDaily("current");
  const summary = summarizeEvents(current.events);
  assert.equal(summary.total, 6);
  // Strictly `interview` (interview signals, verify with original source) only — NOT LinkedIn invites/requests.
  assert.equal(summary.interviews, 1);
  assert.match(CREATOR_DAILY_COPY.zh.kpiInterviews, /面試線索/);
  assert.match(CREATOR_DAILY_COPY.en.kpiInterviews, /Interview signals/i);
  assert.match(CREATOR_DAILY_COPY.zh.kinds.interview, /面試線索/);
  assert.match(CREATOR_DAILY_COPY.en.kinds.interview, /Interview signal/i);
  assert.doesNotMatch(CREATOR_DAILY_COPY.zh.kinds.invitation_received, /面試/);
  assert.doesNotMatch(CREATOR_DAILY_COPY.en.kinds.invitation_received, /interview/i);
  assert.equal(summary.postsAndGithub, 2);
  // Networking bucket holds connection_request + invitation_received + connection (3).
  assert.equal(summary.networkActivity, 3);
  for (const kind of EVENT_KINDS) {
    assert.equal(summary.byKind[kind], 1, kind);
    assert.equal(filterEvents(current.events, kind).length, 1, kind);
  }
  const ordered = sortEventsNewestFirst([...current.events].reverse());
  assert.equal(ordered[0].id, "syn-1");
  assert.equal(ordered[ordered.length - 1].id, "syn-6");
});

test("unavailable or partial sources never imply a confirmed zero", () => {
  const current = demoCreatorDaily("current");
  assert.deepEqual(unavailableSourceNames(current.sources), ["Email Triage"]);
  assert.deepEqual(partialSourceNames(current.sources), ["GitHub"]);
  assert.equal(isZeroConfirmed(current), false);
  assert.equal(formatObservedCount(0, false), "0?");
  assert.equal(formatObservedCount(3, false), "3");

  const allCurrent = {
    ...current,
    zero_confirmed: true,
    events: [],
    sources: [
      { name: "LinkedIn", status: "current" as const, detail: "ok" },
      { name: "GitHub", status: "current" as const, detail: "ok" },
    ],
  };
  assert.equal(isZeroConfirmed(allCurrent), true);
  assert.equal(formatObservedCount(0, true), "0");

  const stale = demoCreatorDaily("stale");
  assert.equal(isZeroConfirmed({ ...stale, zero_confirmed: true }), false);
});

test("stale and unknown synthetic states remain strictly distinct", () => {
  const stale = demoCreatorDaily("stale");
  const unknown = demoCreatorDaily("unknown");
  assert.equal(stale.freshness, "stale");
  assert.equal(stale.reason, "stale_date");
  assert.equal(stale.stale_days, 2);
  assert.ok(stale.events.length > 0);

  assert.equal(unknown.freshness, "unknown");
  assert.equal(unknown.reason, "sources_incomplete");
  assert.equal(unknown.stale_days, null);
  assert.equal(unknown.events.length, 0);
});

test("safe URL check allows only clean http/https URLs without userinfo", () => {
  assert.equal(isSafeHttpUrl("https://example.com/posts/1"), true);
  assert.equal(isSafeHttpUrl("http://example.com/item"), true);
  assert.equal(isSafeHttpUrl(""), false);
  assert.equal(isSafeHttpUrl("javascript:alert(1)"), false);
  assert.equal(isSafeHttpUrl("file:///etc/passwd"), false);
  assert.equal(isSafeHttpUrl("https://user:pass@example.com/"), false);
  assert.equal(isSafeHttpUrl("https://"), false);
});

test("component enforces explicit opt-in, scrollable list up to 200 events, no settings writes, no network, and no personal data", () => {
  assert.equal(MAX_CREATOR_EVENTS, 200);
  assert.equal(
    CREATOR_DAILY_CONTRACT_PATH,
    "~/Library/Application Support/HengentOS/CreatorDaily/today.json",
  );
  const component = readFileSync(new URL("./components/CreatorDaily.tsx", import.meta.url), "utf8");
  const css = readFileSync(new URL("./creator-daily.css", import.meta.url), "utf8");
  assert.doesNotMatch(component, /localStorage|sessionStorage|fetch\(|XMLHttpRequest|window\.open/);
  assert.match(component, /useState\(false\)/);
  assert.match(component, /optIn:\s*true/);
  assert.match(component, /cd-events-scroll/);
  assert.match(css, /\.cd-events-scroll[\s\S]*overflow-y:\s*auto/);
  const fixtureText = JSON.stringify([
    demoCreatorDaily("current"),
    demoCreatorDaily("stale"),
    demoCreatorDaily("unknown"),
  ]);
  assert.doesNotMatch(fixtureText, /@gmail\.com|@outlook\.com|linkedin\.com\/in\/|\/Users\//);
});
