import { test } from "node:test";
import assert from "node:assert/strict";
import { timeline, type Profile } from "./browserHub.ts";
function profile(id: string, createdAt: number): Profile {
  return {
    id,
    online: true,
    data: {
      groups: false,
      live: [],
      past: [
        {
          id: "legacy",
          createdAt,
          windows: [
            { alias: "Product", tabs: [] },
            {
              tabs: [
                {
                  title: "Inbox",
                  category: "Mail",
                  url: "https://example.test",
                  active: true,
                  pinned: false,
                },
              ],
            },
          ],
        },
      ],
    },
  };
}
test("history sorts across profiles and keeps original window indices when filtered", () => {
  const rows = timeline(
    [profile("Chrome/111111", 1), profile("Edge/222222", 2)],
    "INBOX",
  );
  assert.deepEqual(
    rows.map((r) => [r.p.id, r.index]),
    [
      ["Edge/222222", 1],
      ["Chrome/111111", 1],
    ],
  );
});
test("search matches alias, profile, url and category", () => {
  for (const q of ["product", "111111", "EXAMPLE", "mail"])
    assert.ok(timeline([profile("Chrome/111111", 1)], q).length);
});
