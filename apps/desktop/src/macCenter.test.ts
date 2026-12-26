import assert from "node:assert/strict";
import test from "node:test";
import { example, analyze } from "./localApps.ts";
import { actionFor, quitTarget } from "./macCenter.ts";

const [app, active] = example(1800000000).apps;

test("actions require native permission, a key, and the appropriate running state", () => {
  assert.equal(actionFor(active), "quit");
  assert.equal(actionFor({ ...active, protected: true }), "quit");
  assert.equal(actionFor({ ...active, protected: true, canQuit: false }), null);
  assert.equal(actionFor({ ...active, location: "system" }), null);
  assert.equal(actionFor(app), "trash");
  assert.equal(actionFor({ ...active, key: "" }), null);
  assert.equal(actionFor({ ...active, canQuit: false, canTrash: true }), null);
  assert.equal(actionFor({ ...app, canTrash: false, canQuit: true }), null);
  assert.equal(actionFor({ ...app, location: "system" }), null);
});

test("ambiguous and unmatched process groups cannot control an app", () => {
  assert.equal(quitTarget([active], active.name), active);
  assert.equal(
    quitTarget([active, { ...active, key: "other" }], active.name),
    null,
  );
  assert.equal(quitTarget([active], "node"), null);
  assert.equal(quitTarget([app], app.name), null);
});

test("Zen and Atlas are comparable without implying they should be removed", () => {
  const rows = analyze(
    ["app.zen-browser.zen", "com.openai.atlas"].map((id) => ({ ...app, id })),
    1800000000,
  );
  assert.equal(rows[0].peers.length, 1);
  assert.ok(rows.every((a) => a.group === "browser" && !a.review));
});

test("duplicate installations cannot suggest removal even with a recent alternative", () => {
  const [, , , old, alternative] = example(1800000000).apps;
  const rows = analyze(
    [old, { ...old, id: old.id.toUpperCase() }, alternative],
    1800000000,
  );
  assert.deepEqual(
    rows.map((a) => a.duplicate),
    [true, true, false],
  );
  assert.equal(rows[0].review, false);
  assert.equal(actionFor({ ...app, protected: true }), null);
});
