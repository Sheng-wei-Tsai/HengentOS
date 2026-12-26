import {
  actionTitle,
  formatAge,
  type Copy,
  type ToolStatus,
  type UpdateState,
  type UpdateStatus,
} from "../commandCenter";
import type { Lang } from "../i18n";
import { nowSeconds, Panel, type Source } from "./ccShared";

const TONE: Record<UpdateState, string> = {
  available: "attention",
  current: "ok",
  asks_itself: "unknown",
  not_managed: "unknown",
  unknown: "unknown",
};

type Props = {
  updates: Source<UpdateStatus>;
  copy: Copy;
  lang: Lang;
  isAvailable: (id: string | null) => id is string;
  onPreview: (id: string) => void;
};

/** One button for everything, and one per tool. Each opens a preview first. */
export function UpdatesPanel({ updates, copy, lang, isAvailable, onPreview }: Props) {
  const { data, error } = updates;
  const button = (id: string, label: string, style: string) => (
    <button
      className={style}
      disabled={!isAvailable(id)}
      title={isAvailable(id) ? undefined : copy.unavailable}
      onClick={() => onPreview(id)}
    >
      {label}
    </button>
  );
  const row = (tool: ToolStatus) => (
    <li key={tool.id}>
      <div>
        <strong>{tool.name}</strong>{" "}
        <span className={`cc-tag ${TONE[tool.state]}`}>{copy.updateStates[tool.state]}</span>
        <span className="cc-sub">
          {tool.installed ?? copy.noVersion}
          {tool.latest && ` → ${tool.latest}`}
        </span>
      </div>
      {tool.state !== "current" && isAvailable(tool.action_id) && (
        <button
          className="btn-ghost"
          aria-label={actionTitle(`updates.tool.${tool.name}`, lang)}
          onClick={() => tool.action_id && onPreview(tool.action_id)}
        >
          {copy.update}
        </button>
      )}
    </li>
  );
  return (
    <Panel id="cc-updates" title={copy.updatesTitle}>
      <p className="muted cc-notes">{copy.updatesNote}</p>
      <div className="cc-update-buttons">
        {button("updates.all", copy.updateAll, "btn-primary")}
        {button("updates.agents", copy.updateAgents, "btn-ghost")}
        {button("updates.check", copy.checkUpdates, "btn-ghost")}
      </div>
      {error && <p role="alert">{copy.errors[error]}</p>}
      {!data && !error && <p className="muted">{copy.loading}</p>}
      {data && (
        <>
          {data.tools.length === 0 && <p className="muted">{copy.noTools}</p>}
          <ul className="cc-list">{data.tools.map(row)}</ul>
          {data.packages.length > 0 && (
            <details className="cc-details">
              <summary>{copy.packagesTitle(data.packages.length)}</summary>
              <p className="muted cc-notes">{copy.packagesNote}</p>
              <ul className="cc-list">
                {data.packages.map((entry) => (
                  <li key={entry.name}>
                    <strong>{entry.name}</strong>
                    <span className="cc-num">{`${entry.installed} → ${entry.latest}`}</span>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {data.apps.length > 0 && (
            <details className="cc-details">
              <summary>{copy.appsTitle(data.apps.length)}</summary>
              <ul className="cc-list">
                {data.apps.map((app) => (
                  <li key={app.name}>
                    <strong>{app.name}</strong>
                    <span className="cc-num">{app.version}</span>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {data.list_updated_at !== null && (
            <p className="muted cc-notes">
              {copy.listAge(formatAge(data.list_updated_at, nowSeconds(), lang))}
            </p>
          )}
        </>
      )}
    </Panel>
  );
}
