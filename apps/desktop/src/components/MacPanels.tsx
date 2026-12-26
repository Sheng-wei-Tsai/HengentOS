import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  actionDetail,
  actionGroup,
  actionTitle,
  agentActionId,
  agentText,
  DEMO_MEMORY,
  folderText,
  formatAge,
  formatBytes,
  repoText,
  serviceActionId,
  suggestActions,
  syncState,
  type ActionGroup,
  type AuditEntry,
  type CacheWatch,
  type CommandCenterData,
  type Copy,
  type DevService,
  type LaunchAgent,
  type MemoryNow,
  type SyncStatus,
} from "../commandCenter";
import type { Lang } from "../i18n";
import { Meter, NOTHING, nowSeconds, Panel, settle, type Loaded, type Source } from "./ccShared";

const MEMORY_POLL_MS = 10_000;
const GROUPS: ActionGroup[] = ["security", "updates", "cleanup", "services"];
const SYNC_ICON = { ok: "✓", attention: "!", unknown: "–" };
const PRESSURE_TONE = {
  normal: "ok",
  warning: "attention",
  critical: "critical",
  unknown: "unknown",
} as const;

type Shared = {
  copy: Copy;
  lang: Lang;
  isAvailable: (id: string | null) => id is string;
  onPreview: (id: string) => void;
};

/** Everything that changes something starts here or with a button like these. */
function PreviewButton({
  id,
  label,
  copy,
  lang,
  isAvailable,
  onPreview,
}: Shared & { id: string; label?: string }) {
  const canPreview = isAvailable(id);
  return (
    <button
      className="btn-ghost"
      disabled={!canPreview}
      title={canPreview ? undefined : copy.unavailable}
      aria-label={`${label ?? copy.preview}: ${actionTitle(id, lang)}`}
      onClick={() => onPreview(id)}
    >
      {label ?? copy.preview}
    </button>
  );
}

export function QueuePanel({
  data,
  caches,
  ...shared
}: Shared & { data: CommandCenterData; caches: CacheWatch[] }) {
  const { copy, lang } = shared;
  const suggested = suggestActions(data, caches);
  // The rest have their own buttons next to the thing they change.
  const listed = data.actions.filter((action) => Object.hasOwn(copy.actions, action.id));
  const row = (id: string) => (
    <li key={id}>
      <div>
        <strong>{actionTitle(id, lang)}</strong>
        <span className="cc-sub">{actionDetail(id, lang)}</span>
      </div>
      <PreviewButton id={id} {...shared} />
    </li>
  );
  return (
    <Panel id="cc-actions" title={copy.actionsTitle}>
      <p className="muted cc-notes">{copy.actionsNote}</p>
      {suggested.length === 0 && <p>{copy.queueEmpty}</p>}
      {suggested.map(({ group, ids }) => (
        <div key={group}>
          <h4>{copy.actionGroups[group]}</h4>
          <ul className="cc-list">{ids.map(row)}</ul>
        </div>
      ))}
      <details className="cc-details">
        <summary>{copy.allActions(listed.length)}</summary>
        {GROUPS.map((group) => (
          <div key={group}>
            <h4>{copy.actionGroups[group]}</h4>
            <ul className="cc-list">
              {listed.filter((action) => actionGroup(action) === group).map(({ id }) => row(id))}
            </ul>
          </div>
        ))}
      </details>
      <h4>{copy.recentTitle}</h4>
      {data.recent.length === 0 && <p className="muted cc-notes">{copy.recentEmpty}</p>}
      <ul className="cc-list">
        {data.recent.map((entry) => (
          <RecentRow key={entry.run} entry={entry} copy={copy} lang={lang} />
        ))}
      </ul>
    </Panel>
  );
}

function RecentRow({ entry, copy, lang }: { entry: AuditEntry; copy: Copy; lang: Lang }) {
  const { undo } = entry;
  return (
    <li>
      <div>
        <strong>{actionTitle(entry.action, lang)}</strong>
        <span className="cc-sub">
          {copy.events[entry.event]} · {formatAge(entry.at, nowSeconds(), lang)}
        </span>
        {undo.kind !== "not_needed" && (
          <span className="cc-sub">
            {copy.undo[undo.kind]} {undo.command && <code>{undo.command}</code>}
          </span>
        )}
      </div>
    </li>
  );
}

function useMemory(isDemo: boolean): Loaded<MemoryNow> {
  const [memory, setMemory] = useState<Loaded<MemoryNow>>(NOTHING);
  useEffect(() => {
    if (isDemo) {
      setMemory({ data: DEMO_MEMORY, error: null });
      return;
    }
    let isCurrent = true;
    const read = async () => {
      if (document.hidden) return;
      const next = await settle(invoke<MemoryNow>("get_memory_now"));
      if (isCurrent) setMemory(next);
    };
    setMemory(NOTHING);
    void read();
    const timer = setInterval(() => void read(), MEMORY_POLL_MS);
    return () => {
      isCurrent = false;
      clearInterval(timer);
    };
  }, [isDemo]);
  return memory;
}

export function HealthPanel({
  caches,
  agents,
  services,
  isDemo,
  ...shared
}: Shared & {
  caches: Source<CacheWatch[]>;
  agents: Source<LaunchAgent[]>;
  services: Source<DevService[]>;
  isDemo: boolean;
}) {
  const { copy } = shared;
  const { data: memory, error: memoryError } = useMemory(isDemo);
  const heavy = agents.data?.filter((agent) => agent.heavy) ?? [];
  const others = agents.data?.filter((agent) => !agent.heavy) ?? [];
  // One switch per service: the LaunchAgent one also covers login.
  const otherServices = services.data?.filter(
    (service) => !agents.data?.some((agent) => agent.label === `homebrew.mxcl.${service.name}`),
  );
  return (
    <Panel id="cc-health" title={copy.healthTitle}>
      <div>
        <div className="cc-row-head">
          <strong>{copy.memory}</strong>
          {memory && (
            <span className={`cc-tag ${PRESSURE_TONE[memory.pressure]}`}>
              {copy.pressure[memory.pressure]}
            </span>
          )}
        </div>
        {memory && (
          <>
            <Meter label={copy.memory} percent={(memory.used_gb / memory.total_gb) * 100} />
            <span className="cc-sub">
              {copy.memoryUse(
                memory.used_gb.toFixed(1),
                memory.total_gb.toFixed(0),
                memory.swap_used_gb.toFixed(1),
              )}
            </span>
          </>
        )}
        {memoryError && <p className="muted">{copy.errors[memoryError]}</p>}
        {!memory && !memoryError && <p className="muted">{copy.loading}</p>}
      </div>

      <h4>{copy.cachesTitle}</h4>
      {caches.error && <p className="muted">{copy.errors[caches.error]}</p>}
      {!caches.data && !caches.error && <p className="muted">{copy.loading}</p>}
      <ul className="cc-list">
        {caches.data?.map((cache) => (
          <CacheRow key={cache.id} cache={cache} {...shared} />
        ))}
      </ul>

      <h4>{copy.heavyTitle}</h4>
      <p className="muted cc-notes">{copy.heavyNote}</p>
      {agents.error && <p className="muted">{copy.errors[agents.error]}</p>}
      {agents.data && heavy.length === 0 && <p className="muted">{copy.heavyNone}</p>}
      <AgentList agents={heavy} {...shared} />

      {otherServices && otherServices.length > 0 && (
        <>
          <h4>{copy.servicesTitle}</h4>
          <ul className="cc-list">
            {otherServices.map((service) => (
              <li key={service.name}>
                <div>
                  <strong>{service.name}</strong>
                  <span className="cc-sub">
                    {service.running ? `● ${copy.running}` : `○ ${copy.stopped}`}
                  </span>
                </div>
                <PreviewButton
                  id={serviceActionId(service)}
                  label={service.running ? copy.switchOff : copy.switchOn}
                  {...shared}
                />
              </li>
            ))}
          </ul>
        </>
      )}

      {others.length > 0 && (
        <details className="cc-details">
          <summary>
            {copy.agentsTitle(others.filter((agent) => agent.on).length, others.length)}
          </summary>
          <AgentList agents={others} {...shared} />
        </details>
      )}
    </Panel>
  );
}

function CacheRow({ cache, ...shared }: Shared & { cache: CacheWatch }) {
  const { copy } = shared;
  const name = copy.caches[cache.id];
  return (
    <li>
      <div>
        <strong>{name}</strong>{" "}
        {cache.over_limit && <span className="cc-tag attention">! {copy.overLimit}</span>}
        {cache.bytes !== null && (
          <Meter
            label={name}
            percent={(cache.bytes / cache.limit_bytes) * 100}
            tone={cache.over_limit ? "quota-warn" : undefined}
          />
        )}
        <span className="cc-sub">
          {cache.state === "no_access" && copy.noAccess}
          {cache.state === "missing" && copy.noFolder}
          {cache.bytes !== null &&
            copy.cacheSize(formatBytes(cache.bytes), formatBytes(cache.limit_bytes))}
        </span>
      </div>
      {cache.state !== "missing" && (
        <PreviewButton id={cache.action_id} label={copy.clean} {...shared} />
      )}
    </li>
  );
}

function AgentList({ agents, ...shared }: Shared & { agents: LaunchAgent[] }) {
  const { copy, lang } = shared;
  return (
    <ul className="cc-list">
      {agents.map((agent) => (
        <li key={agent.label}>
          <div>
            <strong>{agent.label}</strong>
            <span className="cc-sub">
              {agent.on ? "●" : "○"} {agentText(agent, lang)}
            </span>
          </div>
          <PreviewButton
            id={agentActionId(agent)}
            label={agent.on ? copy.switchOff : copy.switchOn}
            {...shared}
          />
        </li>
      ))}
    </ul>
  );
}

export function SyncPanel({ sync, ...shared }: Shared & { sync: Source<SyncStatus> }) {
  const { copy, lang } = shared;
  const now = nowSeconds();
  const light = (state: ReturnType<typeof syncState>) => (
    <span className={`cc-light ${state}`} aria-hidden="true">
      {SYNC_ICON[state]}
    </span>
  );
  return (
    <Panel id="cc-sync" title={copy.syncTitle}>
      <p className="muted cc-notes">{copy.syncNote}</p>
      {sync.error && <p className="muted">{copy.errors[sync.error]}</p>}
      {!sync.data && !sync.error && <p className="muted">{copy.loading}</p>}
      <ul className="cc-list">
        {sync.data?.folders.map((folder) => (
          <li key={folder.id}>
            {light(syncState(folder.light))}
            <div>
              <strong>{copy.folders[folder.id]}</strong>
              <span className="cc-sub">{folderText(folder, now, lang)}</span>
            </div>
            {folder.id === "google_drive" && folder.light === "not_running" && (
              <PreviewButton id="sync.google_drive.start" label={copy.open} {...shared} />
            )}
          </li>
        ))}
        {sync.data?.repos.map((repo) => (
          <li key={repo.name}>
            {light(syncState(repo.light))}
            <div>
              <strong>{repo.name}</strong>
              <span className="cc-sub">{repoText(repo, now, lang)}</span>
            </div>
            <PreviewButton id={`sync.${repo.name}.check`} label={copy.check} {...shared} />
            {Boolean(repo.unpushed) && (
              <PreviewButton id={`sync.${repo.name}.push`} label={copy.backUp} {...shared} />
            )}
          </li>
        ))}
      </ul>
    </Panel>
  );
}
