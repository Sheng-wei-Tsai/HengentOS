import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { renewalActions, renewalTiming, type RenewalAction, type RenewalReminder } from "../billing";
import { COPY, DEMO_CENTER, formatMoney } from "../commandCenter";
import type { Lang } from "../i18n";
import { useSource } from "./ccShared";

function demoReminders(zh: boolean): RenewalReminder[] {
  return (DEMO_CENTER.spend?.renewals ?? []).map((item, index) => ({
    provider: item.name,
    key: "sample-" + index,
    next: item.date,
    days: item.days_left,
    amount: item.amount,
    currency: item.currency,
    kind: index === 0 ? "offer" : "review",
    status: "active",
    canSnooze: true,
    manageable: true,
    snoozedUntil: null,
    offer: index === 0 ? (zh ? "示範優惠 · 年繳可省 20%" : "Example offer · Save 20% on annual billing") : null,
    expires: index === 0 ? item.date : null,
  }));
}

type Props = { lang: Lang; isDemo: boolean; version: number; onSaved: () => void };

export function RenewalWatch({ lang, isDemo, version, onSaved }: Props) {
  const zh = lang === "zh";
  const demo = useMemo(() => demoReminders(zh), [zh]);
  const source = useSource("renewal_watch", demo, isDemo, version);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const actions: Record<RenewalAction, string> = {
    manage: zh ? "前往官網 ↗" : "Manage on site ↗",
    snooze: zh ? "明天提醒" : "Remind tomorrow",
    ack: zh ? "本次不再提醒" : "Dismiss this reminder",
    restore: zh ? "恢復提醒" : "Restore reminder",
  };
  const kinds: Record<RenewalReminder["kind"], string> = {
    offer: zh ? "優惠通知" : "Offer",
    seasonal: zh ? "黑五比價" : "Black Friday check",
    review: zh ? "續費前比價" : "Compare plans",
    upcoming: zh ? "預定續費" : "Scheduled",
    failed: zh ? "扣款失敗" : "Payment failed",
    unknown: zh ? "待核對" : "Needs review",
    overdue: zh ? "確認扣款" : "Check charge",
  };

  async function act(row: RenewalReminder, action: RenewalAction) {
    if (isDemo || busy || !renewalActions(row).includes(action)) return;
    setBusy(true);
    setError(false);
    try {
      await invoke("renewal_action", { key: row.key, action });
      if (action !== "manage") onSaved();
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="cc-spend-block cc-renewals" aria-labelledby="cc-reminder-title">
      <h4 id="cc-reminder-title">{zh ? "續費與優惠提醒" : "Renewals & offers"}</h4>
      {source.error || error ? (
        <p role="alert">{zh ? "無法讀取或更新提醒，請重新整理。" : "Could not load or update reminders. Refresh and try again."}</p>
      ) : null}
      {source.data?.length ? (
        <>
          <p className="muted">{zh
            ? "黑五或續費前，先確認優惠資格與次年價格。取消或改月繳可能失去原優惠，也不保證能用半價改回年繳。"
            : "Before Black Friday or renewal, check eligibility and the next annual price. Cancelling or switching to monthly may forfeit a discount and does not guarantee half-price annual billing."}</p>
          <ul className="cc-reminder-list">
            {source.data.map((row) => (
              <li key={row.key}>
                <div className="cc-reminder-line">
                  <strong>{row.provider}</strong>
                  <span className={row.kind === "upcoming" ? "cc-sub" : "cc-bill-review"}>{kinds[row.kind]}</span>
                  {row.amount !== null && row.currency && <span className="cc-num">{formatMoney(row.amount, row.currency)}</span>}
                </div>
                {row.next && <span className="cc-sub">
                  {row.next} · {renewalTiming(row.days, zh)}
                </span>}
                {row.kind === "offer" && row.offer && (
                  <p className="cc-reminder-offer">
                    {row.offer}{row.expires && (zh ? " · 截止 " : " · Ends ") + row.expires}
                  </p>
                )}
                <div role="status" className="cc-sub">
                  {row.status === "snoozed" && (zh ? "已延後提醒" : "Snoozed") + (row.snoozedUntil ? " · " + row.snoozedUntil : "")}
                  {row.status === "acknowledged" && (zh ? "已略過這次提醒" : "Reminder dismissed")}
                </div>
                <div className="cc-reminder-actions">
                  {renewalActions(row).map((action) => (
                    <button
                      key={action}
                      type="button"
                      className="btn-ghost"
                      disabled={isDemo || busy || source.isLoading}
                      aria-label={row.provider + " · " + actions[action]}
                      onClick={() => act(row, action)}
                    >
                      {actions[action]}
                    </button>
                  ))}
                </div>
              </li>
            ))}
          </ul>
          <p className="muted">{zh
            ? "提醒只影響本機通知。取消、轉月繳或續訂都要在供應商網站自行確認。"
            : "Reminders only affect local notifications. Confirm changes, cancellations and renewals on the provider’s site."}</p>
        </>
      ) : !source.error && (
        <p className="muted">{source.isLoading ? COPY[lang].loading : zh ? "目前沒有續費提醒。" : "No renewal reminders."}</p>
      )}
    </section>
  );
}
