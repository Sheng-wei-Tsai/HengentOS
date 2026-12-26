import test from "node:test";
import assert from "node:assert/strict";
import { demoSnapshot, distribution, formatValue, processList } from "./resources.ts";

const rows = demoSnapshot.processes;
test("energy groups related processes and preserves the long tail", () => {
  const { total, slices, first } = distribution(rows, "energy_mw");
  assert.equal(slices.length, 4);
  assert.equal(slices[0].work, "Atlas");
  assert.equal(slices[0].share, .416);
  assert.equal(slices[0].value, 4160);
  assert.equal(slices[3].work, "");
  assert.equal(slices[3].value, 2030);
  assert.equal(total, 10000);
  assert.ok(Math.abs(slices.reduce((s, v) => s + v.share, 0) - 1) < 1e-12);
  assert.equal(processList(rows, "energy_mw", { work: "" }, "").length, 4);
  assert.equal(processList(rows, "energy_mw", { others: [...first] }, "").length, 0);
});
test("unavailable, zero and malformed GPU measurements never invent shares", () => {
  const sample = [null, 0, NaN].map(gpu_ms => ({ ...rows[0], gpu_ms }));
  const d = distribution(sample, "gpu_ms");
  assert.equal(d.measured, 1);
  assert.deepEqual(d.slices, []);
  assert.equal(distribution([], "gpu_ms").measured, 0);
  assert.equal(formatValue(null, "gpu_ms", 12), "—");
});
test("CPU labels use machine capacity and shares use measured work", () => {
  assert.equal(formatValue(300, "cpu", 12), "25.0%");
  assert.equal(distribution(rows.slice(0, 2), "cpu").slices[0].share, 1);
});
test("drilling down filters by exact work, name or PID without mutating samples", () => {
  assert.equal(processList(rows, "gpu_ms", null, "")[0].project, "Canvas-Web");
  assert.equal(processList(rows, "memory", {work: "Atlas"}, "NODE")[0].pid, 2531);
  assert.equal(processList(rows, "cpu", null, "2534").length, 1);
  assert.equal(rows[0].pid, 2530);
  assert.ok(rows.every(p => !p.can_stop));
});

test("the same browser can belong to different projects, no double counting", () => {
  const chart = distribution(rows, "gpu_ms");
  assert.equal(chart.slices[0].work, "Canvas-Web");
  assert.equal(chart.slices[0].value, 478);
  assert.equal(chart.slices[1].work, "Atlas");
  assert.equal(chart.slices[1].value, 391);
  assert.equal(processList(rows, "gpu_ms", {work: "Atlas"}, "").length, 2);
  assert.equal(processList(rows, "gpu_ms", {work: "Atlas / api-tests"}, "", "work").length, 1);
  const unknown = distribution(rows.slice(4), "memory");
  assert.equal(unknown.slices[0].work, "");
  assert.equal(unknown.slices[0].share, 1);
});
test("tail projects stay separate from unassigned processes", () => {
  const many = rows.map((p, i) => ({ ...p, project: i ? String(i) : null }));
  const {slices, first} = distribution(many, "cpu");
  assert.equal(slices.length, 7);
  assert.equal(slices[5].work, null);
  assert.equal(slices[6].work, "");
  assert.equal(processList(many, "cpu", {others: [...first]}, "").length, 2);
  assert.ok(Math.abs(slices.reduce((sum, slice) => sum + slice.share, 0) - 1) < 1e-12);
});
