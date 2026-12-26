/**
 * Types, copy, Brisbane-day formatting, and pure view logic for the
 * local-only read-only Creator & Career Daily Command Center panel (#14).
 *
 * Mirrors `apps/desktop/src-tauri/src/creator_daily.rs`.
 * No network calls, no AI, no web exports, no writes to real settings.
 */
import type { Lang } from "./i18n";

export const CREATOR_DAILY_CONTRACT_PATH =
  "~/Library/Application Support/HengentOS/CreatorDaily/today.json";

export const MAX_CREATOR_EVENTS = 200;

export const DAILY_FRESHNESS_STATES = ["current", "stale", "unknown"] as const;
export type DailyFreshness = (typeof DAILY_FRESHNESS_STATES)[number];

export const LOAD_REASONS = [
  "ok",
  "stale_date",
  "not_opted_in",
  "missing",
  "symlink_rejected",
  "oversized",
  "malformed",
  "all_sources_unavailable",
  "sources_incomplete",
  "no_sources",
  "unreadable",
] as const;
export type LoadReason = (typeof LOAD_REASONS)[number];

export const EVENT_KINDS = [
  "post",
  "connection_request",
  "connection",
  "interview",
  "github",
  "invitation_received",
] as const;
export type EventKind = (typeof EVENT_KINDS)[number];

export const SOURCE_STATUSES = ["current", "partial", "unavailable"] as const;
export type SourceStatus = (typeof SOURCE_STATUSES)[number];

export type CreatorEvent = {
  id: string;
  kind: EventKind;
  platform: string;
  title: string;
  url: string;
  at: string;
};

export type CreatorSource = {
  name: string;
  status: SourceStatus;
  detail: string;
};

export type CreatorDailyView = {
  freshness: DailyFreshness;
  reason: LoadReason;
  brisbane_today: string;
  date: string | null;
  generated_at: string | null;
  stale_days: number | null;
  zero_confirmed: boolean;
  events: CreatorEvent[];
  sources: CreatorSource[];
};

export type EventSummary = {
  total: number;
  /** Strictly `interview` events only — never includes LinkedIn/network invites or requests. */
  interviews: number;
  postsAndGithub: number;
  /** Networking activity: `connection_request`, `invitation_received`, and `connection`. */
  networkActivity: number;
  byKind: Record<EventKind, number>;
};

const BRISBANE_OFFSET_MS = 10 * 60 * 60 * 1000;

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

function brisbaneParts(iso: string): {
  year: number;
  month: number;
  day: number;
  hours: number;
  minutes: number;
} | null {
  const normalized = iso.trim().replace(/([+-]\d{2})(\d{2})$/, "$1:$2");
  const ms = Date.parse(normalized);
  if (!Number.isFinite(ms)) return null;
  const shifted = new Date(ms + BRISBANE_OFFSET_MS);
  return {
    year: shifted.getUTCFullYear(),
    month: shifted.getUTCMonth() + 1,
    day: shifted.getUTCDate(),
    hours: shifted.getUTCHours(),
    minutes: shifted.getUTCMinutes(),
  };
}

/** Returns `YYYY-MM-DD` in Australia/Brisbane (UTC+10, no DST). */
export function brisbaneDateOf(iso: string): string | null {
  const p = brisbaneParts(iso);
  if (!p) return null;
  return `${p.year}-${pad2(p.month)}-${pad2(p.day)}`;
}

/** Returns `HH:MM AEST` in Australia/Brisbane (UTC+10, no DST). */
export function formatBrisbaneTime(iso: string): string {
  const p = brisbaneParts(iso);
  if (!p) return "—";
  return `${pad2(p.hours)}:${pad2(p.minutes)} AEST`;
}

/** Returns `YYYY-MM-DD HH:MM AEST` in Australia/Brisbane (UTC+10). */
export function formatBrisbaneStamp(iso: string): string {
  const p = brisbaneParts(iso);
  if (!p) return "—";
  return `${p.year}-${pad2(p.month)}-${pad2(p.day)} ${pad2(p.hours)}:${pad2(p.minutes)} AEST`;
}

export function isSafeHttpUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  if (/[\s\x00-\x1f\x7f]/.test(trimmed)) return false;
  const rest = trimmed.startsWith("https://")
    ? trimmed.slice(8)
    : trimmed.startsWith("http://")
      ? trimmed.slice(7)
      : null;
  if (rest === null) return false;
  const authority = rest.split(/[/?#]/, 1)[0] ?? "";
  return authority.length > 0 && !authority.includes("@");
}

export function unavailableSourceNames(sources: readonly CreatorSource[]): string[] {
  return sources.filter((source) => source.status === "unavailable").map((source) => source.name);
}

export function partialSourceNames(sources: readonly CreatorSource[]): string[] {
  return sources.filter((source) => source.status === "partial").map((source) => source.name);
}

/**
 * Only when freshness is current and every reported source is `current`
 * can a zero count be treated as a confirmed zero.
 */
export function isZeroConfirmed(view: CreatorDailyView): boolean {
  if (view.freshness !== "current" || !view.zero_confirmed || view.sources.length === 0) {
    return false;
  }
  return view.sources.every((source) => source.status === "current");
}

export function formatObservedCount(count: number, zeroConfirmed: boolean): string {
  if (count === 0 && !zeroConfirmed) return "0?";
  return String(count);
}

export function summarizeEvents(events: readonly CreatorEvent[]): EventSummary {
  const byKind: Record<EventKind, number> = {
    post: 0,
    connection_request: 0,
    connection: 0,
    interview: 0,
    github: 0,
    invitation_received: 0,
  };
  for (const event of events) {
    byKind[event.kind] += 1;
  }
  return {
    total: events.length,
    interviews: byKind.interview,
    postsAndGithub: byKind.post + byKind.github,
    networkActivity: byKind.connection_request + byKind.invitation_received + byKind.connection,
    byKind,
  };
}

export function sortEventsNewestFirst(events: readonly CreatorEvent[]): CreatorEvent[] {
  return [...events].sort((a, b) => {
    const ta = Date.parse(a.at.trim().replace(/([+-]\d{2})(\d{2})$/, "$1:$2"));
    const tb = Date.parse(b.at.trim().replace(/([+-]\d{2})(\d{2})$/, "$1:$2"));
    const delta = (Number.isFinite(tb) ? tb : 0) - (Number.isFinite(ta) ? ta : 0);
    return delta !== 0 ? delta : a.id.localeCompare(b.id);
  });
}

export function filterEvents(
  events: readonly CreatorEvent[],
  kind: EventKind | "all",
): CreatorEvent[] {
  const sorted = sortEventsNewestFirst(events);
  return kind === "all" ? sorted : sorted.filter((event) => event.kind === kind);
}

const en = {
  title: "Creator & Career daily",
  localBadge: "Local read-only",
  observedBadge: "Observed only · No forecasts",
  demoBadge: "Synthetic sample",
  contractLabel: "Fixed contract file",
  brisbaneDay: (day: string) => `Brisbane day ${day} (UTC+10)`,
  snapshotMeta: (date: string, generated: string) => `Snapshot ${date} · Generated ${generated}`,
  optInIntro:
    "Reads only the local JSON written by your separate macOS importer. No network requests, no AI, no web exports, and no writes to settings.",
  optInCheck:
    "Allow read-only local load of CreatorDaily/today.json for this session only (not saved to settings)",
  loadButton: "Load daily JSON",
  loading: "Reading local snapshot…",
  reloadButton: "Reload",
  clearButton: "Revoke & clear",
  freshness: {
    current: "Current",
    stale: "Stale",
    unknown: "Unknown",
  } as Record<DailyFreshness, string>,
  staleBanner: (days: number, date: string, today: string) =>
    `Stale snapshot: ${days} Brisbane ${days === 1 ? "day" : "days"} behind (${date} vs Brisbane today ${today}). Shown for reference only.`,
  coverageBanner: (unavailable: string[], partial: string[]) => {
    const parts: string[] = [];
    if (unavailable.length > 0) parts.push(`Unavailable: ${unavailable.join(", ")}`);
    if (partial.length > 0) parts.push(`Partial: ${partial.join(", ")}`);
    return `Incomplete source coverage (${parts.join(" · ")}). Counts reflect available sources only — 0 does not imply a confirmed zero.`;
  },
  reasonCopy: {
    ok: "Today's Brisbane snapshot is current.",
    stale_date: "The local file is from an earlier Brisbane day.",
    not_opted_in: "Status unknown until you explicitly opt in to read the local file.",
    missing: "Status unknown: today.json was not found in the fixed local folder.",
    symlink_rejected: "Status unknown: symlinks are rejected for security.",
    oversized: "Status unknown: file exceeds the 256 KiB safety limit.",
    malformed:
      "Status unknown: file failed contract v1 validation (schema, duplicate IDs, out-of-day event, or safety check).",
    all_sources_unavailable:
      "Status unknown: all sources are unavailable, so zero events cannot be confirmed.",
    sources_incomplete:
      "Status unknown: at least one source is unavailable, so an empty event list is not a confirmed zero.",
    no_sources: "Status unknown: today's file listed no sources and no events.",
    unreadable: "Status unknown: the local file could not be read.",
  } as Record<LoadReason, string>,
  invokeFailed: "Status unknown: desktop IPC could not read the local file.",
  kpiTotal: "Observed events",
  kpiInterviews: "Interview signals (verify source)",
  kpiPublishing: "Posts & GitHub",
  kpiNetwork: "Network requests & connects",
  observedFootnote:
    "Observed local JSON only (no forecasts). Interview signals flag possible interview emails or stage changes — verify with the original source. LinkedIn connection invites (invitation_received) are strictly network-only and counted separately.",
  sourcesHeading: "Importer sources",
  sourcesEmpty: "No sources reported in this file.",
  sourceStatus: {
    current: "Current",
    partial: "Partial",
    unavailable: "Unavailable",
  } as Record<SourceStatus, string>,
  eventsHeading: "Daily timeline",
  eventsCountNote: (shown: number, total: number) =>
    `Showing ${shown} of ${total} (scrollable list, up to ${MAX_CREATOR_EVENTS} events)`,
  eventsEmptyConfirmed: "Confirmed zero observed events across all current sources.",
  eventsEmptyUnconfirmed:
    "No observed events shown here — because source coverage is incomplete, this does not confirm zero.",
  filterAll: "All",
  kinds: {
    post: "Post",
    connection_request: "Sent connect request",
    connection: "New connection",
    interview: "Interview signal (verify)",
    github: "GitHub",
    invitation_received: "Incoming connect invite",
  } as Record<EventKind, string>,
  noUrl: "No reference URL",
};

export type CreatorDailyCopy = typeof en;

const zh: CreatorDailyCopy = {
  title: "Creator & Career 每日動態",
  localBadge: "僅本機唯讀",
  observedBadge: "僅實測資料 · 不做推估",
  demoBadge: "合成範例",
  contractLabel: "固定契約檔案",
  brisbaneDay: (day) => `布里斯本日 ${day}（UTC+10）`,
  snapshotMeta: (date, generated) => `快照日期 ${date} · 產出於 ${generated}`,
  optInIntro:
    "僅唯讀載入您外部 macOS 匯入器寫入的本機 JSON。不連線網路、不呼叫 AI、不匯出至公開網站，也不寫入任何設定檔。",
  optInCheck: "僅於本次工作階段允許唯讀載入本機 CreatorDaily/today.json（不儲存至設定）",
  loadButton: "載入今日資料",
  loading: "正在讀取本機快照…",
  reloadButton: "重新讀取",
  clearButton: "撤回並清除",
  freshness: {
    current: "今日最新",
    stale: "資料過期",
    unknown: "狀態未知",
  },
  staleBanner: (days, date, today) =>
    `資料已過期：落後 ${days} 個布里斯本日（檔案日期 ${date}，布里斯本今日 ${today}），僅供參考。`,
  coverageBanner: (unavailable, partial) => {
    const parts: string[] = [];
    if (unavailable.length > 0) parts.push(`無法取得：${unavailable.join("、")}`);
    if (partial.length > 0) parts.push(`部分資料：${partial.join("、")}`);
    return `來源涵蓋不完整（${parts.join(" · ")}）：數字僅反映已成功匯入之來源，0 或缺項不代表確認無事件。`;
  },
  reasonCopy: {
    ok: "布里斯本今日快照為最新狀態。",
    stale_date: "本機檔案為較早的布里斯本日快照。",
    not_opted_in: "尚未授權讀取本機檔案，目前狀態未知。",
    missing: "狀態未知：固定資料夾中找不到 today.json。",
    symlink_rejected: "狀態未知：基於安全策略，已拒絕符號連結。",
    oversized: "狀態未知：檔案超過 256 KiB 安全大小上限。",
    malformed:
      "狀態未知：檔案未通過契約 v1 驗證（格式、重複事件 ID、跨日事件或安全檢查失敗）。",
    all_sources_unavailable: "狀態未知：所有來源皆無法取得，無法確認今日為 0 筆事件。",
    sources_incomplete: "狀態未知：至少一個來源無法取得，空白清單不代表確認為 0 筆事件。",
    no_sources: "狀態未知：今日快照未列出任何來源，且無事件紀錄。",
    unreadable: "狀態未知：無法讀取本機檔案。",
  },
  invokeFailed: "狀態未知：桌面 IPC 無法讀取本機檔案。",
  kpiTotal: "實測事件總數",
  kpiInterviews: "面試線索（請核對原件）",
  kpiPublishing: "貼文與 GitHub",
  kpiNetwork: "人脈請求／邀請／建立",
  observedFootnote:
    "僅統計本機 JSON 實測事件（不做推估）。「面試線索」代表本機匯入器標記的疑似面試郵件或階段異動，請核對原始來源；LinkedIn 收到人脈邀請（invitation_received）僅屬人脈互動，不計入面試線索。",
  sourcesHeading: "匯入來源狀態",
  sourcesEmpty: "此快照未列出任何來源。",
  sourceStatus: {
    current: "最新",
    partial: "部分",
    unavailable: "無法取得",
  },
  eventsHeading: "當日事件軸",
  eventsCountNote: (shown, total) =>
    `顯示 ${shown} / ${total} 筆（可捲動清單，上限 ${MAX_CREATOR_EVENTS} 筆）`,
  eventsEmptyConfirmed: "所有最新來源皆已確認無實測事件（確認為 0）。",
  eventsEmptyUnconfirmed: "此篩選條件目前無實測事件；因來源涵蓋不完整，這不代表確認為 0。",
  filterAll: "全部",
  kinds: {
    post: "貼文",
    connection_request: "送出人脈請求",
    connection: "已建立人脈",
    interview: "面試線索（需核對）",
    github: "GitHub",
    invitation_received: "收到人脈邀請",
  },
  noUrl: "無參考網址",
};

export const CREATOR_DAILY_COPY: Record<Lang, CreatorDailyCopy> = { zh, en };

/**
 * Deterministic synthetic fixtures for unit tests, demo mode, and visual proofs.
 * Contains zero real accounts, companies, or production records.
 */
export function demoCreatorDaily(
  variant: "current" | "stale" | "unknown" = "current",
): CreatorDailyView {
  if (variant === "unknown") {
    return {
      freshness: "unknown",
      reason: "sources_incomplete",
      brisbane_today: "2026-12-25",
      date: "2026-12-25",
      generated_at: "2026-12-25T11:20:00+10:00",
      stale_days: null,
      zero_confirmed: false,
      events: [],
      sources: [
        {
          name: "LinkedIn",
          status: "current",
          detail: "Synthetic: no LinkedIn events observed",
        },
        {
          name: "Email Triage",
          status: "unavailable",
          detail: "Synthetic: local mailbox importer unavailable",
        },
      ],
    };
  }

  const isStale = variant === "stale";
  const date = isStale ? "2026-12-23" : "2026-12-25";
  const generated_at = isStale ? "2026-12-23T17:45:00+10:00" : "2026-12-25T15:10:00+10:00";

  return {
    freshness: isStale ? "stale" : "current",
    reason: isStale ? "stale_date" : "ok",
    brisbane_today: "2026-12-25",
    date,
    generated_at,
    stale_days: isStale ? 2 : null,
    zero_confirmed: false,
    events: [
      {
        id: "syn-1",
        kind: "interview",
        platform: "Email",
        title: "Possible interview email flagged: Backend Engineer (Northwind Lab) — verify original",
        url: "",
        at: `${date}T14:40:00+10:00`,
      },
      {
        id: "syn-2",
        kind: "github",
        platform: "GitHub",
        title: "Merged PR #142: deterministic parser and contract tests",
        url: "https://example.com/example-org/example-repo/pull/142",
        at: `${date}T13:15:00+10:00`,
      },
      {
        id: "syn-3",
        kind: "post",
        platform: "LinkedIn",
        title: "Published architecture note on local-first desktop IPC safety",
        url: "https://example.com/posts/local-first-ipc",
        at: `${date}T11:30:00+10:00`,
      },
      {
        id: "syn-4",
        kind: "invitation_received",
        platform: "LinkedIn",
        title: "Incoming LinkedIn connection invitation from systems architect",
        url: "",
        at: `${date}T10:05:00+10:00`,
      },
      {
        id: "syn-5",
        kind: "connection",
        platform: "LinkedIn",
        title: "LinkedIn connection accepted with distributed systems engineer",
        url: "",
        at: `${date}T09:20:00+10:00`,
      },
      {
        id: "syn-6",
        kind: "connection_request",
        platform: "LinkedIn",
        title: "Sent LinkedIn connection request after open-source tooling discussion",
        url: "",
        at: `${date}T08:45:00+10:00`,
      },
    ],
    sources: [
      {
        name: "LinkedIn",
        status: "current",
        detail: "Synthetic local import · 4 events",
      },
      {
        name: "GitHub",
        status: "partial",
        detail: "Synthetic local import · public events only",
      },
      {
        name: "Email Triage",
        status: "unavailable",
        detail: "Synthetic: optional local mailbox scan not run",
      },
    ],
  };
}
