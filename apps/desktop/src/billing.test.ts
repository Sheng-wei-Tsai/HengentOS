import assert from "node:assert/strict";
import test from "node:test";
import { billingMonths, DEMO_INVOICES, renewalActions, renewalTiming, type PaidInvoice, type RenewalReminder } from "./billing.ts";

const invoice: PaidInvoice = {
  date: "2026-12-31",
  provider: "Example Tools",
  currency: "AUD",
  cents: 101,
  review: null,
};

test("posted payments keep their local month, cents and original currency", () => {
  const input = [
    invoice,
    { ...invoice, cents: 202, date: "2026-12-01" },
    { ...invoice, currency: "USD", cents: 15 },
    { ...invoice, date: "2027-01-01" },
  ];
  const months = billingMonths(input);
  assert.deepEqual(months.map((m) => m.month), ["2027-01", "2026-12"]);
  assert.deepEqual(months[0].totals, [["AUD", 101]]);
  assert.deepEqual(months[1].totals, [["AUD", 303], ["USD", 15]]);
  assert.equal(months[1].rows.at(-1)?.date, "2026-12-01");
  assert.equal(input[0].date, "2026-12-31");
});

test("pending amounts remain visible without inflating payment totals", () => {
  const rows: PaidInvoice[] = [
    { ...invoice, review: "duplicate" },
    { ...invoice, review: "amount", currency: "USD" },
  ];
  assert.deepEqual(billingMonths(rows)[0].totals, []);
  const [mixed] = billingMonths([...rows, invoice]);
  assert.equal(mixed.rows.length, 3);
  assert.deepEqual(mixed.totals, [["AUD", 101]]);
});

test("empty ledgers do not imply zero cost and demo data is synthetic", () => {
  assert.deepEqual(billingMonths([]), []);
  assert.ok(DEMO_INVOICES.every((row) => row.provider.startsWith("Example ")));
});

const reminder: RenewalReminder = {
  key: "sample-1",
  provider: "Example Music",
  next: "2026-12-31",
  days: 1,
  amount: 14,
  currency: "AUD",
  kind: "review",
  status: "active",
  canSnooze: true,
  snoozedUntil: null,
  manageable: true,
  offer: null,
  expires: null,
};

test("renewal actions respect native management and snooze eligibility", () => {
  assert.deepEqual(renewalActions(reminder), ["manage", "snooze", "ack"]);
  assert.deepEqual(renewalActions({ ...reminder, days: 0, canSnooze: false }), ["manage", "ack"]);
  assert.deepEqual(renewalActions({
    ...reminder, kind: "offer", expires: "2026-12-30", canSnooze: false, manageable: false,
  }), ["ack"]);
  for (const status of ["snoozed", "acknowledged"] as const) {
    assert.deepEqual(renewalActions({ ...reminder, status }), ["manage", "restore"]);
  }
});

test("unknown and overdue renewals never say due today", () => {
  assert.equal(renewalTiming(null, true), "日期待確認");
  assert.equal(renewalTiming(-3, false), "Renewal date passed");
  assert.equal(renewalTiming(0, true), "今天續費");
  assert.equal(renewalTiming(1, false), "Renews tomorrow");
  assert.equal(renewalTiming(7, false), "Renews in 7 days");
});
