import assert from "node:assert/strict";
import test from "node:test";
import { canReadHeavy, HEAVY_EVERY, LIGHT_EVERY, refreshDue } from "./refresh.ts";

const at = (now: number, isPaused = false) =>
  refreshDue({ lightAt: 1000, heavyAt: 1000, now, isPaused });

test("light sources are read again sooner than heavy ones", () => {
  assert.deepEqual(at(1000 + LIGHT_EVERY - 1), { light: false, heavy: false });
  assert.deepEqual(at(1000 + LIGHT_EVERY), { light: true, heavy: false });
  assert.deepEqual(at(1000 + HEAVY_EVERY), { light: true, heavy: true });
});

test("nothing is read while the window is hidden, and it catches up after", () => {
  assert.deepEqual(at(1000 + HEAVY_EVERY * 5, true), { light: false, heavy: false });
  assert.deepEqual(at(1000 + HEAVY_EVERY * 5), { light: true, heavy: true });
});

test("a clock that went back doesn't stop refreshing", () => {
  assert.deepEqual(at(10), { light: true, heavy: true });
});

test("heavy reads wait only while memory is critical", () => {
  assert.equal(canReadHeavy("normal"), true);
  assert.equal(canReadHeavy(null), true);
  assert.equal(canReadHeavy("warning"), true);
  assert.equal(canReadHeavy("critical"), false);
});
