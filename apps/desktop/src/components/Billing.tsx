import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { billingMonths, DEMO_INVOICES, type LedgerSubscription } from "../billing";
import { COPY, formatMoney } from "../commandCenter";
import type { Lang } from "../i18n";
import { Panel, useSource } from "./ccShared";

type Props = { lang: Lang; isDemo: boolean; version: number };

export function PaidInvoices({ lang, isDemo, version }: Props) {
  const zh = lang === "zh";
  const source = useSource("paid_invoices", DEMO_INVOICES, isDemo, version);
  const [month, select] = useState("");
  const months = billingMonths(source.data ?? []);
  const shown = months.find((item) => item.month === month) ?? months[0];
  return (
    <Panel id="cc-paid" title={zh ? "訂閱實付紀錄" : "Subscription payments"}>
      <p className="muted">
        {isDemo
          ? zh ? "示範交易 · 未讀取帳本" : "Sample transactions · Ledger disconnected"
          : zh ? "依本機帳本與核對過的收據分幣別加總，未向銀行核實。"
            : "Local ledger payments and reconciled receipts, grouped by currency. Bank verification is unavailable."}
      </p>
      {source.error ? (
        <p role="alert">{zh ? "無法讀取付款紀錄，請檢查帳本設定。" : "Could not read payments. Check the ledger settings."}</p>
      ) : shown ? (
        <>
          <div className="cc-invoice-header">
            <div className="cc-invoice-totals" aria-live="polite">
              {shown.totals.map(([currency, cents]) => (
                <strong key={currency}>{formatMoney(cents / 100, currency)}</strong>
              ))}
              {!shown.totals.length && <span>{zh ? "本月交易皆待核對" : "All payments need review"}</span>}
            </div>
            <label className="cc-field">
              <select aria-label={zh ? "付款月份" : "Payment month"} value={shown.month}
                onChange={(event) => select(event.target.value)}>
                {months.map(({ month }) => <option key={month}>{month}</option>)}
              </select>
            </label>
          </div>
          <ul className="cc-list cc-bills-list">
            {shown.rows.map((row, index) => (
              <li key={index}>
                <div>
                  <strong>{row.provider}</strong>
                  <span className="cc-sub">{row.date} · {row.receipt ? (zh ? "已核對收據" : "Receipt matched") : (zh ? "帳本" : "Ledger")}</span>
                  {row.review !== null && (
                    <span className="cc-sub cc-bill-review">
                      {zh ? "待核對，未計入" : "Needs review · Excluded"} ·{" "}
                      {row.review === "duplicate"
                        ? zh ? "可能重複" : "Possible duplicate"
                        : zh ? "與訂閱金額不符" : "Amount differs from plan"}
                    </span>
                  )}
                </div>
                <span className="cc-num">{formatMoney(row.cents / 100, row.currency)}</span>
              </li>
            ))}
          </ul>
        </>
      ) : source.isLoading ? (
        <p className="muted">{COPY[lang].loading}</p>
      ) : (
        <p className="muted">{zh
          ? "沒有可顯示的付款紀錄。請確認已啟用 Life Ops 帳本，且有訂閱付款交易。"
          : "No payments to show. Check that the connected Life Ops ledger contains subscription transactions."}</p>
      )}
    </Panel>
  );
}

type Plan = LedgerSubscription & { local: boolean; destination: string | null };
type Directory = { rows: Plan[]; ledger_error: boolean; local_error: boolean };
const sample: Directory = {
  ledger_error: false, local_error: false,
  rows: [
    { provider: "Claude", status: "active", amount: 20, currency: "USD", cadence: "monthly", next: "2027-01-09", local: false, destination: "https://claude.ai/settings/billing" },
    { provider: "Google AI Pro", status: "active", amount: 180, currency: "USD", cadence: "yearly", next: "2027-11-26", local: false, destination: "https://one.google.com/settings" },
    { provider: "Scrimba", status: "payment_failed", amount: 16, currency: "USD", cadence: "monthly", next: null, local: false, destination: "https://scrimba.com/dashboard" },
    { provider: "Studio", status: "review", amount: null, currency: null, cadence: "monthly", next: null, local: true, destination: null },
    { provider: "YouTube Premium", status: "cancelled", amount: 14, currency: "AUD", cadence: "monthly", next: null, local: false, destination: "https://www.youtube.com/paid_memberships" },
  ],
};

function instructions(destination: string, zh: boolean) {
  const host = new URL(destination).hostname.replace(/^www\./, "");
  const paths: Record<string, string> = {
    "chatgpt.com": zh ? "設定 → 帳單" : "Settings → Billing",
    "scrimba.com": zh ? "個人帳戶 → 訂閱" : "Account → Subscription",
    "grok.com": zh ? "設定 → 訂閱" : "Settings → Subscription",
    "my.surfshark.com": zh ? "帳戶 → 訂閱" : "Account → Subscription",
    "porkbun.com": zh ? "網域管理 → 自動續訂" : "Domains → Auto-renew",
  };
  return paths[host] ? host + " · " + paths[host] : host;
}

export function SubscriptionCenter({ lang, isDemo, version }: Props) {
  const zh = lang === "zh";
  const copy = COPY[lang];
  const source = useSource("subscription_directory", sample, isDemo, version);
  const cadence: Record<string, string> = copy.frequencies;
  const [query, search] = useState("");
  const [filter, select] = useState("all");
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const rows = source.data?.rows ?? [];
  const statuses: Record<string, string> = {
    ...copy.statuses, review: zh ? "待核對" : "Review", payment_failed: zh ? "付款失敗" : "Payment failed",
  };
  const filters = [
    ["all", zh ? "全部" : "All"], ["active", statuses.active],
    ["attention", zh ? "待處理" : "Needs attention"], ["paused", statuses.paused], ["cancelled", statuses.cancelled],
  ];
  const group = (p: Plan) => ["active", "cancelled", "paused"].includes(p.status) ? p.status : "attention";
  const matches = rows.filter(p => p.provider.toLowerCase().includes(query.trim().toLowerCase()));
  const shown = matches.filter(p => filter === "all" || group(p) === filter);
  async function open(provider: string) {
    if (isDemo || busy) return;
    setBusy(true);
    setError(false);
    try {
      await invoke("open_subscription", { provider });
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }
  const disabled = isDemo || busy;
  return (
    <Panel id="cc-billing" title={zh ? "所有訂閱" : "All subscriptions"}>
      <p className="muted">{isDemo
        ? zh ? "示範資料 · 官網連結已停用" : "Sample plans · Links disabled"
        : zh ? "請用原購買帳號登入官網，確認取消或續訂。帳本與本機紀錄分開列示，變更後可能需要等下一次核對。"
             : "Sign in with the purchasing account to confirm changes. Ledger and local records appear separately and may lag behind."}</p>
      <div className="sub-tools">
        <div className="sub-tabs">
          {filters.map(([id, label]) =>
            <button type="button" key={id} aria-pressed={filter === id} className="btn-ghost" onClick={() => select(id)}>
              {label} {id === "all" ? matches.length : matches.filter(p => group(p) === id).length}
            </button>)}
        </div>
        <input type="search" aria-label={zh ? "搜尋訂閱" : "Search subscriptions"} placeholder={zh ? "搜尋訂閱" : "Search subscriptions"}
          value={query} onChange={e => search(e.target.value)} />
      </div>
      {(source.error || source.data?.ledger_error || source.data?.local_error) &&
        <p role="alert">{zh ? "部分來源無法讀取，清單可能不完整。" : "Some sources could not load. The list may be incomplete."}</p>}
      {error && <p role="alert">{zh ? "無法開啟官網，請再試一次。" : "Could not open the official site. Try again."}</p>}
      {shown.length ? <ul className="sub-list">
        {shown.map((p, i) => {
          const action = p.status === "cancelled" || p.status === "paused" ? (zh ? "查看續訂" : "Renew")
            : p.status === "payment_failed" ? (zh ? "管理付款" : "Manage payment")
            : (zh ? "取消或續訂" : "Cancel or renew");
          return <li key={i}>
            <div><strong>{p.provider}</strong><span className="cc-sub">
              {p.local ? (zh ? "本機" : "Local") : (zh ? "帳本" : "Ledger")}
              {p.destination && " · " + instructions(p.destination, zh)}
            </span></div>
            <div><span data-group={group(p)}>{Object.hasOwn(statuses, p.status) ? statuses[p.status] : statuses.review}</span>
              {p.status === "active" && <span className="cc-sub">{p.next ? copy.fieldRenewal + " " + p.next : zh ? "續費日待確認" : "Date unknown"}</span>}
            </div>
            <div className="cc-num">{p.amount !== null && p.currency ? formatMoney(p.amount, p.currency) : "—"}
              <span className="cc-sub">{Object.hasOwn(cadence, p.cadence) ? cadence[p.cadence] : p.cadence}</span>
            </div>
            {p.destination ? <button type="button" disabled={disabled} className="btn-ghost" aria-label={p.provider + " · " + action}
              onClick={() => open(p.provider)}>{action} ↗</button>
              : <span className="muted">{zh ? "官網待核對" : "Site unverified"}</span>}
          </li>;
        })}
      </ul> : <p role="status" className="muted">{source.isLoading ? copy.loading : zh ? "沒有符合的訂閱" : "No matching subscriptions"}</p>}
      <div className="sub-stores">
        <span className="muted">{zh ? "透過商店訂閱？請到原商店管理。" : "Purchased in an app? Manage in the original store."}</span>
        {["App Store", "Google Play"].map(store => <button type="button" key={store} className="btn-ghost" disabled={disabled}
          onClick={() => open(store)}>{store} ↗</button>)}
      </div>
    </Panel>
  );
}
