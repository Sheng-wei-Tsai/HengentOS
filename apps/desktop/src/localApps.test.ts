import { test } from "node:test";
import assert from "node:assert/strict";
import { analyze, example, classify } from "./localApps.ts";
const now = 1800000000,
  day = 86400;
const [, , browser, old, recent] = example(now).apps;
test("missing and invalid dates cannot imply stale use", () => {
  for (const last of [null, 0, now + day]) {
    const [row] = analyze([{ ...old, last, uses: 0 }, recent], now);
    assert.equal(row.days, null);
    assert.equal(row.stale, false);
    assert.equal(row.review, false);
  }
});
test("requires 90 days idle plus a recent, different equivalent", () => {
  const first = { ...old, last: now - 90 * day };
  const second = { ...recent, last: now - 30 * day };
  assert.equal(analyze([first, second], now)[0].review, true);
  assert.equal(
    analyze([{ ...first, last: first.last + 1 }, second], now)[0].review,
    false,
  );
  for (const other of [
    browser,
    { ...second, id: old.id },
    { ...second, last: now - 31 * day },
  ]) {
    assert.equal(analyze([first, other], now)[0].review, false);
  }
});
test("running, system and dependency bundles are protected", () => {
  for (const row of [
    { ...old, running: true },
    { ...old, protected: true },
    { ...old, location: "system" as const },
  ]) {
    const [result] = analyze([row, recent], now);
    assert.equal(result.locked, true);
    assert.equal(result.review, false);
  }
});
test("browser comparison and unknown software never trigger removal", () => {
  const rows = analyze(example(now).apps, now);
  assert.equal(rows[2].keep?.name, "Atlas Browser");
  assert.equal(rows[2].review, false);
  assert.equal(rows.filter((a) => a.review).length, 1);
  assert.equal(
    analyze([{ ...old, id: "unknown" }, recent], now)[0].review,
    false,
  );
  assert.equal(
    classify({ ...old, id: "test", name: "VPN Client" }),
    "security",
  );
});
