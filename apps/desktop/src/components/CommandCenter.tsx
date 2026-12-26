import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  COPY,
  DEMO_AGENTS,
  DEMO_ATTRIBUTION,
  DEMO_CACHES,
  DEMO_CENTER,
  DEMO_SERVICES,
  DEMO_SYNC,
  DEMO_UPDATES,
  formatAge,
  formatMetric,
  formatTokens,
  formatUntil,
  formatUsd,
  formatWindow,
  hasCost,
  offlineText,
  QUOTA_EXHAUSTED_PCT,
  QUOTA_WARN_PCT,
  visibleSlices,
  type AgentQuota,
  type AttributionReport,
  type CommandCenterData,
  type Copy,
  type Measure,
  type MemoryNow,
  type ModuleId,
  type Severity,
  type Slice,
  type StatusCard,
} from "../commandCenter";
import type { Lang } from "../i18n";
import { DEMO_MISSION } from "../missionControl";
import { canReadHeavy, refreshDue } from "../refresh";
import { ActionDrawer } from "./ActionDrawer";
import { Meter, NOTHING, nowSeconds, Panel, settle, useSource, type Loaded } from "./ccShared";
import { CreatorDaily } from "./CreatorDaily";
import { HealthPanel, QueuePanel, SyncPanel } from "./MacPanels";
import { MissionControl } from "./MissionControl";
import { SecurityDrawer } from "./SecurityDrawer";
import { PaidInvoices, SubscriptionCenter } from "./Billing";
import { SpendPanel } from "./SpendPanel";
import { UpdatesPanel } from "./UpdatesPanel";
import "../command-center.css";

export type CommandCenterTab = "jobs" | "quest";

/** Where each module's details live: another tab, a section further down, or a drawer. */
const DETAILS: Record<
  ModuleId,
  { tab: CommandCenterTab } | { section: string } | { drawer: true } | null
> = {
  security: { drawer: true },
  ai_usage: { section: "cc-quota" },
  subscriptions: { section: "cc-billing" },
  learning: { tab: "quest" },
  career: { tab: "jobs" },
  workstation: { section: "cc-health" },
  mailroom: null,
};

const SEVERITY_ICON: Record<Severity, string> = {
  unknown: "–",
  ok: "✓",
  attention: "!",
  critical: "‼",
};

const MAX_SLICES = 6;
/** How often to look whether something is due. */
const TICK_MS = 30_000;

type Props = {
  lang: Lang;
  /** Show synthetic data and never call the backend. */
  isDemo: boolean;
  onOpenTab: (tab: CommandCenterTab) => void;
};

export function CommandCenter({ lang, isDemo, onOpenTab }: Props) {
  const copy = COPY[lang];
  const [actionId, setActionId] = useState<string | null>(null);
  const [isSecurityOpen, setIsSecurityOpen] = useState(false);
  const { light, heavy, isHeavyPaused, reload } = useRefresh(isDemo, actionId !== null);

  const center = useSource("get_command_center", DEMO_CENTER, isDemo, light);
  const mission = useSource("get_mission_control", DEMO_MISSION, isDemo, heavy);
  const caches = useSource("get_cache_sizes", DEMO_CACHES, isDemo, heavy);
  const agents = useSource("list_launch_agents", DEMO_AGENTS, isDemo, light);
  const services = useSource("list_dev_services", DEMO_SERVICES, isDemo, light);
  const sync = useSource("get_sync_status", DEMO_SYNC, isDemo, light);
  const updates = useSource("get_updates", DEMO_UPDATES, isDemo, heavy);
  const isLoading = [center, mission, caches, agents, services, sync, updates].some((s) => s.isLoading);

  const openDetails = (module: ModuleId) => {
    const target = DETAILS[module];
    if (!target) return;
    if ("tab" in target) onOpenTab(target.tab);
    else if ("drawer" in target) setIsSecurityOpen(true);
    else document.getElementById(target.section)?.scrollIntoView({ block: "start" });
  };

  const { data } = center;
  const errorOf = (module: ModuleId) =>
    data?.cards.find((card) => card.module === module)?.error ?? null;
  const isAvailable = (id: string | null): id is string =>
    id !== null && (data?.actions.some((a) => a.id === id && a.available) ?? false);
  const shared = { copy, lang, isAvailable, onPreview: setActionId };

  return (
    <section className="cc" aria-busy={isLoading}>
      <div className="cc-bar">
        <h2>{copy.title}</h2>
        {isDemo && <span className="cc-demo">{copy.demo}</span>}
        {data && !isDemo && (
          <span className="muted">
            {copy.updated(formatAge(data.generated_at, nowSeconds(), lang))}
            {" · "}
            {isHeavyPaused ? copy.heavyPaused : copy.autoRefresh}
          </span>
        )}
        <button className="btn-ghost" onClick={reload} disabled={isLoading}>
          {isLoading ? copy.loading : copy.refresh}
        </button>
      </div>

      {center.error && (
        <div className="card" role="alert">
          {copy.loadFailed}
        </div>
      )}

      {data && (
        <MorningBrief
          data={data}
          copy={copy}
          isAvailable={isAvailable}
          onPreview={setActionId}
          onOpen={openDetails}
        />
      )}

      <MissionControl
        mission={mission}
        lang={lang}
        isDemo={isDemo}
        onPreview={setActionId}
        onOpenReviews={() => onOpenTab("quest")}
        healthTick={light}
      />

      <CreatorDaily lang={lang} isDemo={isDemo} />

      {data && (
        <>
          <div className="cc-columns">
            <div className="cc-stack">
              <QueuePanel data={data} caches={caches.data ?? []} {...shared} />
              <UpdatesPanel updates={updates} {...shared} />
              <SyncPanel sync={sync} {...shared} />
            </div>
            <HealthPanel
              caches={caches}
              agents={agents}
              services={services}
              isDemo={isDemo}
              {...shared}
            />
          </div>
          <div className="cc-cards" aria-label={copy.modulesTitle} role="list">
            {data.cards.map((card) => (
              <ModuleCard
                key={card.module}
                card={card}
                copy={copy}
                lang={lang}
                onOpen={openDetails}
              />
            ))}
          </div>
          <SubscriptionCenter lang={lang} isDemo={isDemo} version={heavy} />
          <div className="cc-columns">
            <div className="cc-stack">
              <PaidInvoices lang={lang} isDemo={isDemo} version={heavy} />
              <QuotaPanel data={data} copy={copy} lang={lang} isDemo={isDemo} reload={reload} />
            </div>
            <SpendPanel
              lang={lang}
              version={heavy}
              spend={data.spend?.source === "ai_plans" ? null : data.spend}
              history={data.history}
              budget={data.budget}
              emptyText={offlineText("subscriptions", errorOf("subscriptions"), lang)}
              copy={copy}
              isDemo={isDemo}
              onSaved={reload}
            />
            <UsagePanel copy={copy} isDemo={isDemo} version={heavy} />
          </div>
        </>
      )}

      {isSecurityOpen && (
        <SecurityDrawer
          lang={lang}
          isDemo={isDemo}
          version={light}
          canRescan={isAvailable("security.rescan")}
          onPreview={setActionId}
          onClose={() => setIsSecurityOpen(false)}
        />
      )}

      {actionId && (
        <ActionDrawer
          key={actionId}
          id={actionId}
          copy={copy}
          lang={lang}
          isDemo={isDemo}
          onFinished={reload}
          onClose={() => setActionId(null)}
        />
      )}
    </section>
  );
}

/**
 * Counts up when the light or the heavy sources should be read again: by the
 * button, every few minutes, and when the window comes back into view.
 */
function useRefresh(isDemo: boolean, isActionOpen: boolean) {
  const [versions, setVersions] = useState({ light: 0, heavy: 0 });
  const [isHeavyPaused, setIsHeavyPaused] = useState(false);
  const last = useRef({ light: nowSeconds(), heavy: nowSeconds() });

  const bump = (which: { light: boolean; heavy: boolean }) => {
    const now = nowSeconds();
    if (which.light) last.current.light = now;
    if (which.heavy) last.current.heavy = now;
    setVersions((v) => ({
      light: v.light + Number(which.light),
      heavy: v.heavy + Number(which.heavy),
    }));
  };

  useEffect(() => {
    if (isDemo) return;
    let isCurrent = true;
    let isChecking = false;
    const check = async () => {
      const due = refreshDue({
        lightAt: last.current.light,
        heavyAt: last.current.heavy,
        now: nowSeconds(),
        isPaused: document.hidden || isActionOpen,
      });
      if (isChecking || (!due.light && !due.heavy)) return;
      isChecking = true;
      let heavy = due.heavy;
      if (due.heavy) {
        const memory = await settle(invoke<MemoryNow>("get_memory_now"));
        heavy = canReadHeavy(memory.data?.pressure ?? null);
      }
      isChecking = false;
      if (!isCurrent) return;
      if (due.heavy) setIsHeavyPaused(!heavy);
      if (due.light || heavy) bump({ light: due.light, heavy });
    };
    const look = () => void check();
    look();
    const timer = setInterval(look, TICK_MS);
    document.addEventListener("visibilitychange", look);
    window.addEventListener("focus", look);
    return () => {
      isCurrent = false;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", look);
      window.removeEventListener("focus", look);
    };
  }, [isDemo, isActionOpen]);

  const reload = () => {
    setIsHeavyPaused(false);
    bump({ light: true, heavy: true });
  };
  return { ...versions, isHeavyPaused, reload };
}

/** The three things worth doing now, and the agent with quota to do them. */
function MorningBrief({
  data,
  copy,
  isAvailable,
  onPreview,
  onOpen,
}: {
  data: CommandCenterData;
  copy: Copy;
  isAvailable: (id: string | null) => id is string;
  onPreview: (id: string) => void;
  onOpen: (module: ModuleId) => void;
}) {
  const { today: items, best_agent: best } = data;
  return (
    <div className="card cc-today">
      <header>
        <h3>{copy.todayTitle}</h3>
        <span className="cc-sub">
          {best ? copy.bestAgent(best.agent, Math.floor(100 - best.used_pct)) : copy.noAgent}
        </span>
      </header>
      {items.length === 0 && <p className="muted">{copy.todayEmpty}</p>}
      <ol>
        {items.map((item, index) => {
          const { action_id: actionId } = item;
          return (
            <li key={item.kind}>
              <span className="cc-rank" aria-hidden="true">
                {index + 1}
              </span>
              <div>
                <strong>{copy.today[item.kind](Math.round(item.amount), item.focus)}</strong>
                <span className="cc-sub">
                  {copy.modules[item.module]} <SeverityTag severity={item.severity} copy={copy} />
                </span>
              </div>
              {isAvailable(actionId) ? (
                <button className="btn-primary" onClick={() => onPreview(actionId)}>
                  {copy.preview}
                </button>
              ) : (
                <button className="btn-ghost" onClick={() => onOpen(item.module)}>
                  {copy.open}
                </button>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
}

function SeverityTag({ severity, copy }: { severity: Severity; copy: Copy }) {
  return (
    <span className={`cc-tag ${severity}`}>
      <span aria-hidden="true">{SEVERITY_ICON[severity]}</span> {copy.severity[severity]}
    </span>
  );
}

function ModuleCard({
  card,
  copy,
  lang,
  onOpen,
}: {
  card: StatusCard;
  copy: Copy;
  lang: Lang;
  onOpen: (module: ModuleId) => void;
}) {
  const now = nowSeconds();
  const [headline, ...rest] = card.metrics;
  return (
    <article className={`card cc-card ${card.freshness}`} role="listitem">
      <header>
        <h3>{copy.modules[card.module]}</h3>
        {card.freshness === "live" ? (
          <SeverityTag severity={card.severity} copy={copy} />
        ) : (
          <span className={`cc-tag ${card.freshness}`}>{copy.freshness[card.freshness]}</span>
        )}
      </header>
      {headline ? (
        <>
          <p className="cc-headline">
            <strong>{formatMetric(headline, now, lang)}</strong>
            <span>{copy.metrics[headline.key] ?? headline.key}</span>
          </p>
          <dl>
            {rest.map((metric) => (
              <div key={metric.key}>
                <dt>{copy.metrics[metric.key] ?? metric.key}</dt>
                <dd>{formatMetric(metric, now, lang)}</dd>
              </div>
            ))}
            {card.focus && (
              <div>
                <dt>{copy.focus[card.module]}</dt>
                <dd>{card.focus}</dd>
              </div>
            )}
          </dl>
        </>
      ) : (
        <p className="muted">{offlineText(card.module, card.error, lang)}</p>
      )}
      <footer>
        <span className="muted">
          {card.updated_at !== null && copy.updated(formatAge(card.updated_at, now, lang))}
        </span>
        {DETAILS[card.module] && (
          <button
            className="cc-link"
            onClick={() => onOpen(card.module)}
            aria-label={`${copy.details}: ${copy.modules[card.module]}`}
          >
            {copy.details}
          </button>
        )}
      </footer>
    </article>
  );
}

function quotaState(quota: AgentQuota): "stale" | "full" | "warn" | "ok" {
  if (quota.stale) return "stale";
  if (quota.used_pct >= QUOTA_EXHAUSTED_PCT) return "full";
  return quota.used_pct >= QUOTA_WARN_PCT ? "warn" : "ok";
}

function QuotaPanel({ data, copy, lang, isDemo, reload }: {
  data: CommandCenterData;
  copy: Copy;
  lang: Lang;
  isDemo: boolean;
  reload: () => void;
}) {
  const now = nowSeconds();
  const [refreshing, setRefreshing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  async function refresh() {
    if (isDemo || refreshing) return;
    setRefreshing(true);
    setFailure(null);
    const result = await settle(invoke<AgentQuota[]>("refresh_codexbar"));
    setRefreshing(false);
    if (result.error || !result.data?.length) setFailure(result.error ?? "missing");
    else reload();
  }
  return (
    <Panel id="cc-quota" title={copy.quotaTitle}>
      {data.quotas.length === 0 && <p className="muted">{copy.quotaEmpty}</p>}
      <ul className="cc-quotas">
        {data.quotas.map((quota) => {
          const state = quotaState(quota);
          return (
            <li key={`${quota.agent}-${quota.window_minutes}`}>
              <div className="cc-row-head">
                <strong>{quota.agent}</strong>
                <span className={`cc-tag quota-${state}`}>{copy.quotaState[state]}</span>
                <span className="cc-num">{Math.round(quota.used_pct)}%</span>
              </div>
              <Meter label={quota.agent} percent={quota.used_pct} tone={`quota-${state}`} />
              <span className="cc-sub">
                {copy.quotaWindow(formatWindow(quota.window_minutes, lang))}
                {" · "}
                {state === "stale" || quota.resets_at === null
                  ? copy.updated(formatAge(quota.updated_at, now, lang))
                  : copy.resets(formatUntil(quota.resets_at, now, lang))}
              </span>
            </li>
          );
        })}
      </ul>
      <p className="muted">{copy.quotaNotice}</p>
      <button className="btn-ghost" disabled={isDemo || refreshing} onClick={refresh}>
        {refreshing ? copy.loading : copy.quotaRefresh}
      </button>
      {failure && <p role="alert">{failure === "missing" ? copy.quotaMissing
        : failure === "busy" ? copy.quotaBusy : copy.errors[failure] ?? copy.errors.unknown}</p>}
    </Panel>
  );
}

function UsagePanel({
  copy,
  isDemo,
  version,
}: {
  copy: Copy;
  isDemo: boolean;
  version: number;
}) {
  const [days, setDays] = useState<7 | 30>(7);
  const [measure, setMeasure] = useState<Measure>("cost");
  const [usage, setUsage] = useState<Loaded<AttributionReport>>({ data: null, error: null });

  useEffect(() => {
    if (isDemo) {
      setUsage({ data: { ...DEMO_ATTRIBUTION, days }, error: null });
      return;
    }
    let isCurrent = true;
    // Keeps showing the same period while it is read again.
    setUsage((shown) => (shown.data?.days === days ? shown : { data: null, error: null }));
    void settle(invoke<AttributionReport>("get_usage_attribution", { days })).then((next) => {
      if (isCurrent) setUsage(next);
    });
    return () => {
      isCurrent = false;
    };
  }, [days, isDemo, version]);

  const report = usage.data;
  const isPriced = report !== null && hasCost(report.by_agent);
  const shown: Measure = isPriced ? measure : "tokens";

  return (
    <Panel id="cc-usage" title={copy.usageTitle}>
      <div className="cc-filters">
        <Toggle
          options={[7, 30] as const}
          value={days}
          label={(n) => copy.days(n)}
          onChange={setDays}
        />
        {isPriced && (
          <Toggle
            options={["cost", "tokens"] as const}
            value={shown}
            label={(m) => copy.measure[m]}
            onChange={setMeasure}
          />
        )}
      </div>
      {usage.error && <p role="alert">{copy.errors[usage.error]}</p>}
      {!report && !usage.error && <p className="muted">{copy.loading}</p>}
      {report && report.total_tokens === 0 && <p className="muted">{copy.usageEmpty}</p>}
      {report && report.total_tokens > 0 && (
        <>
          <p className="cc-total">
            {copy.usageTotal(
              formatTokens(report.total_tokens),
              report.cost_usd === null ? null : formatUsd(report.cost_usd),
            )}
          </p>
          <div className="cc-groups">
            {(["by_project", "by_agent", "by_model"] as const).map((group) => (
              <SliceTable
                key={group}
                title={copy.groups[group]}
                slices={report[group]}
                measure={shown}
                copy={copy}
              />
            ))}
          </div>
          <div className="cc-notes muted">
            {report.cache_read_tokens > 0 && (
              <p>
                {copy.cacheNote(Math.round((report.cache_read_tokens / report.total_tokens) * 100))}
              </p>
            )}
            {report.agents_without_projects.length > 0 && (
              <p>{copy.noProjects(report.agents_without_projects.join(", "))}</p>
            )}
            {isPriced && <p>{copy.estimateNote}</p>}
          </div>
        </>
      )}
    </Panel>
  );
}

function Toggle<T extends string | number>({
  options,
  value,
  label,
  onChange,
}: {
  options: readonly T[];
  value: T;
  label: (option: T) => string;
  onChange: (option: T) => void;
}) {
  return (
    <div className="cc-toggle" role="group">
      {options.map((option) => (
        <button key={option} aria-pressed={option === value} onClick={() => onChange(option)}>
          {label(option)}
        </button>
      ))}
    </div>
  );
}

/** A ranked bar list that is also the table of its values. */
function SliceTable({
  title,
  slices,
  measure,
  copy,
}: {
  title: string;
  slices: Slice[];
  measure: Measure;
  copy: Copy;
}) {
  const nameOf = (slice: Slice) => {
    if (slice.kind === "other") return copy.other(slice.label);
    return slice.kind === "unattributed" ? copy.unattributed : slice.label;
  };
  return (
    <table className="cc-table cc-slices">
      <thead>
        <tr>
          <th scope="col">{title}</th>
          <th scope="col">{copy.measure[measure]}</th>
          <th scope="col">{copy.share}</th>
        </tr>
      </thead>
      <tbody>
        {visibleSlices(slices, measure, MAX_SLICES).map((slice) => {
          const share = measure === "cost" ? slice.cost_share_pct : slice.token_share_pct;
          const cost = slice.cost_usd === null ? "–" : formatUsd(slice.cost_usd);
          const tokens = formatTokens(slice.tokens);
          const name = nameOf(slice);
          return (
            <tr
              key={`${slice.kind}-${slice.label}`}
              className={slice.kind}
              title={`${name}: ${tokens} tokens · ${cost}`}
            >
              <th scope="row">
                <span className="cc-name">{name}</span>
                <span className="cc-track" aria-hidden="true">
                  <span className="cc-fill" style={{ width: `${share ?? 0}%` }} />
                </span>
              </th>
              <td>{measure === "cost" ? cost : tokens}</td>
              <td>{share === null ? "–" : `${Math.round(share)}%`}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
