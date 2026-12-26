/**
 * Types, copy and view logic for the Mission Control context health panel.
 * The types mirror `src-tauri/src/context_health.rs`.
 */
import type { Lang } from "./i18n";

export const CONTEXT_STATUSES = ["monitoring", "ready", "pending", "blocked"] as const;
export type ContextStatus = (typeof CONTEXT_STATUSES)[number];
export type ContextState = "ok" | "empty" | "stale" | "invalid";

export type ContextSession = {
  project: string;
  worktree: string;
  used: number;
  capacity: number;
  percent: number;
  over_threshold: boolean;
  status: ContextStatus;
  new_worktree: string | null;
  updated_at: string;
  suggest_close: boolean;
};

export type ContextHealthData = {
  state: ContextState;
  updated_at: string | null;
  sessions: ContextSession[];
};

const en = {
  title: "Context health",
  empty: "No context reading yet. The watcher has not written a session file.",
  stale: "This reading is more than 15 minutes old, so it is not treated as current.",
  invalid: "The context health file could not be read.",
  loading: "Loading context health…",
  tokens: "Context tokens",
  capacity: "Capacity",
  percent: "Used",
  thresholdUnder: "Under 50%",
  thresholdOver: "At or over 50%",
  newWorktree: "New worktree",
  oldWindow: "Old window",
  statuses: {
    monitoring: "Monitoring",
    ready: "Ready",
    pending: "Pending",
    blocked: "Blocked",
  } as Record<ContextStatus, string>,
  closeReady: (project: string, worktree: string, next: string) =>
    `Handoff is ready for ${project}. After you confirm there are no running tasks and no unsaved changes, you may close the old window at ${worktree}. Continue in ${next}.`,
  closeWait: "Do not close the old window yet. Wait until handoff is ready.",
  closeStale: "Do not close any window from this old reading.",
};

export type ContextCopy = typeof en;

const zh: ContextCopy = {
  title: "上下文健康",
  empty: "還沒有上下文讀數。監看程式尚未寫入工作階段檔。",
  stale: "這筆讀數已超過 15 分鐘，因此不當成目前狀態。",
  invalid: "無法讀取上下文健康檔。",
  loading: "正在載入上下文健康…",
  tokens: "上下文 token",
  capacity: "容量",
  percent: "已用",
  thresholdUnder: "未達 50%",
  thresholdOver: "已達或超過 50%",
  newWorktree: "新 worktree",
  oldWindow: "舊視窗",
  statuses: {
    monitoring: "監看中",
    ready: "可交接",
    pending: "等待中",
    blocked: "已阻擋",
  },
  closeReady: (project, worktree, next) =>
    `${project} 已完成交接。請先確認沒有進行中的工作、也沒有未儲存的變更，再關閉舊視窗 ${worktree}。請改到 ${next} 繼續。`,
  closeWait: "先不要關閉舊視窗，等到交接完成再說。",
  closeStale: "這是過期讀數，不要依此關閉任何視窗。",
};

export const CONTEXT_COPY: Record<Lang, ContextCopy> = { zh, en };

export function formatTokens(value: number): string {
  return new Intl.NumberFormat("en-US").format(value);
}

export function formatPercent(value: number): string {
  return `${value.toFixed(1)}%`;
}

export function thresholdText(session: ContextSession, lang: Lang): string {
  const copy = CONTEXT_COPY[lang];
  return session.over_threshold ? copy.thresholdOver : copy.thresholdUnder;
}

/** Close advice is only for a live ready handoff, and still asks for a safety check. */
export function closeGuidance(
  session: ContextSession,
  state: ContextState,
  lang: Lang,
): string {
  const copy = CONTEXT_COPY[lang];
  if (state === "stale") return copy.closeStale;
  if (state !== "ok" || !session.suggest_close || !session.new_worktree) return copy.closeWait;
  return copy.closeReady(session.project, session.worktree, session.new_worktree);
}

export const DEMO_CONTEXT_HEALTH: ContextHealthData = {
  state: "ok",
  updated_at: "2026-12-25T03:55:00Z",
  sessions: [
    {
      project: "example-api",
      worktree: "/tmp/example-api-old",
      used: 82000,
      capacity: 200000,
      percent: 41,
      over_threshold: false,
      status: "monitoring",
      new_worktree: null,
      updated_at: "2026-12-25T03:55:00Z",
      suggest_close: false,
    },
    {
      project: "example-web",
      worktree: "/tmp/example-web-old",
      used: 128000,
      capacity: 200000,
      percent: 64,
      over_threshold: true,
      status: "ready",
      new_worktree: "/tmp/example-web-next",
      updated_at: "2026-12-25T03:54:00Z",
      suggest_close: true,
    },
    {
      project: "example-cli",
      worktree: "/tmp/example-cli-old",
      used: 110000,
      capacity: 200000,
      percent: 55,
      over_threshold: true,
      status: "pending",
      new_worktree: "/tmp/example-cli-next",
      updated_at: "2026-12-25T03:53:00Z",
      suggest_close: false,
    },
    {
      project: "example-notes",
      worktree: "/tmp/example-notes-old",
      used: 150000,
      capacity: 200000,
      percent: 75,
      over_threshold: true,
      status: "blocked",
      new_worktree: null,
      updated_at: "2026-12-25T03:52:00Z",
      suggest_close: false,
    },
  ],
};
