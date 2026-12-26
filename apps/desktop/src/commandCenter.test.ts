import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  actionDetail,
  actionGroup,
  actionTitle,
  blankDraftRow,
  budgetSummaryMode,
  canApprove,
  canReloadEditor,
  COPY,
  DEMO_ATTRIBUTION,
  DEMO_AGENTS,
  DEMO_CACHES,
  DEMO_CENTER,
  DEMO_EDITOR,
  DEMO_SERVICES,
  DEMO_SYNC,
  DEMO_UPDATES,
  demoPreview,
  draftsToPayload,
  editorErrorMessage,
  editorRowError,
  errorCode,
  folderText,
  formatAge,
  formatBytes,
  formatMetric,
  formatUntil,
  formatWindow,
  frequencyOptions,
  hasCost,
  historyPoints,
  needsTick,
  offlineText,
  parseBudgetLimit,
  parseEditorError,
  parseMoneyInput,
  repoText,
  rowsToDrafts,
  statusOptions,
  suggestActions,
  syncState,
  updateDraftRow,
  validateEditorSave,
  visibleSlices,
  type ActionPreview,
  type CommandCenterData,
  type FolderSync,
  type RepoSync,
  type Slice,
} from "./commandCenter.ts";

function slice(label: string, tokens: number, cost: number | null, kind: Slice["kind"] = "named"): Slice {
  return {
    kind,
    label,
    tokens,
    token_share_pct: tokens / 10,
    cost_usd: cost,
    cost_share_pct: cost === null ? null : cost * 10,
  };
}

const SLICES = [
  slice("a", 500, 1),
  slice("b", 300, 4),
  slice("c", 100, 2),
  slice("d", 50, null),
  slice("", 50, 3, "unattributed"),
];

test("slices are ranked by the chosen measure with unattributed last", () => {
  const order = (by: "cost" | "tokens") => visibleSlices(SLICES, by, 9).map((s) => s.label);
  assert.deepEqual(order("tokens"), ["a", "b", "c", "d", ""]);
  assert.deepEqual(order("cost"), ["b", "c", "a", "d", ""]);
});

test("slices beyond the limit fold into one without losing any use", () => {
  const rows = visibleSlices(SLICES, "tokens", 2);
  assert.deepEqual(
    rows.map((s) => s.kind),
    ["named", "named", "other", "unattributed"],
  );
  assert.equal(rows[2].tokens, 150);
  assert.equal(rows[2].cost_usd, 2);
  assert.equal(rows[2].label, "2");
  const total = (list: Slice[]) => list.reduce((sum, s) => sum + s.tokens, 0);
  assert.equal(total(rows), total(SLICES));
});

test("one extra slice is shown rather than folded", () => {
  assert.deepEqual(
    visibleSlices(SLICES, "tokens", 3).map((s) => s.kind),
    ["named", "named", "named", "named", "unattributed"],
  );
});

test("cost view is offered only when something has a price", () => {
  assert.equal(hasCost(SLICES), true);
  assert.equal(hasCost([slice("a", 1, null)]), false);
});

test("age reads naturally in both languages", () => {
  const now = 1_800_000_000;
  assert.equal(formatAge(now - 20, now, "en"), "just now");
  assert.equal(formatAge(now - 5 * 60, now, "en"), "5 min ago");
  assert.equal(formatAge(now - 3 * 3600, now, "zh"), "3 小時前");
  assert.equal(formatAge(now - 50 * 3600, now, "en"), "2 days ago");
  assert.equal(formatAge(now + 9999, now, "en"), "clock mismatch");
});

test("quota windows and resets are short and never negative", () => {
  assert.equal(formatWindow(0, "en"), "Unknown");
  assert.equal(formatWindow(0, "zh"), "未知");
  assert.equal(formatWindow(300, "en"), "5 h");
  assert.equal(formatWindow(10_080, "en"), "7 days");
  assert.equal(formatWindow(10_080, "zh"), "7 天");
  assert.equal(formatUntil(1000 + 90 * 60, 1000, "en"), "in 2 h");
  assert.equal(formatUntil(1000 + 3 * 86_400, 1000, "en"), "in 3 days");
  assert.equal(formatUntil(900, 1000, "en"), "now");
});

test("metrics carry their unit", () => {
  assert.equal(formatMetric({ key: "x", value: 61.4, unit: "percent" }, 0, "en"), "61%");
  assert.equal(formatMetric({ key: "x", value: 1234.5, unit: "aud" }, 0, "en"), "A$1,235");
  assert.equal(formatMetric({ key: "x", value: 120.4, unit: "gigabytes" }, 0, "en"), "120 GB");
  assert.equal(formatMetric({ key: "x", value: 6, unit: "days" }, 0, "zh"), "6 天");
});

const PREVIEW: ActionPreview = {
  action_id: "workstation.upgrade",
  effect: "changes_software",
  command: "uv run mac-sentinel upgrade",
  is_dry_run: true,
  plan: ["command: brew upgrade jq"],
  truncated: false,
  notes: [],
  undo: { kind: "reinstall_older", command: null },
  blocked: null,
  approval: { token: "synthetic", expires_at: 100 },
};

test("approval needs something to do and an unexpired preview", () => {
  assert.equal(canApprove(PREVIEW, false, 100), true);
  assert.equal(canApprove(PREVIEW, false, 101), false);
  assert.equal(canApprove({ ...PREVIEW, approval: null }, false, 50), false);
  assert.equal(canApprove({ ...PREVIEW, blocked: "conflicts" }, false, 50), false);
});

test("only an action that can't be undone needs a tick as well", () => {
  const permanent: ActionPreview = { ...PREVIEW, undo: { kind: "permanent", command: null } };
  assert.equal(needsTick(PREVIEW), false);
  assert.equal(needsTick(permanent), true);
  assert.equal(canApprove(permanent, false, 50), false);
  assert.equal(canApprove(permanent, true, 50), true);
});

const metric = (key: string, value: number) => ({ key, value, unit: "count" as const });

function center(security: [string, number][], mac: [string, number][], over = {}): CommandCenterData {
  const card = DEMO_CENTER.cards[0];
  const list = (rows: [string, number][]) => rows.map(([key, value]) => metric(key, value));
  return {
    ...DEMO_CENTER,
    cards: [
      { ...card, module: "security", freshness: "live", metrics: list(security), ...over },
      { ...card, module: "workstation", freshness: "live", metrics: list(mac) },
    ],
  };
}

test("the queue suggests only what the data calls for, grouped", () => {
  assert.deepEqual(suggestActions(center([["patchable", 0]], [["outdated_packages", 0]]), []), []);
  const busy = center([["patchable", 2]], [["outdated_packages", 7]]);
  assert.deepEqual(suggestActions(busy, DEMO_CACHES), [
    { group: "security", ids: ["security.patch"] },
    { group: "updates", ids: ["workstation.upgrade"] },
    { group: "cleanup", ids: ["workstation.uv_cache_prune"] },
  ]);
});

test("an old or missing scan suggests a new scan, not a patch", () => {
  const old = center([["patchable", 2]], [], { freshness: "stale" });
  assert.deepEqual(suggestActions(old, []), [{ group: "security", ids: ["security.rescan"] }]);
  const none = center([], [], { freshness: "offline", error: "missing" });
  assert.deepEqual(suggestActions(none, []), [{ group: "security", ids: ["security.rescan"] }]);
});

test("an action whose tool is missing is never suggested", () => {
  const busy = center([["patchable", 2]], [["outdated_packages", 7]]);
  const actions = busy.actions.map((action) => ({ ...action, available: false }));
  assert.deepEqual(suggestActions({ ...busy, actions }, DEMO_CACHES), []);
});

test("every listed action belongs to one group and has copy", () => {
  for (const action of DEMO_CENTER.actions) assert.ok(actionGroup(action), action.id);
  assert.equal(actionGroup({ id: "security.patch", effect: "changes_software" }), "security");
  assert.equal(actionGroup({ id: "workstation.trash_empty", effect: "deletes_files" }), "cleanup");
  assert.equal(actionGroup({ id: "sync.example.push", effect: "sends_to_remote" }), "updates");
});

test("service actions are named from their id", () => {
  assert.equal(actionTitle("workstation.service.postgresql@17.run", "en"), "Start postgresql@17");
  assert.equal(actionTitle("workstation.service.mysql.stop", "zh"), "停止 mysql");
  assert.equal(actionTitle("sync.dotfiles.check", "en"), "Check dotfiles for updates");
  assert.equal(actionTitle("sync.neo.nvim.push", "en"), "Back up neo.nvim to GitHub");
  assert.equal(
    actionTitle("project.example.nvim.merge.fix-a", "en"),
    "Merge fix-a into example.nvim",
  );
  assert.equal(actionTitle("workstation.agent.com.synthetic.on.off", "en"), "Turn off com.synthetic.on");
  assert.equal(actionTitle("workstation.agent.com.synthetic.a.on", "zh"), "開啟 com.synthetic.a");
  assert.equal(actionTitle("security.rescan", "en"), COPY.en.actions["security.rescan"].title);
});

const REPO: RepoSync = {
  name: "dotfiles",
  light: "in_sync",
  uncommitted: 0,
  unpushed: 0,
  behind: 0,
  checked_at: 1000,
};

test("a repo says what is outstanding, and never calls an unchecked one in sync", () => {
  const now = 1000 + 7200;
  assert.equal(repoText(REPO, now, "en"), "In sync · checked 2 h ago");
  assert.equal(
    repoText({ ...REPO, light: "drift", uncommitted: 2, unpushed: 1, behind: 3 }, now, "en"),
    "2 uncommitted files · 1 unpushed commit · 3 updates to pull · checked 2 h ago",
  );
  const never = { ...REPO, light: "unknown", unpushed: null, behind: null } as const;
  assert.equal(repoText(never, now, "en"), "Never compared with GitHub");
  assert.equal(
    repoText({ ...never, uncommitted: 4 }, now, "en"),
    "4 uncommitted files · Never compared with GitHub",
  );
  assert.equal(repoText({ ...never, uncommitted: null }, now, "en"), COPY.en.errors.unreadable);
});

const FOLDER: FolderSync = {
  id: "career_icloud",
  light: "up_to_date",
  last_sync: 1000,
  changed_at: 500,
};

test("a folder only claims a sync time that is known", () => {
  assert.equal(folderText(FOLDER, 1000 + 7200, "en"), "Up to date · last sync 2 h ago");
  assert.equal(
    folderText({ ...FOLDER, id: "google_drive", light: "running", last_sync: null }, 0, "en"),
    "Running. It doesn't report a sync time",
  );
});

test("a light is green only when the data is known to be safe elsewhere", () => {
  assert.deepEqual(
    (["in_sync", "up_to_date", "drift", "waiting", "not_running", "not_in_cloud"] as const).map(syncState),
    ["ok", "ok", "attention", "attention", "attention", "attention"],
  );
  assert.deepEqual((["running", "unknown", "missing"] as const).map(syncState), [
    "unknown",
    "unknown",
    "unknown",
  ]);
});

test("sizes use the units Finder shows", () => {
  assert.equal(formatBytes(1_540_000_000), "1.5 GB");
  assert.equal(formatBytes(12_000_000), "12 MB");
  assert.equal(formatBytes(0), "0 MB");
});

test("backend error codes have copy and anything else is generic", () => {
  assert.equal(errorCode("plan_changed"), "plan_changed");
  assert.equal(errorCode("toString"), "unknown");
  assert.equal(errorCode(new Error("/Users/fakeuser/secret")), "unknown");
});

test("an offline module says how to set it up only when its source is missing", () => {
  const { offlineHint, errors } = COPY.en;
  assert.equal(offlineText("career", "missing", "en"), offlineHint.career);
  assert.equal(offlineText("mailroom", "planned", "en"), offlineHint.mailroom);
  assert.equal(offlineText("career", "timed_out", "en"), errors.timed_out);
  assert.equal(offlineText("career", "unreadable", "en"), errors.unreadable);
});

test("every shown action, task and metric has copy in both languages", () => {
  for (const copy of [COPY.zh, COPY.en]) {
    for (const item of DEMO_CENTER.today) assert.ok(copy.today[item.kind]);
    for (const card of DEMO_CENTER.cards) {
      assert.ok(copy.modules[card.module]);
      for (const metric of card.metrics) assert.ok(copy.metrics[metric.key], metric.key);
    }
    for (const cache of DEMO_CACHES) {
      assert.ok(copy.caches[cache.id]);
      assert.ok(copy.actions[cache.action_id], cache.action_id);
    }
  }
});

test("the backend's enums all have copy in both languages", () => {
  const source = (file: string) =>
    readFileSync(new URL(`../../../crates/control/src/${file}.rs`, import.meta.url), "utf8");
  const variants = (file: string, name: string) => {
    const [, body] = new RegExp(`pub enum ${name} \\{\\n([^}]*)\\n\\}`).exec(source(file)) ?? [];
    assert.ok(body, name);
    return [...body.matchAll(/^ {4}([A-Z]\w*),$/gm)].map(([, word]) =>
      word.replace(/(?<!^)[A-Z]/g, "_$&").toLowerCase(),
    );
  };
  for (const copy of [COPY.zh, COPY.en]) {
    const expected: [string, string, Record<string, unknown>][] = [
      ["actions", "ActionError", copy.errors],
      ["actions", "AuditEvent", copy.events],
      ["open", "OpenError", copy.errors],
      ["plan", "Blocked", copy.blocked],
      ["plan", "UndoKind", copy.undo],
      ["catalog", "Effect", copy.effects],
      ["sync", "FolderLight", copy.folderLights],
      ["today", "TodayKind", copy.today],
      ["updates", "UpdateState", copy.updateStates],
      ["subscriptions", "RowField", copy.rowFields],
    ];
    for (const [file, name, words] of expected) {
      const found = variants(file, name);
      assert.ok(found.length > 1, name);
      for (const word of found) assert.ok(words[word], `${name}.${word}`);
    }
  }
});

test("merging says that tests come first", () => {
  assert.match(actionDetail("project.example.merge.a", "en"), /tests first/i);
  assert.equal(actionTitle("updates.tool.codex", "zh"), "更新 codex");
  assert.equal(
    actionDetail("workstation.upgrade", "en"),
    COPY.en.actions["workstation.upgrade"].detail,
  );
});

test("a demo approval is marked as one", () => {
  assert.equal(demoPreview("workstation.trash_empty").undo.kind, "permanent");
  assert.equal(demoPreview("security.patch").approval?.token, "demo");
});

test("demo data is synthetic", () => {
  const text = JSON.stringify([
    DEMO_CENTER,
    DEMO_ATTRIBUTION,
    DEMO_SERVICES,
    DEMO_SYNC,
    DEMO_CACHES,
    DEMO_AGENTS,
    DEMO_UPDATES,
    DEMO_EDITOR,
  ]);
  assert.doesNotMatch(text, /\/Users|~\/|sk-|[\w.]+@[a-z]+\.[a-z]{2,}/i);
});

test("history chart points stay inside the box and a table can repeat them", () => {
  const points = historyPoints(DEMO_CENTER.history.months, 240, 64);
  assert.equal(points.split(" ").length, 3);
  for (const pair of points.split(" ")) {
    const [x, y] = pair.split(",").map(Number);
    assert.ok(x >= 0 && x <= 240);
    assert.ok(y >= 0 && y <= 64);
  }
  assert.equal(historyPoints([], 240, 64), "");
});

test("every new spend state has copy in both languages", () => {
  for (const copy of [COPY.zh, COPY.en]) {
    assert.ok(copy.editorDraft);
    assert.ok(copy.editorReplacesLedger);
    assert.ok(copy.editorConfirmReplaceLedger);
    assert.ok(copy.editorConfirmReplaceRequired);
    assert.ok(copy.editorEmptyInitial);
    assert.ok(copy.editorUnreadable);
    assert.ok(copy.editorChanged);
    assert.ok(copy.editorReload);
    assert.ok(copy.editorReloadNote);
    assert.ok(copy.editorFieldInvalid(copy.rowFields.price));
    assert.ok(copy.unknownOption("biweekly"));
    assert.ok(copy.unknownOption(""));
    assert.ok(copy.invalidDateRaw("soon"));
    assert.ok(copy.historyStarted);
    assert.ok(copy.budgetClose);
    assert.ok(copy.budgetOver);
    assert.ok(copy.budgetNeedsList("AUD 200.00"));
    assert.ok(copy.budgetInvalid);
    assert.ok(copy.budgetAtLeast("A$1.00"));
    assert.ok(copy.today.budget_alert(80, null));
    assert.ok(copy.today.budget_alert(101, null));
    for (const frequency of ["daily", "weekly", "fortnightly", "monthly", "quarterly", "yearly"] as const) {
      assert.ok(copy.frequencies[frequency]);
    }
    for (const status of ["active", "paused", "cancelled"] as const) {
      assert.ok(copy.statuses[status]);
    }
  }
});

test("decimal prices stay as typed in draft state and parse on save", () => {
  let rows = [blankDraftRow("new-0")];
  for (const typed of ["9", "9.", "9.9", "9.99"]) {
    rows = updateDraftRow(rows, 0, { priceText: typed });
    assert.equal(rows[0].priceText, typed);
  }
  const payload = draftsToPayload(rows);
  assert.equal(payload.ok, true);
  if (payload.ok) assert.equal(payload.rows[0].price, 9.99);

  rows = updateDraftRow(rows, 0, { priceText: "0." });
  assert.equal(rows[0].priceText, "0.");
  rows = updateDraftRow(rows, 0, { priceText: "0.5" });
  assert.equal(rows[0].priceText, "0.5");
  const half = draftsToPayload(rows);
  assert.equal(half.ok, true);
  if (half.ok) assert.equal(half.rows[0].price, 0.5);

  rows = updateDraftRow(rows, 0, { priceText: "abc" });
  const bad = draftsToPayload(rows);
  assert.equal(bad.ok, false);
  if (!bad.ok) assert.deepEqual(bad.error, { code: "invalid", row: 0, field: "price" });
});

test("blank budget limit is rejected instead of saving A$0", () => {
  assert.equal(parseBudgetLimit(""), null);
  assert.equal(parseBudgetLimit("   "), null);
  assert.equal(parseBudgetLimit("-10"), null);
  assert.equal(parseBudgetLimit("abc"), null);
  assert.equal(parseBudgetLimit("0"), 0);
  assert.equal(parseBudgetLimit("160.5"), 160.5);
  assert.equal(parseMoneyInput("9.99"), 9.99);
});

test("changed and unreadable errors offer reload while other errors do not", () => {
  assert.equal(canReloadEditor("changed"), true);
  assert.equal(canReloadEditor("unreadable"), true);
  assert.equal(canReloadEditor("invalid"), false);
  assert.equal(canReloadEditor(null), false);
});

test("status select preserves cancelled rows and unknown frequencies stay unknown", () => {
  const drafts = rowsToDrafts([
    {
      id: 42,
      disk_index: 0,
      name: "Old",
      price: 10,
      currency: "AUD",
      frequency: "biweekly",
      renewalDate: "2026-12-21",
      status: "cancelled",
      note: "keep",
    },
  ]);
  assert.equal(drafts[0].id, 42);
  assert.equal(drafts[0].status, "cancelled");
  assert.equal(drafts[0].frequency, "biweekly");

  const freqOpts = frequencyOptions(drafts[0].frequency, COPY.en);
  assert.equal(freqOpts[0].value, "biweekly");
  assert.match(freqOpts[0].label, /Unknown/);

  const statusOpts = statusOptions(drafts[0].status, COPY.en);
  assert.deepEqual(
    statusOpts.map((o) => o.value),
    ["active", "paused", "cancelled"],
  );
  const payload = draftsToPayload(drafts);
  assert.equal(payload.ok, true);
  if (payload.ok) {
    assert.equal(payload.rows[0].id, 42);
    assert.equal(payload.rows[0].status, "cancelled");
    assert.equal(payload.rows[0].note, "keep");
  }
});

test("structured backend validation errors pinpoint row and field without leaking raw text", () => {
  const parsed = parseEditorError({ code: "invalid", row: 1, field: "renewal_date" });
  assert.deepEqual(parsed, { code: "invalid", row: 1, field: "renewal_date" });
  assert.equal(editorRowError(parsed, 0, COPY.en), null);
  assert.deepEqual(editorRowError(parsed, 1, COPY.en), {
    field: "renewal_date",
    message: COPY.en.editorFieldInvalid(COPY.en.rowFields.renewal_date),
  });
  assert.deepEqual(parseEditorError({ code: "/Users/fakeuser/secret" }), { code: "unknown" });
  assert.equal(editorErrorMessage({ code: "changed" }, COPY.en), COPY.en.editorChanged);
});

test("first save blocks empty lists and unconfirmed ledger replacement", () => {
  const draftView = { fingerprint: "missing", is_draft: true, replaces_ledger: true, rows: [] };
  assert.deepEqual(validateEditorSave(draftView, [], false), { code: "empty_initial_list" });
  assert.deepEqual(validateEditorSave(draftView, [blankDraftRow("new-0")], false), {
    code: "confirm_replace_ledger",
  });
  assert.equal(validateEditorSave(draftView, [blankDraftRow("new-0")], true), null);

  const existingView = { fingerprint: "abc", is_draft: false, replaces_ledger: false, rows: [] };
  assert.equal(validateEditorSave(existingView, [], false), null);
});

test("saved budget limit stays visible when subscriptions.json is absent", () => {
  assert.equal(budgetSummaryMode({ limit_aud: null, assessment: null }), "none");
  assert.equal(budgetSummaryMode({ limit_aud: 200, assessment: null }), "needs_list");
  assert.equal(budgetSummaryMode(DEMO_CENTER.budget), "assessed");
});

test("demo provider names are consistent across quotas, recommendations and usage", () => {
  const providers = ["Codex", "Claude", "Antigravity"];
  assert.deepEqual(DEMO_CENTER.quotas.map(row => row.agent), providers);
  assert.deepEqual(DEMO_ATTRIBUTION.by_agent.map(row => row.label), providers);
  assert.equal(DEMO_CENTER.best_agent?.agent, "Antigravity");
  assert.equal(DEMO_CENTER.today.find(row => row.kind === "quota_exhausted")?.focus, "Codex");
  assert.deepEqual(DEMO_UPDATES.tools.filter(row => row.kind === "agent").map(row => row.name), providers.slice(0, 2));
});
