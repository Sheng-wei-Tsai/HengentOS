import {
  closeGuidance,
  CONTEXT_COPY,
  formatPercent,
  formatTokens,
  thresholdText,
  type ContextHealthData,
} from "../contextHealth";
import type { Lang } from "../i18n";
import { Meter, type Source } from "./ccShared";

type Props = {
  health: Source<ContextHealthData>;
  lang: Lang;
};

export function ContextHealth({ health, lang }: Props) {
  const copy = CONTEXT_COPY[lang];
  const { data, error, isLoading } = health;

  return (
    <section className="card cc-panel cc-context" aria-labelledby="cc-context-title">
      <h3 id="cc-context-title">{copy.title}</h3>
      {error && <p className="muted">{copy.invalid}</p>}
      {!data && !error && isLoading && <p className="muted">{copy.loading}</p>}
      {data?.state === "empty" && <p className="muted">{copy.empty}</p>}
      {data?.state === "invalid" && <p className="muted">{copy.invalid}</p>}
      {data?.state === "stale" && <p className="cc-context-banner">{copy.stale}</p>}
      {!error && data && (data.state === "ok" || data.state === "stale") && data.sessions.length > 0 && (
        <ul className="cc-context-list">
          {data.sessions.map((session) => (
            <li key={`${session.project}:${session.worktree}`} className="cc-context-card">
              <header>
                <div>
                  <h4>{session.project}</h4>
                  <p className="muted">{session.worktree}</p>
                </div>
                <span className={`cc-context-status is-${session.status}`}>
                  {copy.statuses[session.status]}
                </span>
              </header>
              <dl>
                <div>
                  <dt>{copy.tokens}</dt>
                  <dd>{formatTokens(session.used)}</dd>
                </div>
                <div>
                  <dt>{copy.capacity}</dt>
                  <dd>{formatTokens(session.capacity)}</dd>
                </div>
                <div>
                  <dt>{copy.percent}</dt>
                  <dd>
                    {formatPercent(session.percent)} · {thresholdText(session, lang)}
                  </dd>
                </div>
                {session.new_worktree && (
                  <div>
                    <dt>{copy.newWorktree}</dt>
                    <dd>{session.new_worktree}</dd>
                  </div>
                )}
              </dl>
              <Meter
                label={`${session.project} ${copy.percent}`}
                percent={session.percent}
                tone={session.over_threshold ? "quota-warn" : undefined}
              />
              <p className="cc-context-guide">{closeGuidance(session, data.state, lang)}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
