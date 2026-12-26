/**
 * Types, copy and view logic for the security drawer.
 * The types mirror `crates/control/src/security_detail.rs`.
 */
import { DEMO_NOW } from "./commandCenter.ts";
import type { Lang } from "./i18n";

export const LEVELS = ["critical", "high", "medium", "low", "info"] as const;
export type FindingLevel = (typeof LEVELS)[number];
export type FindingKind =
  | "secrets"
  | "network"
  | "eol"
  | "persistence"
  | "updater"
  | "outdated"
  | "posture"
  | "intel"
  | "malware"
  | "deep_scan"
  | "other";
export type SettingsPane = "firewall" | "file_vault" | "airdrop" | "sharing";
export type Fix = { kind: "action"; action_id: string } | { kind: "settings"; pane: SettingsPane };

export type FindingView = {
  level: FindingLevel;
  kind: FindingKind;
  title: string;
  detail: string | null;
  remediation: string | null;
  fix: Fix | null;
  from_deep_scan: boolean;
};

export type LevelCounts = Record<FindingLevel, number>;

export type SecurityDetail = {
  scanned_at: number;
  score: number | null;
  deep_scan_at: number | null;
  /** Worst first. */
  findings: FindingView[];
  /** Left out because the list was too long. */
  hidden: number;
  /** Per level, including what is not shown. */
  counts: LevelCounts;
};

const en = {
  title: "Security findings",
  intro:
    "From mac-sentinel's latest scan. Keys, email addresses and home folders are removed, and nothing here leaves this Mac.",
  score: (score: number) => `Score ${score}/100`,
  scanned: (age: string) => `Scanned ${age}`,
  deepScanned: (age: string) => `deep scan ${age}`,
  empty: "The latest scan found nothing.",
  summary: (critical: number, high: number, total: number) =>
    `${critical} critical, ${high} high, ${total} in total.`,
  hidden: (count: number) => `${count} more not shown.`,
  ofTotal: (shown: number, total: number) => `${shown} of ${total}`,
  fromDeep: "Deep scan",
  advice: "mac-sentinel says",
  secretHidden: "The command line is not shown, because it may still hold part of the secret.",
  fix: "Preview fix",
  patchAll: "Preview security patch",
  openSettings: (pane: string) => `Open ${pane} settings`,
  settingsFailed: "System Settings could not be opened.",
  rescan: "Scan again",
  close: "Close",
  loading: "Reading the latest scan…",
  loadFailed: "The scan could not be read. Is mac-sentinel installed and has it run?",
  demo: "Demo: made-up findings.",
  levels: {
    critical: "Critical",
    high: "High",
    medium: "Medium",
    low: "Low",
    info: "Info",
  } as Record<FindingLevel, string>,
  kinds: {
    secrets: "Exposed secret",
    network: "Network",
    eol: "Unsupported app",
    persistence: "Startup item",
    updater: "Updater",
    outdated: "Outdated",
    posture: "Mac protection",
    intel: "Advisory",
    malware: "Malware check",
    deep_scan: "Deep scan",
    other: "Other",
  } as Record<FindingKind, string>,
  panes: {
    firewall: "Firewall",
    airdrop: "AirDrop",
    sharing: "Sharing",
    file_vault: "FileVault",
  } as Record<SettingsPane, string>,
};

export type SecurityCopy = typeof en;

const zh: SecurityCopy = {
  title: "資安發現",
  intro: "來自 mac-sentinel 最近一次掃描。金鑰、電子郵件與家目錄都已移除，內容不會離開這台 Mac。",
  score: (score) => `分數 ${score}/100`,
  scanned: (age) => `${age}掃描`,
  deepScanned: (age) => `深度掃描 ${age}`,
  empty: "最近一次掃描沒有發現問題。",
  summary: (critical, high, total) => `嚴重 ${critical} 項、高 ${high} 項，共 ${total} 項。`,
  hidden: (count) => `另有 ${count} 項未顯示。`,
  ofTotal: (shown, total) => `${total} 項中的 ${shown} 項`,
  fromDeep: "深度掃描",
  advice: "mac-sentinel 建議",
  secretHidden: "不顯示指令內容，因為裡面可能仍有部分密鑰。",
  fix: "預覽修復",
  patchAll: "預覽安全性修補",
  openSettings: (pane) => `開啟「${pane}」設定`,
  settingsFailed: "無法開啟系統設定。",
  rescan: "重新掃描",
  close: "關閉",
  loading: "正在讀取最近一次掃描…",
  loadFailed: "無法讀取掃描結果。mac-sentinel 是否已安裝並執行過？",
  demo: "示範：虛構的發現。",
  levels: {
    critical: "嚴重",
    high: "高",
    medium: "中",
    low: "低",
    info: "資訊",
  },
  kinds: {
    secrets: "外洩的密鑰",
    network: "網路",
    eol: "已停止支援的 App",
    persistence: "開機啟動項目",
    updater: "更新程式",
    outdated: "版本過舊",
    posture: "Mac 防護",
    intel: "安全公告",
    malware: "惡意程式檢查",
    deep_scan: "深度掃描",
    other: "其他",
  },
  panes: {
    firewall: "防火牆",
    airdrop: "AirDrop",
    sharing: "共享",
    file_vault: "FileVault",
  },
};

export const SECURITY_COPY: Record<Lang, SecurityCopy> = { zh, en };

/** Worst level first; levels without findings are left out. */
export function groupByLevel(findings: FindingView[]) {
  return LEVELS.map((level) => ({
    level,
    findings: findings.filter((finding) => finding.level === level),
  })).filter((group) => group.findings.length > 0);
}

export function summary(detail: SecurityDetail, lang: Lang): string {
  const copy = SECURITY_COPY[lang];
  const { counts, hidden } = detail;
  const total = LEVELS.reduce((sum, level) => sum + counts[level], 0);
  if (total === 0) return copy.empty;
  const text = copy.summary(counts.critical, counts.high, total);
  return hidden > 0 ? `${text} ${copy.hidden(hidden)}` : text;
}

/** "10 of 92" when some of a level is not shown. */
export function levelCount(
  level: FindingLevel,
  shown: number,
  counts: LevelCounts,
  lang: Lang,
): string {
  const total = counts[level];
  return total > shown ? SECURITY_COPY[lang].ofTotal(shown, total) : String(shown);
}

const HOUR = 3600;

/** Matches the security card in `DEMO_CENTER`. */
export const DEMO_SECURITY: SecurityDetail = {
  scanned_at: DEMO_NOW - 2 * HOUR,
  score: 82,
  deep_scan_at: DEMO_NOW - 72 * HOUR,
  hidden: 0,
  counts: { critical: 0, high: 2, medium: 3, low: 0, info: 0 },
  findings: [
    {
      level: "high",
      kind: "intel",
      title: "CVE-2099-0001 in example-ssl",
      detail: "example-ssl, example-curl",
      remediation: "Review the advisory and patch the matched packages.",
      fix: { kind: "action", action_id: "security.patch" },
      from_deep_scan: false,
    },
    {
      level: "high",
      kind: "posture",
      title: "FileVault is off",
      detail: null,
      remediation: "Enable FileVault in System Settings. No disk command is run automatically.",
      fix: { kind: "settings", pane: "file_vault" },
      from_deep_scan: false,
    },
    {
      level: "medium",
      kind: "outdated",
      title: "Outdated brew package example-tool",
      detail: "1.0 -> 1.1",
      remediation: "brew upgrade example-tool",
      fix: { kind: "action", action_id: "security.package.example-tool.upgrade" },
      from_deep_scan: false,
    },
    {
      level: "medium",
      kind: "persistence",
      title: "Broken LaunchAgent com.example.helper",
      detail: "~/bin/example-helper",
      remediation: "Review the plist. System LaunchDaemons are not modified automatically.",
      fix: null,
      from_deep_scan: false,
    },
    {
      level: "medium",
      kind: "deep_scan",
      title: "example-rule · example.dmg",
      detail: "~/Downloads/example.dmg",
      remediation: "Read-only finding. Nothing was deleted or quarantined. Review it by hand.",
      fix: null,
      from_deep_scan: true,
    },
  ],
};
