import assert from "node:assert/strict";
import test from "node:test";
import {
  change,
  EXAMPLE,
  EXAMPLE_PING,
  EXAMPLE_SPEED,
  recommendations,
  summarize,
  weakSecurity,
} from "./network.ts";

test("missing replies never count as zero milliseconds", () => {
  assert.deepEqual(summarize([2, null, 6]), { average: 4, max: 6, lost: 1 });
  assert.equal(summarize([null, null]), null);
  assert.equal(summarize([]), null);
});

test("before and after deltas have direction and no bogus infinite growth", () => {
  assert.equal(change(84, 70), "+20%");
  assert.equal(change(5, 10), "-50%");
  assert.equal(change(10, 0), "—");
});

test("do not infer a weak Wi-Fi security mode from missing readings", () => {
  assert.equal(weakSecurity(null), false);
  assert.equal(weakSecurity("WPA3"), false);
  assert.equal(weakSecurity("WPA/WPA2"), true);
  assert.equal(weakSecurity("open"), true);
});

test("tips follow measured conditions, not the example household", () => {
  assert.deepEqual(recommendations({ ...EXAMPLE, wifi: null }, null, null), ["repeat"]);
  assert.deepEqual(recommendations(EXAMPLE, EXAMPLE_SPEED, EXAMPLE_PING), ["upload", "width"]);
  assert.deepEqual(
    recommendations(
      { ...EXAMPLE, wifi: { ...EXAMPLE.wifi!, signal: -78, width: 80 }, airdrop: "everyone" },
      { ...EXAMPLE_SPEED, up_rpm: null },
      { at: 0, samples: [1, null, 80] },
    ),
    ["jitter", "place", "airdrop"],
  );
});
