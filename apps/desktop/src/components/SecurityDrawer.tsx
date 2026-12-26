import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatAge } from "../commandCenter";
import type { Lang } from "../i18n";
import {
  DEMO_SECURITY,
  groupByLevel,
  levelCount,
  SECURITY_COPY,
  summary,
  type FindingView,
  type SecurityCopy,
  type SettingsPane,
} from "../securityDetail";
import { nowSeconds, settle, useSource } from "./ccShared";

/**
 * Every finding from mac-sentinel's latest scan, worst first. A fix only
 * opens the usual preview; nothing here changes the Mac by itself.
 */
export function SecurityDrawer({
  lang,
  isDemo,
  version,
  canRescan,
  onPreview,
  onClose,
}: {
  lang: Lang;
  isDemo: boolean;
  /** Goes up after an action finishes, so the list is read again. */
  version: number;
  canRescan: boolean;
  onPreview: (actionId: string) => void;
  onClose: () => void;
}) {
  const copy = SECURITY_COPY[lang];
  const dialog = useRef<HTMLDialogElement>(null);
  const detail = useSource("get_security_detail", DEMO_SECURITY, isDemo, version);
  const [settingsFailed, setSettingsFailed] = useState(false);
  const now = nowSeconds();

  useEffect(() => {
    const element = dialog.current;
    if (element && !element.open) element.showModal();
    return () => element?.close();
  }, []);

  const openSettings = async (pane: SettingsPane) => {
    setSettingsFailed(false);
    if (isDemo) return;
    const result = await settle(invoke<null>("open_settings_page", { pane }));
    if (result.error) setSettingsFailed(true);
  };

  const { data } = detail;
  return (
    <dialog
      ref={dialog}
      className="cc-drawer cc-security"
      aria-labelledby="cc-security-title"
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClose={() => {
        if (!dialog.current?.open) onClose();
      }}
    >
      <h3 id="cc-security-title">{copy.title}</h3>
      {isDemo && <p className="cc-demo">{copy.demo}</p>}
      <p className="muted">{copy.intro}</p>

      <div aria-live="polite">
        {detail.isLoading && <p className="muted">{copy.loading}</p>}
        {detail.error && <p role="alert">{copy.loadFailed}</p>}
        {settingsFailed && <p role="alert">{copy.settingsFailed}</p>}
      </div>

      {data && (
        <>
          <p className="cc-sub">
            {[
              data.score !== null && copy.score(Math.round(data.score)),
              copy.scanned(formatAge(data.scanned_at, now, lang)),
              data.deep_scan_at !== null &&
                copy.deepScanned(formatAge(data.deep_scan_at, now, lang)),
            ]
              .filter(Boolean)
              .join(" · ")}
          </p>
          <p>
            <strong>{summary(data, lang)}</strong>
          </p>
          {groupByLevel(data.findings).map(({ level, findings }) => (
            <section key={level} className="cc-finding-group" aria-label={copy.levels[level]}>
              <h4>
                <span className={`cc-level ${level}`}>{copy.levels[level]}</span>{" "}
                <span className="muted">
                  {levelCount(level, findings.length, data.counts, lang)}
                </span>
              </h4>
              {findings.map((finding, index) => (
                <Finding
                  key={`${finding.title}-${index}`}
                  finding={finding}
                  copy={copy}
                  onPreview={onPreview}
                  onSettings={(pane) => void openSettings(pane)}
                />
              ))}
            </section>
          ))}
        </>
      )}

      <div className="cc-drawer-buttons">
        {canRescan && (
          <button className="btn-ghost" onClick={() => onPreview("security.rescan")}>
            {copy.rescan}
          </button>
        )}
        <button className="btn-ghost" onClick={onClose}>
          {copy.close}
        </button>
      </div>
    </dialog>
  );
}

function Finding({
  finding,
  copy,
  onPreview,
  onSettings,
}: {
  finding: FindingView;
  copy: SecurityCopy;
  onPreview: (actionId: string) => void;
  onSettings: (pane: SettingsPane) => void;
}) {
  const { fix } = finding;
  return (
    <article className="cc-finding">
      <p className="cc-sub">
        {copy.kinds[finding.kind]}
        {finding.from_deep_scan && finding.kind !== "deep_scan" && ` · ${copy.fromDeep}`}
      </p>
      <strong className="cc-finding-title">{finding.title}</strong>
      {finding.detail && <code className="cc-finding-detail">{finding.detail}</code>}
      {finding.kind === "secrets" && <p className="muted">{copy.secretHidden}</p>}
      {finding.remediation && (
        <p>
          <span className="muted">{copy.advice}: </span>
          {finding.remediation}
        </p>
      )}
      {fix?.kind === "action" && (
        <button className="btn-primary" onClick={() => onPreview(fix.action_id)}>
          {fix.action_id === "security.patch" ? copy.patchAll : copy.fix}
        </button>
      )}
      {fix?.kind === "settings" && (
        <button className="btn-ghost" onClick={() => onSettings(fix.pane)}>
          {copy.openSettings(copy.panes[fix.pane])}
        </button>
      )}
    </article>
  );
}
