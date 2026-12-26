import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  blankDraftRow,
  budgetSummaryMode,
  canReloadEditor,
  DEMO_EDITOR,
  draftsToPayload,
  editorErrorMessage,
  editorRowError,
  formatMoney,
  frequencyOptions,
  historyPoints,
  isIsoDate,
  parseBudgetLimit,
  parseEditorError,
  rowsToDrafts,
  statusOptions,
  updateDraftRow,
  validateEditorSave,
  type BudgetStatus,
  type Copy,
  type EditorDraftRow,
  type EditorView,
  type ParsedEditorError,
  type SpendHistory,
  type SpendSummary,
} from "../commandCenter";
import type { Lang } from "../i18n";
import { RenewalWatch } from "./RenewalWatch";
import { Panel, settle } from "./ccShared";

export function SpendPanel({
  lang,
  version,
  spend,
  history,
  budget,
  emptyText,
  copy,
  isDemo,
  onSaved,
}: {
  lang: Lang;
  version: number;
  spend: SpendSummary | null;
  history: SpendHistory;
  budget: BudgetStatus;
  emptyText: string;
  copy: Copy;
  isDemo: boolean;
  onSaved: () => void;
}) {
  return (
    <Panel id="cc-spend" title={copy.spendTitle}>
      {!spend && <p className="muted">{emptyText}</p>}
      {spend && (
        <>
          <p className="cc-total">
            {formatMoney(spend.monthly_aud, "AUD")} <small>{copy.metrics.monthly_aud}</small>
            {" · "}
            {formatMoney(spend.annual_aud, "AUD")} <small>{copy.metrics.annual_aud}</small>
          </p>
          {spend.unconverted > 0 && (
            <p className="muted">{lang === "zh"
                ? `以上僅含可換算的方案。另有 ${spend.unconverted} 項缺少價格或匯率，未計入。`
                : `${spend.unconverted} plans without a price or exchange rate are excluded from these estimates.`}</p>
          )}
          <p className="muted cc-notes">{copy.spendSource[spend.source]}</p>
        </>
      )}
      <RenewalWatch isDemo={isDemo} lang={lang} version={version} onSaved={onSaved} />
      <p className="muted">{lang === "zh"
        ? "編輯只會變更本機紀錄，不會扣款或取消服務。"
        : "Edits update local records only. No charges or cancellations are sent to providers."}</p>
      <details className="cc-bill-detail">
        <summary>{copy.editorTitle}</summary>
        <EditorBlock copy={copy} isDemo={isDemo} onSaved={onSaved} />
      </details>
      <details className="cc-bill-detail">
        <summary>
          {copy.budgetTitle}
          {budget.limit_aud !== null && " · " + formatMoney(budget.limit_aud, "AUD")}
        </summary>
        <BudgetBlock budget={budget} copy={copy} isDemo={isDemo} onSaved={onSaved} />
      </details>
      <details className="cc-bill-detail">
        <summary>{copy.historyTitle}</summary>
        <HistoryBlock history={history} copy={copy} />
      </details>
    </Panel>
  );
}

function BudgetBlock({
  budget,
  copy,
  isDemo,
  onSaved,
}: {
  budget: BudgetStatus;
  copy: Copy;
  isDemo: boolean;
  onSaved: () => void;
}) {
  const [limit, setLimit] = useState(budget.limit_aud?.toString() ?? "");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setLimit(budget.limit_aud?.toString() ?? "");
  }, [budget.limit_aud]);

  const save = async (next: number | null) => {
    setError(null);
    if (isDemo) return;
    const result = await settle(invoke("save_budget_limit", { limitAud: next }));
    if (result.error) setError(copy.errors[result.error] ?? copy.errors.unknown);
    else onSaved();
  };

  const mode = budgetSummaryMode(budget);
  const assessment = budget.assessment;

  return (
    <div className="cc-spend-block">
      {mode === "none" && <p className="muted">{copy.budgetNone}</p>}
      {mode === "needs_list" && budget.limit_aud !== null && (
        <p className="muted">{copy.budgetNeedsList(formatMoney(budget.limit_aud, "AUD"))}</p>
      )}
      {mode === "assessed" && assessment && (
        <p>
          {assessment.state === "over"
            ? copy.budgetOver
            : assessment.state === "close"
              ? copy.budgetClose
              : copy.budgetUsed(
                  Math.round(assessment.used_pct),
                  formatMoney(assessment.limit_aud, "AUD"),
                )}
          {assessment.state !== "ok" && (
            <span className="cc-sub">
              {copy.budgetUsed(
                Math.round(assessment.used_pct),
                formatMoney(assessment.limit_aud, "AUD"),
              )}
            </span>
          )}
          {assessment.at_least && (
            <span className="cc-sub">
              {copy.budgetAtLeast(formatMoney(assessment.spent_aud, "AUD"))}
            </span>
          )}
        </p>
      )}
      <label className="cc-field">
        {copy.budgetTitle}
        <input
          inputMode="decimal"
          value={limit}
          onChange={(event) => {
            setLimit(event.target.value);
            if (error) setError(null);
          }}
        />
      </label>
      <div className="cc-drawer-buttons">
        <button
          className="btn-primary"
          onClick={() => {
            const value = parseBudgetLimit(limit);
            if (value === null) {
              setError(copy.budgetInvalid);
              return;
            }
            void save(value);
          }}
        >
          {copy.budgetSave}
        </button>
        <button className="btn-ghost" onClick={() => void save(null)}>
          {copy.budgetClear}
        </button>
      </div>
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

function HistoryBlock({ history, copy }: { history: SpendHistory; copy: Copy }) {
  const points = historyPoints(history.months, 240, 64);
  return (
    <div className="cc-spend-block">
      {history.months.length === 0 && <p className="muted">{copy.historyEmpty}</p>}
      {history.just_started && history.months.length > 0 && (
        <p className="muted">{copy.historyStarted}</p>
      )}
      {history.months.length > 0 && (
        <>
          <svg
            className="cc-trend"
            viewBox="0 0 240 64"
            role="img"
            aria-label={copy.historyChart}
          >
            <polyline fill="none" stroke="currentColor" strokeWidth="2" points={points} />
          </svg>
          <div className="cc-scroll">
            <table className="cc-table">
              <caption>{copy.historyCaption}</caption>
              <thead>
                <tr>
                  {copy.historyHead.map((head) => (
                    <th key={head}>{head}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {history.months.map((row) => (
                  <tr key={row.month}>
                    <th scope="row">{row.month}</th>
                    <td>{formatMoney(row.subscriptions_aud, "AUD")}</td>
                    <td>{row.unconverted}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </div>
  );
}

function EditorBlock({
  copy,
  isDemo,
  onSaved,
}: {
  copy: Copy;
  isDemo: boolean;
  onSaved: () => void;
}) {
  const [view, setView] = useState<EditorView | null>(isDemo ? DEMO_EDITOR : null);
  const [rows, setRows] = useState<EditorDraftRow[]>(isDemo ? rowsToDrafts(DEMO_EDITOR.rows) : []);
  const [error, setError] = useState<ParsedEditorError | null>(null);
  const [pendingDelete, setPendingDelete] = useState<number | null>(null);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const nextRowKey = useRef(0);

  const load = async () => {
    setError(null);
    setPendingDelete(null);
    setConfirmReplace(false);
    if (isDemo) {
      setView(DEMO_EDITOR);
      setRows(rowsToDrafts(DEMO_EDITOR.rows));
      return;
    }
    try {
      const data = await invoke<EditorView>("get_subscription_editor");
      setView(data);
      setRows(rowsToDrafts(data.rows));
    } catch (thrown) {
      setError(parseEditorError(thrown));
      setView(null);
    }
  };

  useEffect(() => {
    void load();
    // Load once when the panel appears. Demo data never talks to the backend.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isDemo]);

  const update = (index: number, patch: Partial<EditorDraftRow>) => {
    setRows((current) => updateDraftRow(current, index, patch));
    if (error?.code === "invalid" && error.row === index) setError(null);
  };

  const save = async () => {
    const preflight = validateEditorSave(view, rows, confirmReplace);
    if (preflight) {
      setError(preflight);
      return;
    }
    if (!view) return;
    const payload = draftsToPayload(rows);
    if (!payload.ok) {
      setError(payload.error);
      return;
    }
    setError(null);
    if (isDemo) return;
    try {
      const data = await invoke<EditorView>("save_subscriptions", {
        rows: payload.rows,
        fingerprint: view.fingerprint,
        confirmReplaceLedger: confirmReplace,
      });
      setView(data);
      setRows(rowsToDrafts(data.rows));
      setConfirmReplace(false);
      onSaved();
    } catch (thrown) {
      const parsed = parseEditorError(thrown);
      if (parsed.code === "confirm_replace_ledger") {
        setView((current) => (current ? { ...current, replaces_ledger: true } : current));
      }
      setError(parsed);
    }
  };

  const bannerMessage = editorErrorMessage(error, copy);
  const showReload = canReloadEditor(error?.code);
  const needsReplaceConfirm = Boolean(view?.is_draft && view.replaces_ledger);

  return (
    <div className="cc-spend-block">
      {view?.is_draft && <p className="muted">{copy.editorDraft}</p>}
      {needsReplaceConfirm && (
        <div className="cc-editor-notice" role="note">
          <p>{copy.editorReplacesLedger}</p>
          <label className="cc-confirm">
            <input
              type="checkbox"
              checked={confirmReplace}
              onChange={(event) => {
                setConfirmReplace(event.target.checked);
                if (error?.code === "confirm_replace_ledger") setError(null);
              }}
            />
            <span>{copy.editorConfirmReplaceLedger}</span>
          </label>
        </div>
      )}
      {bannerMessage && (
        <div className="cc-editor-alert" role="alert">
          <p>{bannerMessage}</p>
          {showReload && (
            <>
              <p className="muted">{copy.editorReloadNote}</p>
              <div className="cc-drawer-buttons">
                <button className="btn-ghost" onClick={() => void load()}>
                  {copy.editorReload}
                </button>
              </div>
            </>
          )}
        </div>
      )}
      {rows.length === 0 && !bannerMessage && <p className="muted">{copy.editorEmpty}</p>}
      <ul className="cc-editor">
        {rows.map((row, index) => {
          const rowError = editorRowError(error, index, copy);
          const dateValue = isIsoDate(row.renewalDate) ? row.renewalDate : "";
          return (
            <li key={row.key}>
              <label className="cc-field">
                {copy.fieldName}
                <input
                  value={row.name}
                  aria-invalid={rowError?.field === "name" || undefined}
                  onChange={(event) => update(index, { name: event.target.value })}
                />
              </label>
              <label className="cc-field">
                {copy.fieldPrice}
                <input
                  inputMode="decimal"
                  value={row.priceText}
                  aria-invalid={rowError?.field === "price" || undefined}
                  onChange={(event) => update(index, { priceText: event.target.value })}
                />
              </label>
              <label className="cc-field">
                {copy.fieldCurrency}
                <input
                  value={row.currency}
                  maxLength={3}
                  aria-invalid={rowError?.field === "currency" || undefined}
                  onChange={(event) => update(index, { currency: event.target.value })}
                />
              </label>
              <label className="cc-field">
                {copy.fieldFrequency}
                <select
                  value={row.frequency}
                  aria-invalid={rowError?.field === "frequency" || undefined}
                  onChange={(event) => update(index, { frequency: event.target.value })}
                >
                  {frequencyOptions(row.frequency, copy).map((option) => (
                    <option key={option.value || "__empty"} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </select>
              </label>
              <label className="cc-field">
                {copy.fieldRenewal}
                <input
                  type="date"
                  value={dateValue}
                  aria-invalid={rowError?.field === "renewal_date" || undefined}
                  onChange={(event) => update(index, { renewalDate: event.target.value })}
                />
                {row.renewalDate !== "" && !isIsoDate(row.renewalDate) && (
                  <span className="cc-sub">{copy.invalidDateRaw(row.renewalDate)}</span>
                )}
              </label>
              <label className="cc-field">
                {copy.fieldStatus}
                <select
                  value={row.status}
                  aria-invalid={rowError?.field === "status" || undefined}
                  onChange={(event) => update(index, { status: event.target.value })}
                >
                  {statusOptions(row.status, copy).map((option) => (
                    <option key={option.value || "__empty"} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </select>
              </label>
              {rowError && (
                <p className="cc-row-error" role="alert">
                  {rowError.message}
                </p>
              )}
              <div className="cc-drawer-buttons">
                <button className="btn-ghost" onClick={() => setPendingDelete(index)}>
                  {copy.editorDelete}
                </button>
              </div>
              {pendingDelete === index && (
                <div
                  className="cc-confirm-delete"
                  role="alertdialog"
                  aria-label={copy.editorConfirmDelete}
                >
                  <p>{copy.editorConfirmDelete}</p>
                  <div className="cc-drawer-buttons">
                    <button
                      className="btn-primary"
                      onClick={() => {
                        setRows((current) => current.filter((_, i) => i !== index));
                        setPendingDelete(null);
                        setError(null);
                      }}
                    >
                      {copy.editorConfirm}
                    </button>
                    <button className="btn-ghost" onClick={() => setPendingDelete(null)}>
                      {copy.editorCancel}
                    </button>
                  </div>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      <div className="cc-drawer-buttons">
        <button
          className="btn-ghost"
          onClick={() => {
            const key = `new-${nextRowKey.current++}`;
            setRows((current) => [...current, blankDraftRow(key)]);
            if (error?.code === "empty_initial_list") setError(null);
          }}
        >
          {copy.editorAdd}
        </button>
        <button className="btn-primary" onClick={() => void save()} disabled={!view}>
          {copy.editorSave}
        </button>
      </div>
    </div>
  );
}
