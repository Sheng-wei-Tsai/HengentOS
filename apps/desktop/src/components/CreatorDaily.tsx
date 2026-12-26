import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  CREATOR_DAILY_CONTRACT_PATH,
  CREATOR_DAILY_COPY,
  demoCreatorDaily,
  EVENT_KINDS,
  filterEvents,
  formatBrisbaneStamp,
  formatBrisbaneTime,
  formatObservedCount,
  isSafeHttpUrl,
  isZeroConfirmed,
  partialSourceNames,
  summarizeEvents,
  unavailableSourceNames,
  type CreatorDailyView,
  type EventKind,
} from "../creatorDaily";
import type { Lang } from "../i18n";
import "../creator-daily.css";

type Props = {
  lang: Lang;
  isDemo: boolean;
};

export function CreatorDaily({ lang, isDemo }: Props) {
  const copy = CREATOR_DAILY_COPY[lang];
  // Strictly in-memory session opt-in: never persisted to settings or web storage.
  const [consentChecked, setConsentChecked] = useState(false);
  const [optedIn, setOptedIn] = useState(false);
  const [busy, setBusy] = useState(false);
  const [invokeError, setInvokeError] = useState(false);
  const [data, setData] = useState<CreatorDailyView | null>(null);
  const [kindFilter, setKindFilter] = useState<EventKind | "all">("all");

  async function loadSnapshot() {
    if (busy) return;
    setBusy(true);
    setInvokeError(false);
    try {
      const result = isDemo
        ? demoCreatorDaily("current")
        : await invoke<CreatorDailyView>("get_creator_daily", { optIn: true });
      setData(result);
      setOptedIn(true);
    } catch {
      setData(null);
      setInvokeError(true);
      setOptedIn(true);
    } finally {
      setBusy(false);
    }
  }

  function revokeAndClear() {
    setOptedIn(false);
    setConsentChecked(false);
    setInvokeError(false);
    setData(null);
    setKindFilter("all");
  }

  const summary = useMemo(() => summarizeEvents(data?.events ?? []), [data]);
  const visibleEvents = useMemo(
    () => filterEvents(data?.events ?? [], kindFilter),
    [data, kindFilter],
  );
  const unavailableSources = useMemo(() => unavailableSourceNames(data?.sources ?? []), [data]);
  const partialSources = useMemo(() => partialSourceNames(data?.sources ?? []), [data]);
  const zeroConfirmed = data !== null && isZeroConfirmed(data);

  const freshness = !optedIn || invokeError || !data ? "unknown" : data.freshness;
  const hasSnapshotContent =
    optedIn &&
    !invokeError &&
    data !== null &&
    (data.freshness === "current" || data.freshness === "stale");

  return (
    <section
      className="card cc-panel cd-panel"
      id="cc-creator-daily"
      aria-labelledby="cc-creator-daily-title"
      aria-busy={busy}
    >
      <header className="cd-head">
        <div className="cd-title-group">
          <div className="cd-title-row">
            <h3 id="cc-creator-daily-title">{copy.title}</h3>
            <span className={`cd-pill is-${freshness}`}>{copy.freshness[freshness]}</span>
          </div>
          <div className="cd-badges">
            <span className="cd-pill">{copy.localBadge}</span>
            <span className="cd-pill">{copy.observedBadge}</span>
            {isDemo && <span className="cd-pill">{copy.demoBadge}</span>}
          </div>
        </div>

        {optedIn && (
          <div className="cd-actions">
            <button className="btn-ghost" disabled={busy} onClick={() => void loadSnapshot()}>
              {busy ? copy.loading : copy.reloadButton}
            </button>
            <button className="btn-ghost" disabled={busy} onClick={revokeAndClear}>
              {copy.clearButton}
            </button>
          </div>
        )}
      </header>

      <div className="cd-meta">
        <span>
          {copy.contractLabel}: <code>{CREATOR_DAILY_CONTRACT_PATH}</code>
        </span>
        {data && <span>{copy.brisbaneDay(data.brisbane_today)}</span>}
        {data?.date && data.generated_at && (
          <span>{copy.snapshotMeta(data.date, formatBrisbaneStamp(data.generated_at))}</span>
        )}
      </div>

      {!optedIn && (
        <div className="cd-gate">
          <p>{copy.optInIntro}</p>
          <p className="muted">{copy.reasonCopy.not_opted_in}</p>
          <label className="cd-checkbox">
            <input
              type="checkbox"
              checked={consentChecked}
              onChange={(event) => setConsentChecked(event.target.checked)}
            />
            <span>{copy.optInCheck}</span>
          </label>
          <div className="cd-gate-actions">
            <button
              className="btn-primary"
              disabled={!consentChecked || busy}
              onClick={() => void loadSnapshot()}
            >
              {busy ? copy.loading : copy.loadButton}
            </button>
          </div>
        </div>
      )}

      {optedIn && invokeError && (
        <p className="cd-banner is-unknown" role="alert">
          {copy.invokeFailed}
        </p>
      )}

      {optedIn && !invokeError && data?.freshness === "stale" && data.date && (
        <p className="cd-banner is-stale" role="status">
          {copy.staleBanner(data.stale_days ?? 1, data.date, data.brisbane_today)}
        </p>
      )}

      {optedIn && !invokeError && data?.freshness === "unknown" && (
        <p className="cd-banner is-unknown" role="alert">
          {copy.reasonCopy[data.reason]}
        </p>
      )}

      {hasSnapshotContent && (unavailableSources.length > 0 || partialSources.length > 0) && (
        <p className="cd-banner is-stale" role="status">
          {copy.coverageBanner(unavailableSources, partialSources)}
        </p>
      )}

      {hasSnapshotContent && data && (
        <>
          <div className="cd-kpis" aria-label={copy.kpiTotal}>
            <div className="cd-kpi">
              <span>{copy.kpiTotal}</span>
              <strong>{formatObservedCount(summary.total, zeroConfirmed)}</strong>
            </div>
            <div className="cd-kpi">
              <span>{copy.kpiInterviews}</span>
              <strong>{formatObservedCount(summary.interviews, zeroConfirmed)}</strong>
            </div>
            <div className="cd-kpi">
              <span>{copy.kpiPublishing}</span>
              <strong>{formatObservedCount(summary.postsAndGithub, zeroConfirmed)}</strong>
            </div>
            <div className="cd-kpi">
              <span>{copy.kpiNetwork}</span>
              <strong>{formatObservedCount(summary.networkActivity, zeroConfirmed)}</strong>
            </div>
          </div>
          <p className="cd-footnote">{copy.observedFootnote}</p>
        </>
      )}

      {optedIn && !invokeError && data && (hasSnapshotContent || data.sources.length > 0) && (
        <div className="cd-section">
          <h4>{copy.sourcesHeading}</h4>
          {data.sources.length === 0 ? (
            <p className="muted">{copy.sourcesEmpty}</p>
          ) : (
            <ul className="cd-sources">
              {data.sources.map((source, idx) => (
                <li key={`${source.name}-${idx}`} className="cd-source">
                  <div className="cd-source-head">
                    <strong>{source.name}</strong>
                    <span className={`cd-pill is-${source.status}`}>
                      {copy.sourceStatus[source.status]}
                    </span>
                  </div>
                  {source.detail && <p>{source.detail}</p>}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {hasSnapshotContent && data && (
        <div className="cd-section">
          <div className="cd-section-head">
            <h4>{copy.eventsHeading}</h4>
            <span className="cd-count-note">
              {copy.eventsCountNote(visibleEvents.length, summary.total)}
            </span>
          </div>
          {data.events.length > 0 && (
            <div className="cd-filters" role="group" aria-label={copy.eventsHeading}>
              <button
                className="cd-filter"
                aria-pressed={kindFilter === "all"}
                onClick={() => setKindFilter("all")}
              >
                {copy.filterAll} ({summary.total})
              </button>
              {EVENT_KINDS.map((kind) => (
                <button
                  key={kind}
                  className="cd-filter"
                  aria-pressed={kindFilter === kind}
                  onClick={() => setKindFilter(kind)}
                >
                  {copy.kinds[kind]} ({formatObservedCount(summary.byKind[kind], zeroConfirmed)})
                </button>
              ))}
            </div>
          )}

          {visibleEvents.length === 0 ? (
            <p className="muted">
              {zeroConfirmed ? copy.eventsEmptyConfirmed : copy.eventsEmptyUnconfirmed}
            </p>
          ) : (
            <div className="cd-events-scroll">
              <ul className="cd-events">
                {visibleEvents.map((event) => (
                  <li key={event.id} className="cd-event">
                    <div className="cd-event-top">
                      <span className="cd-pill">{copy.kinds[event.kind]}</span>
                      <span className="cd-pill">{event.platform}</span>
                      <span className="cd-event-time">{formatBrisbaneTime(event.at)}</span>
                    </div>
                    <p className="cd-event-title">{event.title}</p>
                    {event.url && isSafeHttpUrl(event.url) ? (
                      <span className="cd-event-url">{event.url}</span>
                    ) : (
                      <span className="cd-event-url">{copy.noUrl}</span>
                    )}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
