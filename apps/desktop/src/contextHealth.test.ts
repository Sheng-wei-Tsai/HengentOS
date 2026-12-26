import assert from "node:assert/strict";
import test from "node:test";
import {
  closeGuidance,
  CONTEXT_COPY,
  DEMO_CONTEXT_HEALTH,
  formatPercent,
  thresholdText,
  type ContextSession,
} from "./contextHealth.ts";

const ready = DEMO_CONTEXT_HEALTH.sessions[1];
const pending = DEMO_CONTEXT_HEALTH.sessions[2];

test("copy exists in English and Traditional Chinese", () => {
  assert.equal(CONTEXT_COPY.en.title, "Context health");
  assert.equal(CONTEXT_COPY.zh.title, "上下文健康");
  assert.match(CONTEXT_COPY.zh.closeReady("專案", "/old", "/new"), /未儲存/);
});

test("only a live ready handoff suggests closing the old window", () => {
  const readyText = closeGuidance(ready, "ok", "en");
  assert.match(readyText, /example-web-old/);
  assert.match(readyText, /example-web-next/);
  assert.match(readyText, /unsaved changes/);
  assert.equal(closeGuidance(pending, "ok", "en"), CONTEXT_COPY.en.closeWait);
  assert.equal(closeGuidance(ready, "stale", "en"), CONTEXT_COPY.en.closeStale);
});

test("threshold text follows the 50 percent line", () => {
  assert.equal(thresholdText(DEMO_CONTEXT_HEALTH.sessions[0], "en"), "Under 50%");
  assert.equal(thresholdText(ready, "zh"), "已達或超過 50%");
  assert.equal(formatPercent(64), "64.0%");
});

test("ready without a new worktree never suggests close", () => {
  const session: ContextSession = { ...ready, new_worktree: null, suggest_close: false };
  assert.equal(closeGuidance(session, "ok", "en"), CONTEXT_COPY.en.closeWait);
});
