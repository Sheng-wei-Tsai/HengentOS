export type PaidInvoice = {
  date: string;
  provider: string;
  currency: string;
  cents: number;
  receipt?: boolean;
  review: "duplicate" | "amount" | null;
};

export type LedgerSubscription = {
  provider: string;
  status: string;
  amount: number | null;
  currency: string | null;
  cadence: string;
  next: string | null;
};

// The local ledger supplies calendar dates. UTC conversion would shift some charges
// to an adjacent month. Count only explicitly cleared transactions, in integer cents.
export function billingMonths(invoices: PaidInvoice[]) {
  const months = new Map<string, { rows: PaidInvoice[]; totals: Map<string, number> }>();
  for (const invoice of invoices) {
    const month = invoice.date.slice(0, 7);
    const bucket = months.get(month) ?? { rows: [] as PaidInvoice[], totals: new Map<string, number>() };
    bucket.rows.push(invoice);
    months.set(month, bucket);
    if (invoice.review !== null) continue;
    const { currency, cents } = invoice;
    bucket.totals.set(currency, (bucket.totals.get(currency) ?? 0) + cents);
  }
  return Array.from(months, ([month, { rows, totals }]) => ({
    month,
    rows: rows.sort((a, b) => b.date.localeCompare(a.date)),
    totals: [...totals.entries()].sort(([a], [b]) => a.localeCompare(b)),
  })).sort((a, b) => b.month.localeCompare(a.month));
}

export const DEMO_INVOICES: PaidInvoice[] = [
  { date: "2026-12-20", provider: "Example Music", currency: "AUD", cents: 1400, review: null },
  { date: "2026-12-15", provider: "Example Cloud", currency: "USD", cents: 2000, review: null },
  { date: "2026-12-04", provider: "Example Studio", currency: "AUD", cents: 3200, review: "amount" },
  { date: "2026-11-20", provider: "Example Music", currency: "AUD", cents: 1400, review: null },
];

export type RenewalReminder = {
  key: string;
  provider: string;
  next: string | null;
  days: number | null;
  amount: number | null;
  currency: string | null;
  kind: "offer" | "seasonal" | "review" | "upcoming" | "failed" | "unknown" | "overdue";
  status: "active" | "snoozed" | "acknowledged";
  canSnooze: boolean;
  snoozedUntil: string | null;
  manageable: boolean;
  offer: string | null;
  expires: string | null;
};

export type RenewalAction = "snooze" | "ack" | "restore" | "manage";

// Native policy determines which site a key opens and when a reminder can wait.
export function renewalActions(row: RenewalReminder): RenewalAction[] {
  const actions: RenewalAction[] = [];
  if (row.manageable) actions.push("manage");
  if (row.status !== "active") actions.push("restore");
  else {
    if (row.canSnooze) actions.push("snooze");
    actions.push("ack");
  }
  return actions;
}

export function renewalTiming(days: number | null, zh: boolean): string {
  if (days === null) return zh ? "日期待確認" : "Check date";
  if (days < 0) return zh ? "已過續費日" : "Renewal date passed";
  if (days === 0) return zh ? "今天續費" : "Renews today";
  if (days === 1) return zh ? "明天續費" : "Renews tomorrow";
  return zh ? `${days} 天後續費` : `Renews in ${days} days`;
}
