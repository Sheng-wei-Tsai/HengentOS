import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
test("the web demo never asks for a personal profile", () => {
  assert.match(read("./Setup.tsx"), /const preview: Profile = \{ configured: true, name: ""/);
  assert.equal(existsSync(new URL("../public/snapshot.json", import.meta.url)), false);
  assert.doesNotMatch(read("./App.tsx"), /snapshot\.json|portfolio\.json|linkedin\.com\/in\//);
});

test("local-only panels use sample data outside the native runtime", () => {
  const app = read("./App.tsx");
  assert.doesNotMatch(app, /showcaseMode/);
  for (const panel of ["CommandCenter", "NetworkPanel", "MacCenter", "ResourceMonitor"]) {
    const tag = app.match(new RegExp("<" + panel + "\\s[^>]*"))?.[0];
    assert.ok(tag?.includes("={!isTauriRuntime()}"), panel);
  }
});
