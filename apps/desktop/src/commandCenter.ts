/**
 * Types, copy and view logic for the HengentOS Command Center.
 * The types mirror `crates/control` and `src-tauri/src/command_center.rs`.
 */
import type { Lang } from "./i18n";

export type ModuleId =
  | "security"
  | "ai_usage"
  | "subscriptions"
  | "learning"
  | "career"
  | "workstation"
  | "mailroom";
export type Freshness = "live" | "stale" | "offline" | "planned";
export type Severity = "unknown" | "ok" | "attention" | "critical";
export type Unit = "count" | "percent" | "aud" | "gigabytes" | "days" | "timestamp";
export type Metric = { key: string; value: number; unit: Unit };

export type StatusCard = {
  module: ModuleId;
  freshness: Freshness;
  severity: Severity;
  error: string | null;
  updated_at: number | null;
  metrics: Metric[];
  focus: string | null;
};

export type TodayKind =
  | "security_critical"
  | "followups_due"
  | "interview_prep"
  | "renewals_due"
  | "disk_low"
  | "quota_exhausted"
  | "security_high"
  | "application_gap"
  | "reviews_due"
  | "security_scan_stale"
  | "packages_outdated"
  | "budget_alert";

export type TodayItem = {
  kind: TodayKind;
  module: ModuleId;
  severity: Severity;
  amount: number;
  focus: string | null;
  action_id: string | null;
};

export type AgentQuota = {
  agent: string;
  used_pct: number;
  window_minutes: number;
  resets_at: number | null;
  updated_at: number;
  stale: boolean;
};

export type SpendSummary = {
  source: "local_file" | "life_ops" | "ai_plans";
  updated_at: number;
  active: number;
  monthly_aud: number;
  annual_aud: number;
  unconverted: number;
  payment_failed: number;
  renewals: {
    name: string;
    date: string;
    days_left: number;
    amount: number | null;
    currency: string | null;
  }[];
};

export type MonthRecord = {
  month: string;
  subscriptions_aud: number;
  unconverted: number;
  api_equivalent_usd?: number | null;
};

export type SpendHistory = {
  months: MonthRecord[];
  just_started: boolean;
};

export type BudgetState = "ok" | "close" | "over";
export type BudgetView = {
  limit_aud: number;
  spent_aud: number;
  used_pct: number;
  state: BudgetState;
  at_least: boolean;
};

export type BudgetStatus = {
  limit_aud: number | null;
  assessment: BudgetView | null;
};

export type RowId = string | number;

export const ROW_FIELDS = [
  "name",
  "price",
  "currency",
  "frequency",
  "renewal_date",
  "status",
] as const;
export type RowField = (typeof ROW_FIELDS)[number];

export type EditorRow = {
  id?: RowId | null;
  disk_index?: number | null;
  name: string;
  price: number | null;
  currency: string;
  frequency: string;
  renewalDate: string;
  status: string;
  [extra: string]: unknown;
};

export type EditorDraftRow = {
  /** Stable React list key; never written to disk. */
  key: string;
  id: RowId | null;
  disk_index: number | null;
  name: string;
  priceText: string;
  currency: string;
  frequency: string;
  renewalDate: string;
  status: string;
  extra: Record<string, unknown>;
};

export type EditorView = {
  fingerprint: string;
  is_draft: boolean;
  replaces_ledger: boolean;
  rows: EditorRow[];
};

export const EDITOR_ERROR_CODES = [
  "unreadable",
  "changed",
  "invalid",
  "empty_initial_list",
  "confirm_replace_ledger",
  "write_failed",
  "unknown",
] as const;
export type EditorErrorCode = (typeof EDITOR_ERROR_CODES)[number];

export type ParsedEditorError = {
  code: EditorErrorCode;
  row?: number;
  field?: RowField;
};

export const FREQUENCIES = [
  "daily",
  "weekly",
  "fortnightly",
  "monthly",
  "quarterly",
  "yearly",
] as const;

export const STATUSES = ["active", "paused", "cancelled"] as const;

export type Effect =
  | "refreshes_data"
  | "changes_software"
  | "deletes_cache"
  | "deletes_files"
  | "changes_service"
  | "sends_to_remote"
  | "changes_repo";
export type ActionDescriptor = {
  id: string;
  module: ModuleId;
  effect: Effect;
  available: boolean;
};

export type CommandCenterData = {
  generated_at: number;
  cards: StatusCard[];
  today: TodayItem[];
  /** The agent with the most quota left right now. */
  best_agent: AgentQuota | null;
  quotas: AgentQuota[];
  spend: SpendSummary | null;
  history: SpendHistory;
  budget: BudgetStatus;
  actions: ActionDescriptor[];
  /** Newest first. */
  recent: AuditEntry[];
};

export type Slice = {
  /** "other" is only made here, by `visibleSlices`. */
  kind: "named" | "unattributed" | "other";
  label: string;
  tokens: number;
  token_share_pct: number;
  cost_usd: number | null;
  cost_share_pct: number | null;
};

export type AttributionReport = {
  days: number;
  total_tokens: number;
  cache_read_tokens: number;
  cost_usd: number | null;
  by_project: Slice[];
  by_agent: Slice[];
  by_model: Slice[];
  agents_without_projects: string[];
};

export type DevService = { name: string; running: boolean };
export type LaunchAgent = {
  label: string;
  /** Starts at login. */
  on: boolean;
  /** Known to launchd now. */
  loaded: boolean;
  heavy: boolean;
};

export type MemoryNow = {
  pressure: "normal" | "warning" | "critical" | "unknown";
  used_gb: number;
  total_gb: number;
  swap_used_gb: number;
};

export type CacheWatch = {
  id: "npm" | "uv" | "homebrew" | "trash";
  state: "measured" | "no_access" | "missing";
  bytes: number | null;
  limit_bytes: number;
  over_limit: boolean;
  action_id: string;
};

export type RepoLight = "in_sync" | "drift" | "unknown";
export type RepoSync = {
  name: string;
  light: RepoLight;
  uncommitted: number | null;
  /** This and `behind` are null if it was never compared with the remote. */
  unpushed: number | null;
  behind: number | null;
  checked_at: number | null;
};

export type FolderLight =
  | "up_to_date"
  | "waiting"
  | "running"
  | "not_running"
  | "not_in_cloud"
  | "missing"
  | "unknown";
export type FolderSync = {
  id: "career_icloud" | "google_drive";
  light: FolderLight;
  last_sync: number | null;
  changed_at: number | null;
};
export type SyncStatus = { folders: FolderSync[]; repos: RepoSync[] };

export type UpdateState = "available" | "current" | "asks_itself" | "not_managed" | "unknown";
export type ToolStatus = {
  id: string;
  name: string;
  kind: "agent" | "manager";
  installed: string | null;
  latest: string | null;
  state: UpdateState;
  action_id: string | null;
};
export type UpdateStatus = {
  /** When Homebrew's list was last downloaded. */
  list_updated_at: number | null;
  tools: ToolStatus[];
  packages: { name: string; installed: string; latest: string }[];
  apps: { name: string; version: string }[];
};

export type UndoKind =
  | "not_needed"
  | "run_command"
  | "downloads_again"
  | "reinstall_older"
  | "published"
  | "permanent";
export type Undo = { kind: UndoKind; command: string | null };

export type Blocked =
  | "no_branch"
  | "no_remote"
  | "never_compared"
  | "looks_like_keys"
  | "too_large_to_check"
  | "main_on_other_branch"
  | "main_has_changes"
  | "child_has_changes"
  | "conflicts"
  | "in_both_folders"
  | "skipped_by_policy"
  | "mac_too_busy"
  | "test_tool_missing";

export type AuditEvent = "started" | "succeeded" | "failed" | "timed_out" | "not_started";
export type AuditEntry = { at: number; run: string; action: string; event: AuditEvent; undo: Undo };

export type ActionPreview = {
  action_id: string;
  effect: Effect;
  command: string;
  is_dry_run: boolean;
  plan: string[];
  truncated: boolean;
  /** Extra facts, such as the size of what would be deleted. */
  notes: string[];
  undo: Undo;
  /** Set when it can't be approved until something else is sorted out. */
  blocked: Blocked | null;
  approval: { token: string; expires_at: number } | null;
};

export type ActionOutcome = {
  action_id: string;
  success: boolean;
  exit_code: number | null;
  output: string[];
  truncated: boolean;
  undo: Undo;
};

export type Measure = "cost" | "tokens";

/** Same limits as `crates/control/src/ai_usage.rs`. */
export const QUOTA_WARN_PCT = 80;
export const QUOTA_EXHAUSTED_PCT = 97;

const en = {
  title: "Command Center",
  demo: "Demo data. Every number here is made up.",
  refresh: "Refresh",
  autoRefresh: "Refreshes by itself every 5 min",
  heavyPaused: "Memory is short, so slow checks wait. Refresh reads them anyway.",
  loading: "Loading…",
  retry: "Try again",
  loadFailed: "Could not load the Command Center.",
  todayTitle: "Right now: top 3",
  todayEmpty: "Nothing urgent in the sources that are live.",
  bestAgent: (name: string, left: number) => `Best agent now: ${name}, ${left}% left`,
  noAgent: "No agent has a fresh reading with quota left.",
  modulesTitle: "Modules",
  updated: (age: string) => `Updated ${age}`,
  open: "Open",
  details: "Details",
  preview: "Preview",
  focus: {
    security: "Focus",
    ai_usage: "Fullest",
    subscriptions: "Next",
    learning: "Weakest domain",
    career: "Top missing skill",
    workstation: "Focus",
    mailroom: "Focus",
  } as Record<ModuleId, string>,
  modules: {
    security: "Security",
    ai_usage: "AI quota",
    subscriptions: "Subscriptions",
    learning: "Learning",
    career: "Career",
    workstation: "Workstation",
    mailroom: "Mailroom",
  } as Record<ModuleId, string>,
  freshness: {
    live: "Live",
    stale: "Stale",
    offline: "Offline",
    planned: "Planned",
  } as Record<Freshness, string>,
  severity: {
    unknown: "Unknown",
    ok: "OK",
    attention: "Needs attention",
    critical: "Critical",
  } as Record<Severity, string>,
  offlineHint: {
    security: "No mac-sentinel scan found. Run a scan to fill this card.",
    ai_usage: "Refresh CodexBar to check your available quota.",
    subscriptions: "Add a subscription to forecast recurring charges.",
    learning: "No learning database yet. Run a digest first.",
    career: "Job search data was not found.",
    workstation: "This Mac could not be checked.",
    mailroom: "Email triage and phishing checks come in a later phase.",
  } as Record<ModuleId, string>,
  metrics: {
    score: "Security score",
    critical: "Critical",
    high: "High",
    exposed_secrets: "Exposed secrets",
    posture_failed: "Failed Mac checks",
    patchable: "Patchable",
    deep_scan_at: "Deep scan",
    peak_used_pct: "Highest use",
    agents_exhausted: "At least 97% used",
    agents_reporting: "Agents reporting",
    monthly_aud: "Est. monthly",
    annual_aud: "Est. yearly",
    renewals_7d: "Renewing in 7 days",
    active: "Active",
    unconverted: "Not in total (no rate)",
    payment_failed: "Failed payments",
    budget_used_pct: "Budget used",
    due_now: "Reviews due",
    due_7d: "Due in 7 days",
    streak_days: "Streak",
    open_hints: "Open project hints",
    applied_this_week: "Applied this week",
    weekly_target: "Weekly target",
    followups_due: "Follow-ups due",
    interviews: "Interviews",
    resume_documents: "Résumé versions",
    disk_free_pct: "Disk free",
    disk_free_gb: "Free space",
    outdated_packages: "Outdated packages",
    config_behind: "Config updates",
    config_uncommitted: "Uncommitted config files",
    dev_services_running: "Dev services on",
    launch_agents: "Launch agents",
  } as Record<string, string>,
  today: {
    security_critical: (n) => `Fix ${n} critical security ${n === 1 ? "finding" : "findings"}`,
    followups_due: (n) => `Send ${n} application ${n === 1 ? "follow-up" : "follow-ups"}`,
    interview_prep: (n) => `Prepare for ${n} ${n === 1 ? "interview" : "interviews"}`,
    disk_low: (n) => `Free some disk space (${n}% left)`,
    application_gap: (n, focus) =>
      `Send ${n} more ${n === 1 ? "application" : "applications"} this week` +
      (focus ? `. Most-missed skill: ${focus}` : ""),
    quota_exhausted: (n, focus) =>
      `${focus ?? "An AI plan"} has used ${n}% of its quota. Switch agents`,
    renewals_due: (n) => `Check ${n} ${n === 1 ? "renewal" : "renewals"} due in 7 days`,
    security_high: (n) => `Review ${n} high-severity security ${n === 1 ? "finding" : "findings"}`,
    reviews_due: (n, focus) =>
      `Do ${n} due ${n === 1 ? "review" : "reviews"}` + (focus ? `. Weakest: ${focus}` : ""),
    security_scan_stale: () => "Scan again. The last security scan is old",
    packages_outdated: (n) => `Update ${n} outdated ${n === 1 ? "package" : "packages"}`,
    budget_alert: (n) =>
      n > 100 ? `Monthly forecast is over the limit (${n}%)` : `Monthly forecast is close to the limit (${n}%)`,
  } as Record<TodayKind, (amount: number, focus: string | null) => string>,
  quotaTitle: "CodexBar · Quota used",
  quotaRefresh: "Refresh CodexBar",
  quotaNotice: "Refresh asks CodexBar to contact configured providers. Readings expire after 15 minutes.",
  quotaMissing: "No enabled providers returned quota. Check CodexBar settings.",
  quotaBusy: "CodexBar is already refreshing. Try again shortly.",
  quotaEmpty: "No quota readings yet. Check your providers in CodexBar.",
  quotaWindow: (window: string) => `${window} window`,
  resets: (when: string) => `Resets ${when}`,
  quotaState: { ok: "OK", warn: "Nearly full", full: "≥97% used", stale: "Old reading" },
  usageTitle: "CodexBar · Usage and API estimates",
  days: (n: number) => `${n} days`,
  measure: { cost: "API estimate", tokens: "Tokens" } as Record<Measure, string>,
  groups: { by_project: "By project", by_agent: "By agent", by_model: "By model" },
  share: "Share",
  other: (n: string) => `${n} others`,
  unattributed: "Unattributed",
  usageTotal: (tokens: string, cost: string | null) =>
    cost ? `${tokens} tokens · ${cost} at API prices` : `${tokens} tokens`,
  cacheNote: (pct: number) => `${pct}% of tokens are cache reads, which are billed at a lower rate.`,
  noProjects: (agents: string) => `No project data from: ${agents}.`,
  usageEmpty: "No usage in this period.",
  spendTitle: "Subscription forecast",
  spendSource: {
    local_file: "From subscriptions.json",
    life_ops: "From Life Ops and local reconciliation",
    ai_plans: "AI plan fees only",
  },
  renewalsEmpty: "No upcoming renewals in the next 7 days.",
  inDays: (n: number) => (n <= 0 ? "today" : n === 1 ? "tomorrow" : `in ${n} days`),
  editorTitle: "Edit subscriptions",
  editorDraft: "This local list is a draft. Edits only change your forecast.",
  editorReplacesLedger:
    "The life-ops ledger is opted in. Saving this list will replace it as the subscription source.",
  editorConfirmReplaceLedger: "I understand this list will replace the life-ops ledger as the source.",
  editorConfirmReplaceRequired:
    "Confirm replacing the life-ops ledger before saving this list for the first time.",
  editorEmptyInitial: "Add at least one subscription before creating subscriptions.json.",
  editorUnreadable: "subscriptions.json could not be read, so it will not be overwritten.",
  editorChanged: "The file changed on disk. Reload before saving.",
  editorReload: "Reload from disk",
  editorReloadNote: "Reloading discards any unsaved edits.",
  editorInvalid: "Check the highlighted row before saving.",
  editorFieldInvalid: (field: string) => `Check ${field} on this row.`,
  editorSave: "Save subscriptions",
  editorAdd: "Add subscription",
  editorDelete: "Delete",
  editorPause: "Pause",
  editorResume: "Resume",
  editorConfirmDelete: "Delete this subscription? This cannot be undone from here.",
  editorConfirm: "Delete",
  editorCancel: "Cancel",
  editorEmpty: "No subscriptions yet.",
  fieldName: "Name",
  fieldPrice: "Price",
  fieldCurrency: "Currency",
  fieldFrequency: "Frequency",
  fieldRenewal: "Renewal date",
  fieldStatus: "Status",
  rowFields: {
    name: "Name",
    price: "Price",
    currency: "Currency",
    frequency: "Frequency",
    renewal_date: "Renewal date",
    status: "Status",
  } as Record<RowField, string>,
  unknownOption: (value: string) => (value ? `Unknown (${value})` : "Unknown"),
  invalidDateRaw: (value: string) => `Saved as "${value}"`,
  frequencies: {
    daily: "Daily",
    weekly: "Weekly",
    fortnightly: "Fortnightly",
    monthly: "Monthly",
    quarterly: "Quarterly",
    yearly: "Yearly",
  } as Record<(typeof FREQUENCIES)[number], string>,
  statuses: { active: "Active", paused: "Paused", cancelled: "Cancelled" } as Record<
    (typeof STATUSES)[number],
    string
  >,
  historyTitle: "Monthly forecasts",
  historyStarted: "History has just started. Earlier months are not filled in.",
  historyEmpty: "No monthly record yet.",
  historyCaption: "Monthly rates from subscription records, in AUD.",
  historyHead: ["Month", "Forecast", "Unconverted"],
  historyChart: "Monthly subscription forecast",
  budgetTitle: "Monthly budget · forecast",
  budgetNone: "No monthly limit set.",
  budgetNeedsList: (limit: string) =>
    `Saved limit: ${limit}. Save a subscription list to turn on the budget alert.`,
  budgetInvalid: "Enter a valid monthly limit, or use Clear limit.",
  budgetSave: "Save limit",
  budgetClear: "Clear limit",
  budgetClose: "Close to the limit",
  budgetOver: "Over the limit",
  budgetAtLeast: (amount: string) => `The total is at least ${amount}.`,
  budgetUsed: (pct: number, limit: string) => `${pct}% of ${limit}`,
  estimateNote: "API pricing estimates are excluded from paid invoices and subscription forecasts.",
  healthTitle: "Mac health",
  memory: "Memory pressure",
  pressure: { normal: "Normal", warning: "High", critical: "Critical", unknown: "Unknown" } as Record<
    MemoryNow["pressure"],
    string
  >,
  memoryUse: (used: string, total: string, swap: string) =>
    `${used} of ${total} GB used · ${swap} GB swap`,
  cachesTitle: "Caches and Trash",
  caches: {
    npm: "npm cache",
    uv: "uv cache",
    homebrew: "Homebrew cache",
    trash: "Trash",
  } as Record<CacheWatch["id"], string>,
  cacheSize: (size: string, limit: string) => `${size} · clean up above ${limit}`,
  overLimit: "Over the limit",
  noAccess:
    "macOS doesn't let this app look inside. Allow Full Disk Access in System Settings to see its size.",
  noFolder: "Nothing here.",
  clean: "Clean up",
  heavyTitle: "Heavy daemons, on demand",
  heavyNote:
    "Off stops a daemon and keeps it from starting at login. Its file moves to LaunchAgents-disabled.",
  heavyNone: "None of the heavy daemons is installed.",
  servicesTitle: "Other dev services",
  running: "Running",
  stopped: "Stopped",
  agentsTitle: (on: number, total: number) => `Other LaunchAgents (${on} of ${total} on)`,
  agentOn: "On",
  agentOff: "Off",
  onNotLoaded: "On at login, not loaded now",
  offStillLoaded: "Off at login, still loaded now",
  turnOn: (name: string) => `Turn on ${name}`,
  turnOff: (name: string) => `Turn off ${name}`,
  switchOn: "Turn on",
  switchOff: "Turn off",
  startService: (name: string) => `Start ${name}`,
  upgradePackage: (name: string) => `Upgrade ${name}`,
  upgradePackageDetail:
    "Upgrades this one Homebrew formula, and whatever it needs, to the newest version.",
  stopService: (name: string) => `Stop ${name}`,
  updatesTitle: "Software updates",
  updatesNote:
    "Covers AI agents, Homebrew, mise and uv. You see the full list before anything runs.",
  updateAll: "Update everything",
  updateAgents: "Agents only",
  checkUpdates: "Check for new versions",
  update: "Update",
  updateTool: (name: string) => `Update ${name}`,
  updateToolDetail: "Updates this one tool, the way it was installed.",
  updateStates: {
    available: "Update available",
    current: "Up to date",
    asks_itself: "Finds out when it updates",
    not_managed: "Update it where you installed it",
    unknown: "Unknown",
  } as Record<UpdateState, string>,
  noVersion: "version unknown",
  noTools: "No AI agents found.",
  listAge: (age: string) => `Homebrew's list is from ${age}.`,
  packagesTitle: (n: number) => `Other Homebrew packages (${n})`,
  packagesNote: "Update everything skips apps that need your password or update themselves.",
  appsTitle: (n: number) => `Desktop apps that update themselves (${n})`,
  actionsTitle: "Safe action queue",
  actionsNote: "Preview, then confirm. Each run is written to a log on this Mac.",
  queueEmpty: "Nothing needs doing.",
  actionGroups: {
    security: "Security",
    updates: "Updates",
    cleanup: "Cleanup",
    services: "Services",
  } as Record<ActionGroup, string>,
  allActions: (n: number) => `All actions (${n})`,
  recentTitle: "Recent activity",
  recentEmpty: "Nothing has run yet.",
  events: {
    started: "Started, end unknown",
    succeeded: "Done",
    failed: "Failed",
    timed_out: "Stopped, took too long",
    not_started: "Did not start",
  } as Record<AuditEvent, string>,
  unavailable: "Tool not installed",
  effects: {
    refreshes_data: "Reads only.",
    changes_software: "Changes installed software.",
    deletes_cache: "Deletes cached files.",
    deletes_files: "Deletes files for good.",
    changes_service: "Starts or stops something on this Mac.",
    sends_to_remote: "Sends commits to GitHub.",
    changes_repo: "Changes the main branch of a repo on this Mac.",
  } as Record<Effect, string>,
  undo: {
    not_needed: "Nothing to undo.",
    run_command: "To undo it, run:",
    downloads_again: "No undo needed. Tools download these files again when they need them.",
    reinstall_older: "To undo it, install the older version again by hand.",
    published: "Can't be fully undone. Others may already have what was sent.",
    permanent: "Can't be undone.",
  } as Record<UndoKind, string>,
  blocked: {
    no_branch: "No branch is checked out.",
    no_remote: "This repo has no remote called origin.",
    never_compared: "Check this repo for updates first. Until then, every commit looks unsent.",
    looks_like_keys: "The commits seem to contain keys or tokens. Take them out before you send.",
    too_large_to_check: "Too much to check for keys. Push it yourself.",
    main_on_other_branch: "The main checkout is on another branch.",
    main_has_changes: "The main checkout has uncommitted changes.",
    child_has_changes: "This worktree has uncommitted changes, which the merge would lose.",
    conflicts: "It conflicts with the main branch.",
    in_both_folders: "The agent's file is in both folders. Remove one by hand.",
    skipped_by_policy: "mac-sentinel's upgrade policy skips this package. Change the policy to upgrade it here.",
    mac_too_busy: "This Mac is short of memory, too hot or low on battery. Try again later.",
    test_tool_missing: "This project has tests, but the tool that runs them isn't installed.",
  } as Record<Blocked, string>,
  actions: {
    "security.rescan": { title: "Run a security scan", detail: "mac-sentinel checks this Mac again." },
    "security.patch": {
      title: "Patch vulnerable packages",
      detail: "Upgrades only packages with a known fix.",
    },
    "workstation.upgrade": {
      title: "Update outdated packages",
      detail: "Homebrew and mise, through mac-sentinel. The preview lists every update.",
    },
    "updates.check": {
      title: "Check for new versions",
      detail: "Downloads Homebrew's latest list. Installs nothing.",
    },
    "updates.all": {
      title: "Update everything",
      detail: "AI agents, Homebrew, mise and uv. If one fails, the rest still update.",
    },
    "updates.agents": {
      title: "Update all AI agents",
      detail: "Each agent in the way it was installed. If one fails, the rest still update.",
    },
    "workstation.brew_cleanup": {
      title: "Clean Homebrew caches",
      detail: "Removes old versions and downloads.",
    },
    "workstation.npm_cache_clean": {
      title: "Clean the npm cache",
      detail: "Removes every cached npm package.",
    },
    "workstation.uv_cache_prune": {
      title: "Clean the uv cache",
      detail: "Removes unused Python package files.",
    },
    "workstation.pnpm_store_prune": {
      title: "Clean the pnpm store",
      detail: "Removes packages no project uses.",
    },
    "workstation.trash_empty": {
      title: "Empty the Trash",
      detail: "Finder does it, so macOS may ask for permission the first time.",
    },
    "workstation.service.watchman.stop": {
      title: "Stop watchman",
      detail: "Frees memory. Tools that need it start it again.",
    },
    "sync.google_drive.start": {
      title: "Open Google Drive",
      detail: "It syncs while it is running.",
    },
  } as Record<string, { title: string; detail: string }>,
  mergeDetail: "Runs the project's tests first and merges only if they pass. Then it removes the worktree and its branch.",
  pushDetail: "The main branch goes to a separate backup branch. Nothing is overwritten.",
  checkDetail: "Downloads what is new from GitHub without changing your files.",
  syncTitle: "Sync",
  syncNote: "As of the last check. Nothing is sent until you confirm it.",
  folders: {
    career_icloud: "Career folder (iCloud)",
    google_drive: "Google Drive",
  } as Record<FolderSync["id"], string>,
  folderLights: {
    up_to_date: "Up to date",
    waiting: "Changed since the last sync",
    running: "Running. It doesn't report a sync time",
    not_running: "Not running, so nothing syncs",
    not_in_cloud: "Not in iCloud. Desktop & Documents sync is off",
    missing: "Not set up on this Mac",
    unknown: "Sync state unknown",
  } as Record<FolderLight, string>,
  lastSync: (age: string) => `last sync ${age}`,
  inSync: "In sync",
  neverCompared: "Never compared with GitHub",
  uncommitted: (n: number) => `${n} uncommitted ${n === 1 ? "file" : "files"}`,
  unpushed: (n: number) => `${n} unpushed ${n === 1 ? "commit" : "commits"}`,
  behind: (n: number) => `${n} ${n === 1 ? "update" : "updates"} to pull`,
  checked: (age: string) => `checked ${age}`,
  checkRepo: (name: string) => `Check ${name} for updates`,
  pushRepo: (name: string) => `Back up ${name} to GitHub`,
  mergeChild: (child: string, repo: string) => `Merge ${child} into ${repo}`,
  check: "Check",
  backUp: "Back up",
  drawer: {
    previewing: "Preparing the preview. Nothing is being changed…",
    command: "This will run",
    dryRun: "Dry-run result",
    noDryRun: "This tool has no dry run. The command above is exactly what will run.",
    nothing: "Nothing to do.",
    impact: "What it does",
    undo: "Undo",
    blocked: "Can't run yet",
    truncated: "The list is longer than shown here.",
    confirm: "I understand this can't be undone.",
    approve: "Confirm and run",
    cancel: "Cancel",
    close: "Close",
    running: "Confirm in the macOS dialog. It runs only after you do, so leave the app open…",
    finished: "The command finished.",
    recheck: "This doesn't prove every step worked. Scan or refresh to confirm.",
    failed: (code: number | null) =>
      code === null ? "The command was stopped." : `The command failed (exit code ${code}).`,
    output: "Output",
    again: "Preview again",
    expired: "This preview has expired. Preview again before you run it.",
    demo: "Demo: nothing runs on any computer.",
  },
  errors: {
    missing: "Source not found.",
    unreadable: "The source could not be read.",
    timed_out: "It took too long and was stopped.",
    planned: "Not built yet.",
    unknown_action: "This action is not on the allowed list.",
    unavailable: "The tool this action needs is not installed.",
    preview_failed: "The preview failed, so nothing can run.",
    not_previewed: "Preview this action first. Each approval works once.",
    expired: "The preview expired. Nothing ran.",
    plan_changed: "The plan changed after the preview. Nothing ran. Preview again.",
    declined: "Cancelled in the macOS dialog. Nothing ran.",
    busy: "Another action is still running.",
    mac_too_busy: "This Mac became too busy, too hot or low on battery. Nothing ran.",
    audit_failed: "The audit log could not be written, so nothing ran.",
    not_started: "The command could not start.",
    changed: "The file changed on disk. Reload before saving.",
    invalid: "Check the name, price, currency, frequency and renewal date.",
    empty_initial_list: "Add at least one subscription before creating subscriptions.json.",
    confirm_replace_ledger:
      "Confirm replacing the life-ops ledger before saving this list for the first time.",
    write_failed: "The file could not be written.",
    unknown_place: "This project, course or worktree is no longer there. Refresh.",
    not_in_orca: "Orca is not running, or doesn't have this folder.",
    open_failed: "It could not be opened.",
    unknown: "Something went wrong.",
  } as Record<string, string>,
};

const zh: typeof en = {
  title: "指揮中心",
  demo: "示範資料，所有數字都是虛構的。",
  refresh: "重新整理",
  autoRefresh: "每 5 分鐘自動更新",
  heavyPaused: "記憶體不足，較慢的檢查暫緩。按重新整理仍會讀取。",
  loading: "載入中…",
  retry: "再試一次",
  loadFailed: "無法載入指揮中心。",
  todayTitle: "現在最重要的三件事",
  todayEmpty: "目前有效的資料來源中，沒有緊急事項。",
  bestAgent: (name, left) => `目前最適合的 Agent：${name}，剩 ${left}%`,
  noAgent: "目前沒有 Agent 有最新讀數且仍有配額。",
  modulesTitle: "模組",
  updated: (age) => `${age}更新`,
  open: "開啟",
  details: "詳情",
  preview: "預覽",
  focus: {
    security: "重點",
    ai_usage: "用量最高",
    subscriptions: "下一筆",
    learning: "最弱領域",
    career: "最常缺的技能",
    workstation: "重點",
    mailroom: "重點",
  },
  modules: {
    security: "資安",
    ai_usage: "AI 配額",
    subscriptions: "訂閱帳單",
    learning: "學習",
    career: "求職",
    workstation: "工作站",
    mailroom: "郵件",
  },
  freshness: { live: "即時", stale: "過期", offline: "離線", planned: "規劃中" },
  severity: { unknown: "未知", ok: "正常", attention: "需留意", critical: "緊急" },
  offlineHint: {
    security: "找不到 mac-sentinel 掃描結果，請先執行一次掃描。",
    ai_usage: "請更新 CodexBar 讀取可用額度。",
    subscriptions: "請在編輯器新增訂閱，以預估定期費用。",
    learning: "還沒有學習資料庫，請先執行一次 digest。",
    career: "找不到求職資料。",
    workstation: "無法檢查這台 Mac。",
    mailroom: "郵件分類與釣魚偵測將在之後的階段加入。",
  },
  metrics: {
    score: "資安分數",
    critical: "緊急",
    high: "高風險",
    exposed_secrets: "外洩金鑰",
    posture_failed: "未通過的系統檢查",
    patchable: "可修補",
    deep_scan_at: "深度掃描",
    peak_used_pct: "最高用量",
    agents_exhausted: "已使用至少 97%",
    agents_reporting: "回報中的 Agent",
    monthly_aud: "預估每月",
    annual_aud: "預估每年",
    renewals_7d: "7 天內續訂",
    active: "使用中",
    unconverted: "未計入（無匯率）",
    payment_failed: "付款失敗",
    budget_used_pct: "預算用量",
    due_now: "待複習",
    due_7d: "7 天內到期",
    streak_days: "連續天數",
    open_hints: "未處理的專案提示",
    applied_this_week: "本週已投",
    weekly_target: "每週目標",
    followups_due: "待跟進",
    interviews: "面試",
    resume_documents: "履歷版本",
    disk_free_pct: "磁碟剩餘",
    disk_free_gb: "可用空間",
    outdated_packages: "待更新套件",
    config_behind: "設定檔更新",
    config_uncommitted: "未提交的設定檔",
    dev_services_running: "執行中的開發服務",
    launch_agents: "背景啟動項目",
  },
  today: {
    security_critical: (n) => `修復 ${n} 個緊急資安問題`,
    followups_due: (n) => `跟進 ${n} 份求職申請`,
    interview_prep: (n) => `準備 ${n} 場面試`,
    disk_low: (n) => `清出磁碟空間（剩 ${n}%）`,
    application_gap: (n, focus) =>
      `本週再投 ${n} 份履歷` + (focus ? `，最常缺的技能：${focus}` : ""),
    quota_exhausted: (n, focus) => `${focus ?? "某個 AI 方案"} 配額已用 ${n}%，請改用其他 Agent`,
    renewals_due: (n) => `檢查 7 天內續訂的 ${n} 項訂閱`,
    security_high: (n) => `檢視 ${n} 個高風險資安問題`,
    reviews_due: (n, focus) => `完成 ${n} 項到期複習` + (focus ? `，最弱：${focus}` : ""),
    security_scan_stale: () => "重新掃描，上次資安掃描已過期",
    packages_outdated: (n) => `更新 ${n} 個過期套件`,
    budget_alert: (n) => (n > 100 ? `預估月費已超過上限（${n}%）` : `預估月費接近上限（${n}%）`),
  },
  quotaTitle: "CodexBar · 已用額度",
  quotaRefresh: "更新 CodexBar 額度",
  quotaNotice: "更新時 CodexBar 會向已設定的服務查詢。讀數超過 15 分鐘就會標為過期。",
  quotaMissing: "未取得可用額度，請檢查 CodexBar 的服務設定。",
  quotaBusy: "CodexBar 正在更新，請稍後再試。",
  quotaEmpty: "目前沒有額度紀錄，請先確認 CodexBar 的服務設定。",
  quotaWindow: (window) => `${window}週期`,
  resets: (when) => `${when}重置`,
  quotaState: { ok: "正常", warn: "快用完", full: "已用 ≥97%", stale: "舊讀數" },
  usageTitle: "CodexBar · 用量與 API 估算",
  days: (n) => `${n} 天`,
  measure: { cost: "API 估算", tokens: "Token" },
  groups: { by_project: "依專案", by_agent: "依 Agent", by_model: "依模型" },
  share: "占比",
  other: (n) => `其他 ${n} 項`,
  unattributed: "未歸因",
  usageTotal: (tokens, cost) =>
    cost ? `${tokens} tokens · 按 API 定價 ${cost}` : `${tokens} tokens`,
  cacheNote: (pct) => `${pct}% 的 token 是快取讀取，計費較低。`,
  noProjects: (agents) => `沒有專案資料：${agents}。`,
  usageEmpty: "這段期間沒有用量。",
  spendTitle: "訂閱費用預估",
  spendSource: {
    local_file: "來自 subscriptions.json",
    life_ops: "來自 Life Ops 帳本與本機核對資料",
    ai_plans: "僅含 AI 方案費用",
  },
  renewalsEmpty: "未來 7 天內沒有已知的續訂項目。",
  inDays: (n) => (n <= 0 ? "今天" : n === 1 ? "明天" : `${n} 天後`),
  editorTitle: "編輯訂閱",
  editorDraft: "這份本機清單仍是草稿，編輯只會影響費用預估。",
  editorReplacesLedger: "目前有啟用 life-ops 帳本。儲存這份清單後，會改以這份清單作為訂閱來源。",
  editorConfirmReplaceLedger: "我了解這份清單會取代 life-ops 帳本作為訂閱來源。",
  editorConfirmReplaceRequired: "首次儲存前，請先確認要以這份清單取代 life-ops 帳本。",
  editorEmptyInitial: "建立 subscriptions.json 前，請先至少新增一筆訂閱。",
  editorUnreadable: "無法讀取 subscriptions.json，因此不會覆寫。",
  editorChanged: "檔案已在磁碟上變更，請重新載入後再儲存。",
  editorReload: "從磁碟重新載入",
  editorReloadNote: "重新載入會捨棄尚未儲存的修改。",
  editorInvalid: "儲存前請檢查標示錯誤的那一列。",
  editorFieldInvalid: (field) => `請檢查這一列的「${field}」。`,
  editorSave: "儲存訂閱",
  editorAdd: "新增訂閱",
  editorDelete: "刪除",
  editorPause: "暫停",
  editorResume: "恢復",
  editorConfirmDelete: "要刪除這筆訂閱嗎？這裡無法復原。",
  editorConfirm: "刪除",
  editorCancel: "取消",
  editorEmpty: "還沒有訂閱。",
  fieldName: "名稱",
  fieldPrice: "價格",
  fieldCurrency: "幣別",
  fieldFrequency: "週期",
  fieldRenewal: "續訂日期",
  fieldStatus: "狀態",
  rowFields: {
    name: "名稱",
    price: "價格",
    currency: "幣別",
    frequency: "週期",
    renewal_date: "續訂日期",
    status: "狀態",
  },
  unknownOption: (value) => (value ? `不明（${value}）` : "不明"),
  invalidDateRaw: (value) => `目前儲存為「${value}」`,
  frequencies: {
    daily: "每日",
    weekly: "每週",
    fortnightly: "每兩週",
    monthly: "每月",
    quarterly: "每季",
    yearly: "每年",
  },
  statuses: { active: "使用中", paused: "已暫停", cancelled: "已取消" },
  historyTitle: "每月預估紀錄",
  historyStarted: "紀錄剛開始，不會補上先前的月份。",
  historyEmpty: "還沒有月份紀錄。",
  historyCaption: "依訂閱清單換算的每月費用，以澳幣計。",
  historyHead: ["月份", "預估月費", "未換算"],
  historyChart: "每月訂閱預估",
  budgetTitle: "預估月費上限",
  budgetNone: "尚未設定每月上限。",
  budgetNeedsList: (limit) => `已儲存上限：${limit}。儲存訂閱清單後才會啟用預算提醒。`,
  budgetInvalid: "請輸入有效的每月上限，或按「清除上限」。",
  budgetSave: "儲存上限",
  budgetClear: "清除上限",
  budgetClose: "接近上限",
  budgetOver: "超過上限",
  budgetAtLeast: (amount) => `總額至少 ${amount}。`,
  budgetUsed: (pct, limit) => `${limit} 的 ${pct}%`,
  estimateNote: "API 等值估算不列入實付帳單或訂閱預估。",
  healthTitle: "Mac 健康狀態",
  memory: "記憶體壓力",
  pressure: { normal: "正常", warning: "偏高", critical: "緊急", unknown: "未知" },
  memoryUse: (used, total, swap) => `已用 ${used} / ${total} GB · swap ${swap} GB`,
  cachesTitle: "快取與垃圾桶",
  caches: { npm: "npm 快取", uv: "uv 快取", homebrew: "Homebrew 快取", trash: "垃圾桶" },
  cacheSize: (size, limit) => `${size} · 超過 ${limit} 建議清理`,
  overLimit: "超過上限",
  noAccess: "macOS 不允許這個 app 讀取。請到系統設定開啟「完全取用磁碟」才能看到大小。",
  noFolder: "這裡沒有東西。",
  clean: "清理",
  heavyTitle: "耗資源的背景服務（需要時再開）",
  heavyNote: "關閉後會立即停止，登入時也不會啟動，設定檔會移到 LaunchAgents-disabled。",
  heavyNone: "沒有安裝這些背景服務。",
  servicesTitle: "其他開發服務",
  running: "執行中",
  stopped: "已停止",
  agentsTitle: (on, total) => `其他 LaunchAgents（${total} 個中開啟 ${on} 個）`,
  agentOn: "開啟中",
  agentOff: "已關閉",
  onNotLoaded: "登入時會啟動，目前未載入",
  offStillLoaded: "登入時不會啟動，目前仍載入中",
  turnOn: (name) => `開啟 ${name}`,
  turnOff: (name) => `關閉 ${name}`,
  switchOn: "開啟",
  switchOff: "關閉",
  startService: (name) => `啟動 ${name}`,
  upgradePackage: (name) => `升級 ${name}`,
  upgradePackageDetail: "只把這個 Homebrew 套件（及其相依套件）升級到最新版。",
  stopService: (name) => `停止 ${name}`,
  updatesTitle: "軟體更新",
  updatesNote: "包含 AI agent、Homebrew、mise 和 uv。執行前會先列出完整清單。",
  updateAll: "全部更新",
  updateAgents: "只更新 agent",
  checkUpdates: "檢查新版本",
  update: "更新",
  updateTool: (name) => `更新 ${name}`,
  updateToolDetail: "依安裝方式更新這一個工具。",
  updateStates: {
    available: "有新版本",
    current: "已是最新",
    asks_itself: "更新時才知道有沒有新版",
    not_managed: "請用原本的安裝方式更新",
    unknown: "不明",
  },
  noVersion: "版本不明",
  noTools: "找不到 AI agent。",
  listAge: (age) => `Homebrew 清單：${age}下載。`,
  packagesTitle: (n) => `其他 Homebrew 套件（${n}）`,
  packagesNote: "「全部更新」會略過需要密碼或會自行更新的 App。",
  appsTitle: (n) => `會自行更新的桌面 App（${n}）`,
  actionsTitle: "安全操作佇列",
  actionsNote: "先預覽，再確認。每次執行都會寫入這台 Mac 上的紀錄。",
  queueEmpty: "目前沒有需要處理的項目。",
  actionGroups: { security: "資安", updates: "更新", cleanup: "清理", services: "服務" },
  allActions: (n) => `所有操作（${n}）`,
  recentTitle: "最近的操作",
  recentEmpty: "還沒有執行過任何操作。",
  events: {
    started: "已開始，結果不明",
    succeeded: "完成",
    failed: "失敗",
    timed_out: "執行太久，已中止",
    not_started: "未能啟動",
  },
  unavailable: "未安裝所需工具",
  effects: {
    refreshes_data: "只讀取資料。",
    changes_software: "會變更已安裝的軟體。",
    deletes_cache: "會刪除快取檔。",
    deletes_files: "會永久刪除檔案。",
    changes_service: "會啟動或停止這台 Mac 上的程式。",
    sends_to_remote: "會把 commit 送到 GitHub。",
    changes_repo: "會變更這台 Mac 上某個 repo 的主分支。",
  },
  undo: {
    not_needed: "不需要復原。",
    run_command: "要復原，請執行：",
    downloads_again: "不需要復原，工具需要時會重新下載這些檔案。",
    reinstall_older: "要復原，請手動重新安裝舊版本。",
    published: "無法完全復原，別人可能已經取得送出的內容。",
    permanent: "無法復原。",
  },
  blocked: {
    no_branch: "目前沒有 checkout 任何分支。",
    no_remote: "這個 repo 沒有名為 origin 的遠端。",
    never_compared: "請先檢查這個 repo 的更新，否則每個 commit 都會被當成未送出。",
    looks_like_keys: "這些 commit 裡似乎有金鑰或 token，請先移除再送出。",
    too_large_to_check: "內容太多，無法檢查是否含有金鑰，請自行 push。",
    main_on_other_branch: "主要的 checkout 目前在別的分支。",
    main_has_changes: "主要的 checkout 有未提交的變更。",
    child_has_changes: "這個 worktree 有未提交的變更，合併後會遺失。",
    conflicts: "與主分支有衝突。",
    in_both_folders: "兩個資料夾都有這個 agent 的檔案，請手動移除其中一個。",
    skipped_by_policy: "mac-sentinel 的升級政策會略過這個套件，要在這裡升級請先修改政策。",
    mac_too_busy: "這台 Mac 記憶體不足、過熱或電量太低，請稍後再試。",
    test_tool_missing: "這個專案有測試，但沒有安裝執行測試的工具。",
  },
  actions: {
    "security.rescan": { title: "執行資安掃描", detail: "用 mac-sentinel 重新檢查這台 Mac。" },
    "security.patch": { title: "修補有漏洞的套件", detail: "只升級已有修補版本的套件。" },
    "workstation.upgrade": {
      title: "更新過期套件",
      detail: "透過 mac-sentinel 升級 Homebrew 與 mise，預覽會列出所有更新。",
    },
    "updates.check": {
      title: "檢查新版本",
      detail: "下載 Homebrew 的最新清單，不會安裝任何東西。",
    },
    "updates.all": {
      title: "全部更新",
      detail: "AI agent、Homebrew、mise 和 uv。其中一個失敗，其他的仍會繼續。",
    },
    "updates.agents": {
      title: "更新所有 AI agent",
      detail: "依各自的安裝方式更新。其中一個失敗，其他的仍會繼續。",
    },
    "workstation.brew_cleanup": { title: "清理 Homebrew 快取", detail: "移除舊版本與下載檔。" },
    "workstation.npm_cache_clean": { title: "清理 npm 快取", detail: "移除所有快取的 npm 套件。" },
    "workstation.uv_cache_prune": { title: "清理 uv 快取", detail: "移除沒用到的 Python 套件檔。" },
    "workstation.pnpm_store_prune": {
      title: "清理 pnpm 儲存區",
      detail: "移除沒有專案使用的套件。",
    },
    "workstation.trash_empty": {
      title: "清空垃圾桶",
      detail: "由 Finder 執行，第一次 macOS 可能會要求授權。",
    },
    "workstation.service.watchman.stop": {
      title: "停止 watchman",
      detail: "釋放記憶體，需要的工具會再啟動它。",
    },
    "sync.google_drive.start": { title: "開啟 Google Drive", detail: "執行中才會同步。" },
  },
  mergeDetail: "會先執行專案的測試，通過才合併。合併後會移除該 worktree 與分支。",
  pushDetail: "主分支會送到另外的備份分支，不會覆蓋任何內容。",
  checkDetail: "從 GitHub 下載新內容，不會改動你的檔案。",
  syncTitle: "同步狀態",
  syncNote: "以上次檢查為準。確認之前不會送出任何內容。",
  folders: { career_icloud: "求職資料夾（iCloud）", google_drive: "Google Drive" },
  folderLights: {
    up_to_date: "已是最新",
    waiting: "上次同步後有變更",
    running: "執行中，但不提供同步時間",
    not_running: "未執行，因此不會同步",
    not_in_cloud: "不在 iCloud，「桌面與文件」同步已關閉",
    missing: "這台 Mac 沒有設定",
    unknown: "同步狀態不明",
  },
  lastSync: (age) => `${age}同步`,
  inSync: "已同步",
  neverCompared: "還沒有跟 GitHub 比對過",
  uncommitted: (n) => `${n} 個檔案未提交`,
  unpushed: (n) => `${n} 個 commit 未推送`,
  behind: (n) => `有 ${n} 個更新可拉取`,
  checked: (age) => `${age}檢查`,
  checkRepo: (name) => `檢查 ${name} 的更新`,
  pushRepo: (name) => `備份 ${name} 到 GitHub`,
  mergeChild: (child, repo) => `將 ${child} 合併到 ${repo}`,
  check: "檢查",
  backUp: "備份",
  drawer: {
    previewing: "正在準備預覽，不會變更任何東西…",
    command: "將會執行",
    dryRun: "試跑結果",
    noDryRun: "這個工具沒有試跑模式，上方指令就是實際會執行的內容。",
    nothing: "沒有需要處理的項目。",
    impact: "會做什麼",
    undo: "復原方式",
    blocked: "目前無法執行",
    truncated: "完整清單比這裡顯示的更長。",
    confirm: "我了解這個操作無法復原。",
    approve: "確認並執行",
    cancel: "取消",
    close: "關閉",
    running: "請在 macOS 對話框中確認，確認後才會執行，請保持 App 開啟…",
    finished: "指令已執行完畢。",
    recheck: "這不代表每一步都成功，請重新掃描或整理來確認。",
    failed: (code) => (code === null ? "指令被中止。" : `指令失敗（結束代碼 ${code}）。`),
    output: "輸出",
    again: "重新預覽",
    expired: "預覽已過期，執行前請重新預覽。",
    demo: "示範模式：不會在任何電腦上執行。",
  },
  errors: {
    missing: "找不到資料來源。",
    unreadable: "無法讀取資料來源。",
    timed_out: "執行太久，已中止。",
    planned: "尚未完成。",
    unknown_action: "這個操作不在允許清單內。",
    unavailable: "未安裝這個操作所需的工具。",
    preview_failed: "預覽失敗，因此無法執行。",
    not_previewed: "請先預覽，每次核准只能使用一次。",
    expired: "預覽已過期，沒有執行任何操作。",
    plan_changed: "預覽後計畫已改變，沒有執行任何操作，請重新預覽。",
    declined: "已在 macOS 對話框中取消，沒有執行任何操作。",
    busy: "另一個操作仍在執行。",
    mac_too_busy: "這台 Mac 變得太忙、過熱或電量太低，沒有執行任何操作。",
    audit_failed: "無法寫入稽核紀錄，因此沒有執行。",
    not_started: "指令無法啟動。",
    changed: "檔案已在磁碟上變更，請重新載入後再儲存。",
    invalid: "請檢查名稱、價格、幣別、週期與續訂日期。",
    empty_initial_list: "建立 subscriptions.json 前，請先至少新增一筆訂閱。",
    confirm_replace_ledger: "首次儲存前，請先確認要以這份清單取代 life-ops 帳本。",
    write_failed: "無法寫入檔案。",
    unknown_place: "這個專案、課程或 worktree 已經不在了，請重新整理。",
    not_in_orca: "Orca 沒有執行，或沒有這個資料夾。",
    open_failed: "無法開啟。",
    unknown: "發生錯誤。",
  },
};

export type Copy = typeof en;
export const COPY: Record<Lang, Copy> = { zh, en };

const MINUTE = 60;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/** Sources may be written slightly after the clock was read. */
const CLOCK_SLACK = 5 * MINUTE;

export function formatAge(at: number, now: number, lang: Lang): string {
  const age = now - at;
  const isZh = lang === "zh";
  if (age < -CLOCK_SLACK) return isZh ? "時鐘不一致" : "clock mismatch";
  if (age < MINUTE) return isZh ? "剛剛" : "just now";
  if (age < HOUR) {
    const n = Math.floor(age / MINUTE);
    return isZh ? `${n} 分鐘前` : `${n} min ago`;
  }
  if (age < DAY) {
    const n = Math.floor(age / HOUR);
    return isZh ? `${n} 小時前` : `${n} h ago`;
  }
  const n = Math.floor(age / DAY);
  return isZh ? `${n} 天前` : `${n} ${n === 1 ? "day" : "days"} ago`;
}

/** Rounds up, so a reset is never promised too early. */
function formatSpan(seconds: number, lang: Lang): string {
  const isZh = lang === "zh";
  if (seconds >= DAY) {
    const n = Math.ceil(seconds / DAY);
    return isZh ? `${n} 天` : `${n} ${n === 1 ? "day" : "days"}`;
  }
  const isHours = seconds >= HOUR;
  const n = Math.ceil(seconds / (isHours ? HOUR : MINUTE));
  if (isHours) return isZh ? `${n} 小時` : `${n} h`;
  return isZh ? `${n} 分鐘` : `${n} min`;
}

export function formatUntil(at: number, now: number, lang: Lang): string {
  if (at <= now) return lang === "zh" ? "現在" : "now";
  const span = formatSpan(at - now, lang);
  return lang === "zh" ? `${span}後` : `in ${span}`;
}

export function formatWindow(minutes: number, lang: Lang): string {
  if (minutes <= 0) return lang === "zh" ? "未知" : "Unknown";
  return formatSpan(minutes * MINUTE, lang);
}

export function formatMetric(metric: Metric, now: number, lang: Lang): string {
  const { value, unit } = metric;
  const whole = value.toLocaleString("en-AU", { maximumFractionDigits: 0 });
  switch (unit) {
    case "percent":
      return `${whole}%`;
    case "aud":
      return `A$${whole}`;
    case "gigabytes":
      return `${whole} GB`;
    case "days":
      return formatSpan(value * DAY, lang);
    case "timestamp":
      return formatAge(value, now, lang);
    case "count":
      return whole;
  }
}

export function formatTokens(tokens: number): string {
  return tokens.toLocaleString("en-US", { notation: "compact", maximumFractionDigits: 1 });
}

export function formatMoney(amount: number, currency: string): string {
  const value = amount.toLocaleString("en-AU", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  });
  return `${currency} ${value}`;
}

export function formatUsd(amount: number): string {
  return `US$${amount.toLocaleString("en-US", { maximumFractionDigits: amount < 10 ? 2 : 0 })}`;
}

export function hasCost(slices: Slice[]): boolean {
  return slices.some((slice) => slice.cost_usd !== null);
}

/**
 * Ranks by `by`, folds everything past `limit` into one "other" slice whose
 * label is the number folded, and keeps unattributed use last.
 */
export function visibleSlices(slices: Slice[], by: Measure, limit: number): Slice[] {
  const size = (slice: Slice) => (by === "cost" ? (slice.cost_usd ?? -1) : slice.tokens);
  const named = slices.filter((s) => s.kind === "named").sort((a, b) => size(b) - size(a));
  const unattributed = slices.filter((s) => s.kind === "unattributed");
  // Folding a single slice would hide its name and save no space.
  if (named.length <= limit + 1) return [...named, ...unattributed];

  const folded = named.slice(limit);
  const sum = (pick: (slice: Slice) => number | null) =>
    folded.reduce((total, slice) => total + (pick(slice) ?? 0), 0);
  const isPriced = hasCost(folded);
  const other: Slice = {
    kind: "other",
    label: String(folded.length),
    tokens: sum((s) => s.tokens),
    token_share_pct: sum((s) => s.token_share_pct),
    cost_usd: isPriced ? sum((s) => s.cost_usd) : null,
    cost_share_pct: isPriced ? sum((s) => s.cost_share_pct) : null,
  };
  return [...named.slice(0, limit), other, ...unattributed];
}

/** Only what can't be undone needs a second click. */
export function needsTick(preview: ActionPreview): boolean {
  return preview.undo.kind === "permanent";
}

/** The backend checks all of this again. This only keeps the button honest. */
export function canApprove(preview: ActionPreview, isTicked: boolean, now: number): boolean {
  const { approval, blocked } = preview;
  if (!approval || blocked || now > approval.expires_at) return false;
  return isTicked || !needsTick(preview);
}

export type ActionGroup = "security" | "updates" | "cleanup" | "services";

export function actionGroup({ id, effect }: Pick<ActionDescriptor, "id" | "effect">): ActionGroup {
  if (id.startsWith("security.")) return "security";
  if (effect === "deletes_cache" || effect === "deletes_files") return "cleanup";
  return effect === "changes_service" ? "services" : "updates";
}

/** Runnable actions that the current readings call for. */
export function suggestActions(
  data: CommandCenterData,
  caches: CacheWatch[],
): { group: ActionGroup; ids: string[] }[] {
  const cardOf = (module: ModuleId) => data.cards.find((card) => card.module === module);
  const valueOf = (module: ModuleId, key: string) =>
    cardOf(module)?.metrics.find((metric) => metric.key === key)?.value ?? 0;

  const security = cardOf("security");
  // An old scan may list packages that are fixed by now.
  const needsScan = security?.freshness === "stale" || security?.error === "missing";
  const wanted: [ActionGroup, (string | false)[]][] = [
    [
      "security",
      [
        needsScan && "security.rescan",
        !needsScan && valueOf("security", "patchable") > 0 && "security.patch",
      ],
    ],
    ["updates", [valueOf("workstation", "outdated_packages") > 0 && "workstation.upgrade"]],
    ["cleanup", caches.map((cache) => cache.over_limit && cache.action_id)],
  ];
  const runnable = new Set(data.actions.filter((a) => a.available).map((a) => a.id));
  return wanted
    .map(([group, ids]) => ({
      group,
      ids: ids.filter((id): id is string => id !== false && runnable.has(id)),
    }))
    .filter(({ ids }) => ids.length > 0);
}

export function serviceActionId(service: DevService): string {
  return `workstation.service.${service.name}.${service.running ? "stop" : "run"}`;
}

export function agentActionId(agent: LaunchAgent): string {
  return `workstation.agent.${agent.label}.${agent.on ? "off" : "on"}`;
}

export function agentText(agent: LaunchAgent, lang: Lang): string {
  const copy = COPY[lang];
  if (agent.on) return agent.loaded ? copy.agentOn : copy.onNotLoaded;
  return agent.loaded ? copy.offStillLoaded : copy.agentOff;
}

/** Finder counts 1 GB as 10^9 bytes. */
export function formatBytes(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`;
}

export function syncState(light: RepoLight | FolderLight): "ok" | "attention" | "unknown" {
  switch (light) {
    case "in_sync":
    case "up_to_date":
      return "ok";
    case "running":
    case "missing":
    case "unknown":
      return "unknown";
    default:
      return "attention";
  }
}

export function repoText(repo: RepoSync, now: number, lang: Lang): string {
  const copy = COPY[lang];
  if (repo.uncommitted === null) return copy.errors.unreadable;
  const parts: string[] = [];
  if (repo.light === "in_sync") parts.push(copy.inSync);
  if (repo.uncommitted) parts.push(copy.uncommitted(repo.uncommitted));
  if (repo.unpushed) parts.push(copy.unpushed(repo.unpushed));
  if (repo.behind) parts.push(copy.behind(repo.behind));
  if (repo.unpushed === null) parts.push(copy.neverCompared);
  else if (repo.checked_at !== null) {
    parts.push(copy.checked(formatAge(repo.checked_at, now, lang)));
  }
  return parts.join(" · ");
}

export function folderText(folder: FolderSync, now: number, lang: Lang): string {
  const copy = COPY[lang];
  const state = copy.folderLights[folder.light];
  if (folder.last_sync === null) return state;
  return `${state} · ${copy.lastSync(formatAge(folder.last_sync, now, lang))}`;
}

/** An id that names its target: what it is for, the target, and the verb. */
function parseActionId(id: string) {
  const match =
    /^(workstation\.service|workstation\.agent|sync)\.(.+)\.(run|stop|on|off|check|push)$/.exec(id);
  if (match) return { target: match[2], verb: match[3], child: "" };
  const merge = /^project\.(.+)\.merge\.(.+)$/.exec(id);
  if (merge) return { target: merge[1], verb: "merge", child: merge[2] };
  const update = /^updates\.tool\.(.+)$/.exec(id);
  if (update) return { target: update[1], verb: "update", child: "" };
  const upgrade = /^security\.package\.(.+)\.upgrade$/.exec(id);
  return upgrade && { target: upgrade[1], verb: "upgrade", child: "" };
}

export function actionTitle(id: string, lang: Lang): string {
  const copy = COPY[lang];
  if (Object.hasOwn(copy.actions, id)) return copy.actions[id].title;
  const parsed = parseActionId(id);
  if (!parsed) return id;
  const { target, child } = parsed;
  switch (parsed.verb) {
    case "run":
      return copy.startService(target);
    case "stop":
      return copy.stopService(target);
    case "on":
      return copy.turnOn(target);
    case "off":
      return copy.turnOff(target);
    case "push":
      return copy.pushRepo(target);
    case "merge":
      return copy.mergeChild(child, target);
    case "upgrade":
      return copy.upgradePackage(target);
    case "update":
      return copy.updateTool(target);
    default:
      return copy.checkRepo(target);
  }
}

/** Empty if the effect already says it all. */
export function actionDetail(id: string, lang: Lang): string {
  const copy = COPY[lang];
  if (Object.hasOwn(copy.actions, id)) return copy.actions[id].detail;
  switch (parseActionId(id)?.verb) {
    case "merge":
      return copy.mergeDetail;
    case "upgrade":
      return copy.upgradePackageDetail;
    case "update":
      return copy.updateToolDetail;
    case "push":
      return copy.pushDetail;
    case "check":
      return copy.checkDetail;
    default:
      return "";
  }
}

/** Never returns the thrown value itself, which could hold a path. */
export function errorCode(thrown: unknown): string {
  return typeof thrown === "string" && Object.hasOwn(en.errors, thrown) ? thrown : "unknown";
}

const KNOWN_EDITOR_KEYS = new Set([
  "id",
  "disk_index",
  "name",
  "price",
  "currency",
  "frequency",
  "renewalDate",
  "status",
]);

/** Parses a non-negative decimal string. Blank text is invalid (returns null). */
export function parseMoneyInput(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "" || !/^(?:\d+(?:\.\d*)?|\.\d+)$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) && value >= 0 ? value : null;
}

/** Blank text is invalid for a budget limit; Clear limit removes it. */
export function parseBudgetLimit(text: string): number | null {
  return parseMoneyInput(text);
}

export function isKnownFrequency(value: string): value is (typeof FREQUENCIES)[number] {
  return (FREQUENCIES as readonly string[]).includes(value);
}

export function isKnownStatus(value: string): value is (typeof STATUSES)[number] {
  return (STATUSES as readonly string[]).includes(value);
}

export function frequencyOptions(current: string, copy: Copy): { value: string; label: string }[] {
  const known = FREQUENCIES.map((value) => ({ value, label: copy.frequencies[value] }));
  return isKnownFrequency(current)
    ? known
    : [{ value: current, label: copy.unknownOption(current) }, ...known];
}

export function statusOptions(current: string, copy: Copy): { value: string; label: string }[] {
  const known = STATUSES.map((value) => ({ value, label: copy.statuses[value] }));
  return isKnownStatus(current)
    ? known
    : [{ value: current, label: copy.unknownOption(current) }, ...known];
}

export function rowsToDrafts(rows: EditorRow[]): EditorDraftRow[] {
  return rows.map((row, index) => {
    const extra: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(row)) {
      if (!KNOWN_EDITOR_KEYS.has(key)) extra[key] = value;
    }
    const id = typeof row.id === "string" || typeof row.id === "number" ? row.id : null;
    const diskIndex = typeof row.disk_index === "number" ? row.disk_index : null;
    return {
      key: id !== null ? `id-${typeof id}-${id}-${index}` : `disk-${diskIndex ?? index}`,
      id,
      disk_index: diskIndex,
      name: row.name ?? "",
      priceText: row.price === null || row.price === undefined ? "" : String(row.price),
      currency: row.currency ?? "",
      frequency: row.frequency ?? "",
      renewalDate: row.renewalDate ?? "",
      status: row.status || "active",
      extra,
    };
  });
}

export function blankDraftRow(key: string): EditorDraftRow {
  return {
    key,
    id: null,
    disk_index: null,
    name: "",
    priceText: "",
    currency: "AUD",
    frequency: "monthly",
    renewalDate: "",
    status: "active",
    extra: {},
  };
}

export function updateDraftRow(
  rows: EditorDraftRow[],
  index: number,
  patch: Partial<EditorDraftRow>,
): EditorDraftRow[] {
  return rows.map((row, i) => (i === index ? { ...row, ...patch } : row));
}

/** Converts draft rows to the backend payload. Rejects non-empty unparseable price text. */
export function draftsToPayload(
  rows: EditorDraftRow[],
): { ok: true; rows: EditorRow[] } | { ok: false; error: ParsedEditorError } {
  const out: EditorRow[] = [];
  for (let index = 0; index < rows.length; index++) {
    const row = rows[index];
    const trimmedPrice = row.priceText.trim();
    const price = trimmedPrice === "" ? null : parseMoneyInput(trimmedPrice);
    if (trimmedPrice !== "" && price === null) {
      return { ok: false, error: { code: "invalid", row: index, field: "price" } };
    }
    const payload: EditorRow = {
      ...row.extra,
      name: row.name,
      price,
      currency: row.currency,
      frequency: row.frequency,
      renewalDate: row.renewalDate,
      status: row.status,
    };
    if (row.id !== null) payload.id = row.id;
    if (row.disk_index !== null) payload.disk_index = row.disk_index;
    out.push(payload);
  }
  return { ok: true, rows: out };
}

export function validateEditorSave(
  view: EditorView | null,
  rows: EditorDraftRow[],
  confirmReplaceLedger: boolean,
): ParsedEditorError | null {
  if (!view) return { code: "unreadable" };
  if (view.is_draft && rows.length === 0) return { code: "empty_initial_list" };
  if (view.is_draft && view.replaces_ledger && !confirmReplaceLedger) {
    return { code: "confirm_replace_ledger" };
  }
  return null;
}

export function canReloadEditor(code: EditorErrorCode | null | undefined): boolean {
  return code === "changed" || code === "unreadable";
}

export function parseEditorError(thrown: unknown): ParsedEditorError {
  const isCode = (value: unknown): value is EditorErrorCode =>
    typeof value === "string" && (EDITOR_ERROR_CODES as readonly string[]).includes(value);
  const isField = (value: unknown): value is RowField =>
    typeof value === "string" && (ROW_FIELDS as readonly string[]).includes(value);

  if (isCode(thrown)) return { code: thrown };
  if (typeof thrown === "object" && thrown !== null) {
    const raw = thrown as { code?: unknown; row?: unknown; field?: unknown };
    if (isCode(raw.code)) {
      if (
        raw.code === "invalid" &&
        typeof raw.row === "number" &&
        Number.isInteger(raw.row) &&
        raw.row >= 0 &&
        isField(raw.field)
      ) {
        return { code: "invalid", row: raw.row, field: raw.field };
      }
      return { code: raw.code };
    }
  }
  return { code: "unknown" };
}

export function editorErrorMessage(error: ParsedEditorError | null, copy: Copy): string | null {
  if (!error) return null;
  switch (error.code) {
    case "changed":
      return copy.editorChanged;
    case "unreadable":
      return copy.editorUnreadable;
    case "invalid":
      return copy.editorInvalid;
    case "empty_initial_list":
      return copy.editorEmptyInitial;
    case "confirm_replace_ledger":
      return copy.editorConfirmReplaceRequired;
    default:
      return copy.errors[error.code] ?? copy.errors.unknown;
  }
}

export function editorRowError(
  error: ParsedEditorError | null,
  rowIndex: number,
  copy: Copy,
): { field: RowField; message: string } | null {
  if (error?.code !== "invalid" || error.row !== rowIndex || !error.field) return null;
  return {
    field: error.field,
    message: copy.editorFieldInvalid(copy.rowFields[error.field]),
  };
}

export function isIsoDate(value: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(value);
}

export function budgetSummaryMode(budget: BudgetStatus): "none" | "needs_list" | "assessed" {
  if (budget.limit_aud === null) return "none";
  return budget.assessment === null ? "needs_list" : "assessed";
}

/** Setup advice only helps when the source is absent, not when reading it failed. */
export function offlineText(module: ModuleId, error: string | null, lang: Lang): string {
  const isAbsent = error === null || error === "missing" || error === "planned";
  return isAbsent ? COPY[lang].offlineHint[module] : COPY[lang].errors[errorCode(error)];
}

// ---------------------------------------------------------------------------
// Synthetic data for the public web build and showcase mode.

export const DEMO_NOW = Math.floor(Date.now() / 1000);

const demoDate = (days: number) =>
  new Date((DEMO_NOW + days * DAY) * 1000).toISOString().slice(0, 10);

const count = (key: string, value: number): Metric => ({ key, value, unit: "count" });

const DEMO_ACTIONS: [id: string, effect: Effect][] = [
  ["security.rescan", "refreshes_data"],
  ["security.patch", "changes_software"],
  ["workstation.upgrade", "changes_software"],
  ["updates.check", "refreshes_data"],
  ["updates.all", "changes_software"],
  ["updates.agents", "changes_software"],
  ["updates.tool.codex", "changes_software"],
  ["updates.tool.claude", "changes_software"],
  ["updates.tool.manager-a", "changes_software"],
  ["workstation.brew_cleanup", "deletes_cache"],
  ["workstation.npm_cache_clean", "deletes_cache"],
  ["workstation.uv_cache_prune", "deletes_cache"],
  ["workstation.pnpm_store_prune", "deletes_cache"],
  ["workstation.trash_empty", "deletes_files"],
  ["workstation.service.redis.run", "changes_service"],
  ["sync.google_drive.start", "changes_service"],
  ["workstation.agent.com.example.database.on", "changes_service"],
  ["workstation.agent.com.example.watcher.off", "changes_service"],
  ["workstation.agent.com.example.backup.off", "changes_service"],
  ["workstation.agent.com.example.sync.on", "changes_service"],
  ["sync.example-dotfiles.check", "refreshes_data"],
  ["sync.example-dotfiles.push", "sends_to_remote"],
  ["sync.example-agent-rules.check", "refreshes_data"],
  ["sync.example-agent-rules.push", "sends_to_remote"],
  ["sync.example-api.check", "refreshes_data"],
  ["sync.example-api.push", "sends_to_remote"],
];

export const DEMO_CENTER: CommandCenterData = {
  generated_at: DEMO_NOW,
  cards: [
    {
      module: "security",
      freshness: "live",
      severity: "attention",
      error: null,
      updated_at: DEMO_NOW - 2 * HOUR,
      metrics: [
        count("score", 82),
        count("critical", 0),
        count("high", 2),
        count("exposed_secrets", 0),
        count("posture_failed", 1),
        count("patchable", 2),
        { key: "deep_scan_at", value: DEMO_NOW - 3 * DAY, unit: "timestamp" },
      ],
      focus: null,
    },
    {
      module: "ai_usage",
      freshness: "live",
      severity: "attention",
      error: null,
      updated_at: DEMO_NOW - 4 * MINUTE,
      metrics: [
        { key: "peak_used_pct", value: 98, unit: "percent" },
        count("agents_exhausted", 1),
        count("agents_reporting", 3),
      ],
      focus: "Codex",
    },
    {
      module: "subscriptions",
      freshness: "live",
      severity: "attention",
      error: null,
      updated_at: DEMO_NOW - 5 * HOUR,
      metrics: [
        { key: "monthly_aud", value: 140, unit: "aud" },
        { key: "annual_aud", value: 1680, unit: "aud" },
        count("renewals_7d", 1),
        count("active", 4),
        count("unconverted", 0),
        count("payment_failed", 0),
        { key: "budget_used_pct", value: 87.5, unit: "percent" },
      ],
      focus: null,
    },
    {
      module: "learning",
      freshness: "live",
      severity: "attention",
      error: null,
      updated_at: DEMO_NOW,
      metrics: [
        count("due_now", 4),
        count("due_7d", 11),
        { key: "streak_days", value: 6, unit: "days" },
        count("open_hints", 3),
      ],
      focus: "Observability",
    },
    {
      module: "career",
      freshness: "live",
      severity: "attention",
      error: null,
      updated_at: DEMO_NOW,
      metrics: [
        count("applied_this_week", 6),
        count("weekly_target", 10),
        count("followups_due", 2),
        count("interviews", 1),
        count("resume_documents", 3),
      ],
      focus: "Kubernetes",
    },
    {
      module: "workstation",
      freshness: "stale",
      severity: "ok",
      error: null,
      updated_at: DEMO_NOW - 3 * DAY,
      metrics: [
        { key: "disk_free_pct", value: 41, unit: "percent" },
        { key: "disk_free_gb", value: 410, unit: "gigabytes" },
        count("outdated_packages", 7),
        count("config_behind", 1),
        count("config_uncommitted", 2),
        count("dev_services_running", 1),
        count("launch_agents", 9),
      ],
      focus: null,
    },
    {
      module: "mailroom",
      freshness: "planned",
      severity: "unknown",
      error: "planned",
      updated_at: null,
      metrics: [],
      focus: null,
    },
  ],
  today: [
    {
      kind: "followups_due",
      module: "career",
      severity: "attention",
      amount: 2,
      focus: null,
      action_id: null,
    },
    {
      kind: "renewals_due",
      module: "subscriptions",
      severity: "attention",
      amount: 1,
      focus: null,
      action_id: null,
    },
    {
      kind: "quota_exhausted",
      module: "ai_usage",
      severity: "attention",
      amount: 98,
      focus: "Codex",
      action_id: null,
    },
  ],
  best_agent: {
    agent: "Antigravity",
    used_pct: 24,
    window_minutes: 10_080,
    resets_at: DEMO_NOW + 5 * DAY,
    updated_at: DEMO_NOW - 4 * MINUTE,
    stale: false,
  },
  quotas: [
    {
      agent: "Codex",
      used_pct: 98,
      window_minutes: 300,
      resets_at: DEMO_NOW + 2 * HOUR,
      updated_at: DEMO_NOW - 4 * MINUTE,
      stale: false,
    },
    {
      agent: "Claude",
      used_pct: 83,
      window_minutes: 10_080,
      resets_at: DEMO_NOW + 3 * DAY,
      updated_at: DEMO_NOW - 4 * MINUTE,
      stale: false,
    },
    {
      agent: "Antigravity",
      used_pct: 24,
      window_minutes: 10_080,
      resets_at: DEMO_NOW + 5 * DAY,
      updated_at: DEMO_NOW - 4 * MINUTE,
      stale: false,
    },
  ],
  spend: {
    source: "local_file",
    updated_at: DEMO_NOW - 5 * HOUR,
    active: 4,
    monthly_aud: 140,
    annual_aud: 1680,
    unconverted: 0,
    payment_failed: 0,
    renewals: [
      { name: "Example Music", date: demoDate(3), days_left: 3, amount: 14, currency: "AUD" },
      { name: "Example Cloud", date: demoDate(6), days_left: 6, amount: 20, currency: "USD" },
    ],
  },
  history: {
    just_started: false,
    months: [
      { month: "2026-10", subscriptions_aud: 120, unconverted: 0 },
      { month: "2026-11", subscriptions_aud: 130, unconverted: 0 },
      { month: "2026-12", subscriptions_aud: 140, unconverted: 0 },
    ],
  },
  budget: {
    limit_aud: 160,
    assessment: {
      limit_aud: 160,
      spent_aud: 140,
      used_pct: 87.5,
      state: "close",
      at_least: false,
    },
  },
  actions: DEMO_ACTIONS.map(([id, effect]) => ({
    id,
    module: id.startsWith("security.") ? "security" : "workstation",
    effect,
    available: true,
  })),
  recent: [
    {
      at: DEMO_NOW - 3 * HOUR,
      run: "demo-2",
      action: "workstation.brew_cleanup",
      event: "succeeded",
      undo: { kind: "downloads_again", command: null },
    },
    {
      at: DEMO_NOW - 2 * DAY,
      run: "demo-1",
      action: "workstation.agent.com.example.database.off",
      event: "succeeded",
      undo: { kind: "run_command", command: "demo-only turn on com.example.database" },
    },
  ],
};

export const DEMO_SERVICES: DevService[] = [{ name: "redis", running: false }];

export const DEMO_AGENTS: LaunchAgent[] = [
  { label: "com.example.database", on: false, loaded: false, heavy: true },
  { label: "com.example.watcher", on: true, loaded: true, heavy: true },
  { label: "com.example.backup", on: true, loaded: true, heavy: false },
  { label: "com.example.sync", on: false, loaded: false, heavy: false },
];

export const DEMO_MEMORY: MemoryNow = {
  pressure: "warning",
  used_gb: 13.2,
  total_gb: 16,
  swap_used_gb: 2.1,
};

const demoCache = (id: CacheWatch["id"], gb: number, limit: number, action: string): CacheWatch => ({
  id,
  state: "measured",
  bytes: gb * 1e9,
  limit_bytes: limit * 1e9,
  over_limit: gb > limit,
  action_id: action,
});

export const DEMO_CACHES: CacheWatch[] = [
  demoCache("npm", 0.6, 1, "workstation.npm_cache_clean"),
  demoCache("uv", 3.4, 1, "workstation.uv_cache_prune"),
  demoCache("homebrew", 0.2, 1, "workstation.brew_cleanup"),
  { ...demoCache("trash", 0, 2, "workstation.trash_empty"), state: "no_access", bytes: null },
];

export const DEMO_UPDATES: UpdateStatus = {
  list_updated_at: DEMO_NOW - 3 * HOUR,
  tools: [
    {
      id: "codex",
      name: "Codex",
      kind: "agent",
      installed: "2.1.0",
      latest: "2.2.0",
      state: "available",
      action_id: "updates.tool.codex",
    },
    {
      id: "claude",
      name: "Claude",
      kind: "agent",
      installed: "1.6.3",
      latest: null,
      state: "asks_itself",
      action_id: "updates.tool.claude",
    },
    {
      id: "manager-a",
      name: "Tool manager",
      kind: "manager",
      installed: "0.14.0",
      latest: null,
      state: "current",
      action_id: "updates.tool.manager-a",
    },
  ],
  packages: [{ name: "example-lib", installed: "1.1.4", latest: "1.1.5" }],
  apps: [{ name: "Example Desktop", version: "3.4.1" }],
};

const demoRepo = (
  name: string,
  light: RepoLight,
  counts: [uncommitted: number, unpushed: number | null, behind: number | null],
): RepoSync => ({
  name,
  light,
  uncommitted: counts[0],
  unpushed: counts[1],
  behind: counts[2],
  checked_at: counts[1] === null ? null : DEMO_NOW - 2 * HOUR,
});

export const DEMO_SYNC: SyncStatus = {
  folders: [
    {
      id: "career_icloud",
      light: "up_to_date",
      last_sync: DEMO_NOW - 12 * MINUTE,
      changed_at: DEMO_NOW - DAY,
    },
    { id: "google_drive", light: "not_running", last_sync: null, changed_at: null },
  ],
  repos: [
    demoRepo("example-dotfiles", "drift", [2, 1, 0]),
    demoRepo("example-agent-rules", "unknown", [0, null, null]),
    demoRepo("example-api", "in_sync", [0, 0, 0]),
  ],
};

function demoSlices(rows: [label: string, tokens: number, cost: number][]): Slice[] {
  const tokens = rows.reduce((sum, row) => sum + row[1], 0);
  const cost = rows.reduce((sum, row) => sum + row[2], 0);
  return rows.map(([label, t, c]) => ({
    kind: label ? "named" : "unattributed",
    label,
    tokens: t,
    token_share_pct: (t / tokens) * 100,
    cost_usd: c,
    cost_share_pct: (c / cost) * 100,
  }));
}

export const DEMO_ATTRIBUTION: AttributionReport = {
  days: 7,
  total_tokens: 100_000_000,
  cache_read_tokens: 88_000_000,
  cost_usd: 120,
  by_project: demoSlices([
    ["example-api", 41_000_000, 46],
    ["example-web", 22_000_000, 31],
    ["example-cli", 12_000_000, 14],
    ["", 25_000_000, 29],
  ]),
  by_agent: demoSlices([
    ["Codex", 71_000_000, 84],
    ["Claude", 21_000_000, 27],
    ["Antigravity", 8_000_000, 9],
  ]),
  by_model: demoSlices([
    ["large-model", 58_000_000, 88],
    ["small-model", 42_000_000, 32],
  ]),
  agents_without_projects: ["Antigravity"],
};

const DEMO_UNDO: Record<Effect, UndoKind> = {
  refreshes_data: "not_needed",
  changes_software: "reinstall_older",
  deletes_cache: "downloads_again",
  deletes_files: "permanent",
  changes_service: "run_command",
  sends_to_remote: "published",
  changes_repo: "run_command",
};

function demoUndo(effect: Effect): Undo {
  const kind = DEMO_UNDO[effect];
  return { kind, command: kind === "run_command" ? "demo-only undo" : null };
}

/** Ids that aren't listed are merges. */
const demoEffect = (id: string): Effect =>
  DEMO_ACTIONS.find(([known]) => known === id)?.[1] ?? "changes_repo";

export function demoPreview(id: string): ActionPreview {
  const effect = demoEffect(id);
  return {
    action_id: id,
    effect,
    command: `demo-only ${id}`,
    is_dry_run: true,
    plan: ["example-item 1", "example-item 2"],
    truncated: false,
    notes: [],
    undo: demoUndo(effect),
    blocked: null,
    approval: { token: "demo", expires_at: Math.floor(Date.now() / 1000) + 5 * MINUTE },
  };
}

export const DEMO_EDITOR: EditorView = {
  fingerprint: "demo",
  is_draft: false,
  replaces_ledger: false,
  rows: [
    {
      id: "demo-1",
      disk_index: 0,
      name: "Example Music",
      price: 14,
      currency: "AUD",
      frequency: "monthly",
      renewalDate: demoDate(3),
      status: "active",
    },
    {
      id: "demo-2",
      disk_index: 1,
      name: "Example Cloud",
      price: 20,
      currency: "USD",
      frequency: "monthly",
      renewalDate: demoDate(6),
      status: "active",
    },
  ],
};

/** SVG polyline points for the monthly AUD totals. Empty when there is nothing to draw. */
export function historyPoints(months: MonthRecord[], width: number, height: number): string {
  if (months.length === 0) return "";
  const max = Math.max(...months.map((row) => row.subscriptions_aud), 1);
  const step = months.length === 1 ? 0 : width / (months.length - 1);
  return months
    .map((row, index) => {
      const x = months.length === 1 ? width / 2 : index * step;
      const y = height - (row.subscriptions_aud / max) * height;
      return `${x},${y}`;
    })
    .join(" ");
}

export function demoOutcome(id: string): ActionOutcome {
  return {
    action_id: id,
    success: true,
    exit_code: 0,
    output: [],
    truncated: false,
    undo: demoUndo(demoEffect(id)),
  };
}
