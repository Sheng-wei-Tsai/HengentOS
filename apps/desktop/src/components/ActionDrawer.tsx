import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  actionDetail,
  actionTitle,
  canApprove,
  demoOutcome,
  demoPreview,
  needsTick,
  type ActionOutcome,
  type ActionPreview,
  type Copy,
  type Undo,
} from "../commandCenter";
import type { Lang } from "../i18n";
import { nowSeconds, settle } from "./ccShared";

type DrawerState =
  | { step: "previewing" }
  | { step: "ready"; preview: ActionPreview }
  | { step: "running"; preview: ActionPreview }
  | { step: "done"; outcome: ActionOutcome }
  | { step: "failed"; error: string };

/** Dry-run preview, then one confirmation, then the result. */
export function ActionDrawer({
  id,
  copy,
  lang,
  isDemo,
  onFinished,
  onClose,
}: {
  id: string;
  copy: Copy;
  lang: Lang;
  isDemo: boolean;
  onFinished: () => void;
  onClose: () => void;
}) {
  const [state, setState] = useState<DrawerState>({ step: "previewing" });
  const [isTicked, setIsTicked] = useState(false);
  const [now, setNow] = useState(nowSeconds);
  const dialog = useRef<HTMLDialogElement>(null);
  // Goes up with every preview and on close, so a late answer is ignored.
  const request = useRef(0);
  const text = copy.drawer;
  const isRunning = state.step === "running";

  const preview = useCallback(async () => {
    const mine = ++request.current;
    setState({ step: "previewing" });
    setIsTicked(false);
    const next = isDemo
      ? { data: demoPreview(id), error: null }
      : await settle(invoke<ActionPreview>("preview_action", { actionId: id }));
    if (mine !== request.current) return;
    setNow(nowSeconds());
    setState(
      next.data
        ? { step: "ready", preview: next.data }
        : { step: "failed", error: next.error ?? "unknown" },
    );
  }, [id, isDemo]);

  useEffect(() => {
    // A modal dialog keeps focus inside and gives it back when closed.
    const element = dialog.current;
    if (element && !element.open) element.showModal();
    void preview();
    const timer = setInterval(() => setNow(nowSeconds()), 1000);
    return () => {
      request.current++;
      clearInterval(timer);
      element?.close();
    };
  }, [preview]);

  const approve = async (ready: ActionPreview) => {
    if (!ready.approval || !canApprove(ready, isTicked, nowSeconds())) return;
    const mine = request.current;
    setState({ step: "running", preview: ready });
    const next = isDemo
      ? { data: demoOutcome(id), error: null }
      : await settle(invoke<ActionOutcome>("approve_action", { token: ready.approval.token, lang }));
    if (mine !== request.current) return;
    setState(
      next.data
        ? { step: "done", outcome: next.data }
        : { step: "failed", error: next.error ?? "unknown" },
    );
    if (next.data && !isDemo) onFinished();
  };

  const shown = state.step === "ready" || state.step === "running" ? state.preview : null;
  const isExpired = shown?.approval != null && now > shown.approval.expires_at && !isRunning;

  return (
    <dialog
      ref={dialog}
      className="cc-drawer"
      aria-labelledby="cc-drawer-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!isRunning) onClose();
      }}
      onClose={() => {
        // The browser may force a dialog shut on repeated Escape.
        if (dialog.current?.open) return;
        if (isRunning) dialog.current?.showModal();
        else onClose();
      }}
    >
      <h3 id="cc-drawer-title">{actionTitle(id, lang)}</h3>
      {isDemo && <p className="cc-demo">{text.demo}</p>}

      <div aria-live="polite">
        {state.step === "previewing" && <p className="muted">{text.previewing}</p>}
        {state.step === "failed" && <p role="alert">{copy.errors[state.error]}</p>}
        {isRunning && <p>{text.running}</p>}
        {state.step === "done" && (
          <>
            <p>
              <strong>
                {state.outcome.success ? text.finished : text.failed(state.outcome.exit_code)}
              </strong>
            </p>
            {state.outcome.success && <p className="muted">{text.recheck}</p>}
            {state.outcome.output.length > 0 && (
              <>
                <h4>{text.output}</h4>
                <pre>{state.outcome.output.join("\n")}</pre>
              </>
            )}
            {state.outcome.truncated && <p className="muted">{text.truncated}</p>}
            <UndoHint undo={state.outcome.undo} copy={copy} />
          </>
        )}
      </div>

      {shown && (
        <>
          <h4>{text.impact}</h4>
          <p>{`${copy.effects[shown.effect]} ${actionDetail(id, lang)}`}</p>
          {shown.notes.map((note) => (
            <p key={note} className="muted">
              {note}
            </p>
          ))}
          {shown.blocked && (
            <p role="alert">
              <strong>{text.blocked}:</strong> {copy.blocked[shown.blocked]}
            </p>
          )}
          {shown.command && (
            <>
              <h4>{text.command}</h4>
              <pre>{shown.command}</pre>
            </>
          )}
          {shown.is_dry_run ? (
            <>
              <h4>{text.dryRun}</h4>
              {shown.plan.length > 0 ? <pre>{shown.plan.join("\n")}</pre> : <p>{text.nothing}</p>}
              {shown.truncated && <p className="muted">{text.truncated}</p>}
            </>
          ) : (
            <p className="muted">{text.noDryRun}</p>
          )}
          {!shown.blocked && <UndoHint undo={shown.undo} copy={copy} />}
          {shown.approval && !isExpired && needsTick(shown) && (
            <label className="cc-confirm">
              <input
                type="checkbox"
                checked={isTicked}
                disabled={isRunning}
                onChange={(event) => setIsTicked(event.target.checked)}
              />
              {text.confirm}
            </label>
          )}
          {isExpired && <p role="alert">{text.expired}</p>}
        </>
      )}

      <div className="cc-drawer-buttons">
        {shown?.approval && !isExpired && (
          <button
            className="btn-primary"
            disabled={isRunning || !canApprove(shown, isTicked, now)}
            onClick={() => void approve(shown)}
          >
            {text.approve}
          </button>
        )}
        {(state.step === "failed" || isExpired) && (
          <button className="btn-primary" onClick={() => void preview()}>
            {text.again}
          </button>
        )}
        <button className="btn-ghost" disabled={isRunning} onClick={onClose}>
          {shown?.approval ? text.cancel : text.close}
        </button>
      </div>
    </dialog>
  );
}

function UndoHint({ undo, copy }: { undo: Undo; copy: Copy }) {
  return (
    <>
      <h4>{copy.drawer.undo}</h4>
      <p>{copy.undo[undo.kind]}</p>
      {undo.command && <pre>{undo.command}</pre>}
    </>
  );
}
