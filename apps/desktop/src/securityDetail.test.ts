import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { actionTitle, DEMO_CENTER } from "./commandCenter.ts";
import {
  DEMO_SECURITY,
  groupByLevel,
  LEVELS,
  levelCount,
  SECURITY_COPY,
  summary,
  type FindingView,
} from "./securityDetail.ts";

const finding = (title: string, over: Partial<FindingView> = {}): FindingView => ({
  level: "medium",
  kind: "other",
  title,
  detail: null,
  remediation: null,
  fix: null,
  from_deep_scan: false,
  ...over,
});

test("every finding level, kind and settings page has copy in both languages", () => {
  const source = readFileSync(
    new URL("../../../crates/control/src/security_detail.rs", import.meta.url),
    "utf8",
  );
  const variants = (name: string) => {
    const [, body] = new RegExp(`pub enum ${name} \\{\\n([^}]*)\\n\\}`).exec(source) ?? [];
    assert.ok(body, name);
    return [...body.matchAll(/^ {4}([A-Z]\w*),$/gm)].map(([, word]) =>
      word.replace(/(?<!^)[A-Z]/g, "_$&").toLowerCase(),
    );
  };
  assert.deepEqual(variants("FindingLevel"), [...LEVELS]);
  for (const copy of [SECURITY_COPY.zh, SECURITY_COPY.en]) {
    for (const [name, words] of [
      ["FindingLevel", copy.levels],
      ["FindingKind", copy.kinds],
      ["SettingsPane", copy.panes],
    ] as const) {
      const found = variants(name);
      assert.ok(found.length > 1, name);
      for (const word of found) assert.ok((words as Record<string, string>)[word], `${name}.${word}`);
    }
  }
});

test("findings are grouped worst first, keeping their order and dropping empty levels", () => {
  const groups = groupByLevel([
    finding("a", { level: "low" }),
    finding("b", { level: "critical" }),
    finding("c", { level: "low" }),
  ]);
  assert.deepEqual(
    groups.map(({ level, findings }) => [level, findings.map((f) => f.title)]),
    [
      ["critical", ["b"]],
      ["low", ["a", "c"]],
    ],
  );
  assert.deepEqual(groupByLevel([]), []);
});

test("the summary counts every finding, shown or not", () => {
  const counts = { critical: 1, high: 92, medium: 3, low: 0, info: 0 };
  const detail = { ...DEMO_SECURITY, counts, hidden: 0 };
  assert.equal(summary(detail, "en"), "1 critical, 92 high, 96 in total.");
  assert.equal(
    summary({ ...detail, hidden: 82 }, "en"),
    "1 critical, 92 high, 96 in total. 82 more not shown.",
  );
  const none = { critical: 0, high: 0, medium: 0, low: 0, info: 0 };
  assert.equal(summary({ ...detail, findings: [], counts: none }, "en"), SECURITY_COPY.en.empty);
});

test("a level heading says when some of it is not shown", () => {
  const counts = { critical: 1, high: 92, medium: 3, low: 0, info: 0 };
  assert.equal(levelCount("high", 10, counts, "en"), "10 of 92");
  assert.equal(levelCount("critical", 1, counts, "en"), "1");
  assert.equal(levelCount("high", 10, counts, "zh"), "92 項中的 10 項");
});

test("a package upgrade has a readable title", () => {
  assert.equal(actionTitle("security.package.openssl@3.upgrade", "en"), "Upgrade openssl@3");
  assert.equal(actionTitle("security.package.jq.upgrade", "zh"), "升級 jq");
});

test("demo findings are synthetic and their fixes are real kinds of fix", () => {
  const text = JSON.stringify(DEMO_SECURITY);
  for (const leak of ["/Users/", "@example", "sk-", "Library/"]) {
    assert.ok(!text.includes(leak), leak);
  }
  assert.ok(DEMO_SECURITY.findings.length >= 4);
  for (const { fix } of DEMO_SECURITY.findings) {
    if (fix?.kind === "action") {
      assert.match(fix.action_id, /^security\.(patch|package\.[\w@+.-]+\.upgrade)$/);
    }
  }
  assert.ok(DEMO_SECURITY.findings.some((f) => f.fix?.kind === "settings"));
});

test("the demo drawer agrees with the demo security card", () => {
  const card = DEMO_CENTER.cards.find((c) => c.module === "security");
  const metric = (key: string) => card?.metrics.find((m) => m.key === key)?.value;
  const count = (level: string) => DEMO_SECURITY.findings.filter((f) => f.level === level).length;
  assert.equal(DEMO_SECURITY.score, metric("score"));
  assert.equal(count("critical"), metric("critical"));
  assert.equal(count("high"), metric("high"));
  assert.equal(DEMO_SECURITY.deep_scan_at, metric("deep_scan_at"));
  assert.equal(DEMO_SECURITY.scanned_at, card?.updated_at);
  for (const level of LEVELS) assert.equal(DEMO_SECURITY.counts[level], count(level), level);
});
