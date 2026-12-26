import { MacCenter } from "./components/MacCenter";
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import NumberFlow from "@number-flow/react";
import { Toaster, toast as sonnerToast } from "sonner";
import { ChannelWorlds } from "./components/ChannelWorlds";
import { CommandCenter } from "./components/CommandCenter";
import { ResourceMonitor } from "./components/ResourceMonitor";
import { NetworkPanel } from "./components/NetworkPanel";
import { MermaidDiagram } from "./components/MermaidDiagram";
import { Modules, useReady, type Profile } from "./Setup";
import {
  burstBuilderReward,
  burstFlameIgnite,
  burstMilestone,
  isSoundMuted,
  playBuilderApply,
  playClick,
  playError,
  playFlameIgnite,
  playSuccess,
  setSoundMuted,
  spawnFloatingXp,
} from "./lib/dopamine";
import {
  detectInitialLang,
  localizeCourseNudge,
  localizeJobAction,
  localizeProjectStep,
  UI_COPY,
  type Lang,
} from "./i18n";
import { CareerTools } from "./careerTools";
import { MarketPanel } from "./MarketPanel";
import type { ConceptSummary, DashboardPayload, JobHuntSummary, ProjectHintRecord } from "./types";

/** Radar hint as returned by Rust (adds the ranking method, e.g. `embedding:bge-m3` / `fts`). */
type RadarHint = ProjectHintRecord & { match_method?: string | null };

/** Stage names for the `short-progress` steps sent by `generate_short`. */
function shortStageLabel(step: number, lang: Lang): string {
  const labels =
    lang === "zh"
      ? ["準備中…", "錄製旁白…", "繪製投影片…", "合成影片…"]
      : ["Starting…", "Recording narration…", "Drawing slides…", "Encoding video…"];
  return labels[step] ?? labels[0];
}

/** Mirrors `RadarStatus` in `radar_service.rs`. */
type RadarStatus = {
  state: "off" | "snoozed" | "on" | "paused" | "external" | "starting" | "error";
  detail: string | null;
  snoozed_until: string | null;
};

function radarStatusText(status: RadarStatus, lang: Lang): string {
  const zh = lang === "zh";
  const detail = status.detail ?? "";
  switch (status.state) {
    case "off":
      return zh ? "雷達：關閉" : "Radar: off";
    case "snoozed":
      return zh ? "雷達：靜音中" : "Radar: snoozed";
    case "paused":
      return zh ? `雷達：開啟（Mac 忙碌，暫停中：${detail}）` : `Radar: on (paused, Mac busy: ${detail})`;
    case "external":
      return zh ? `雷達：開啟（由 ${detail} 執行）` : `Radar: on (via ${detail})`;
    case "starting":
      return zh ? "雷達：啟動中" : "Radar: starting";
    case "error":
      return zh ? `雷達：錯誤（${detail}）` : `Radar: error (${detail})`;
    default:
      return zh ? "雷達：開啟" : "Radar: on";
  }
}

type AuCounts = {
  au_count: number;
  uncertain_count: number;
  excluded_count: number;
};

type DashboardState = DashboardPayload & {
  au_counts?: AuCounts | null;
  au_score_error?: string | null;
};

type TabKey = "home" | "network" | "projects" | "jobs" | "channels" | "quest" | "wiki" | "health";

/** Evidence tags mirrored from crates/ai/src/slop.rs HIGH_SIGNAL_TERMS. */
const EVIDENCE_TAGS = [
  "benchmark",
  "unhobbling",
  "progressive disclosure",
  "latency",
  "harness",
  "verification-first",
  "context pruning",
  "worktree",
  "mcp",
  "throughput",
  "raft",
  "idempotency",
] as const;

const BUILDER_APPLY_XP = 40;

function evidenceTagsFor(concept: ConceptSummary): string[] {
  const hay = `${concept.tags.join(" ")} ${concept.tldr} ${concept.mental_model}`.toLowerCase();
  return EVIDENCE_TAGS.filter((t) => hay.includes(t)).slice(0, 4);
}

function SignalBadge({ score, tags }: { score: number; tags?: string[] }) {
  const verified = score >= 80;
  return (
    <span className="signal-badge-wrap">
      <span className="signal-badge">
        Signal {score}/100{verified ? " · Verified Engineering" : ""}
      </span>
      {tags && tags.length > 0 && (
        <span className="evidence-tags">
          {tags.map((t) => (
            <span key={t} className="evidence-tag">
              {t}
            </span>
          ))}
        </span>
      )}
    </span>
  );
}

const BASE_FALLBACK: DashboardPayload = {
  status: {
    total_concepts: 0,
    total_quizzes: 0,
    due_now: 0,
    due_within_7_days: 0,
    total_xp: 0,
    current_streak: 0,
    streak_freezes: 0,
    flame_lit_today: false,
    today_stages_completed: 0,
  },
  skill_tree: [],
  concepts: [],
  quizzes: [],
  reviews: [],
  hints: [],
  projects: [],
  courses: [],
  health: {
    captured_at: "",
    cpu_usage_percent: 0,
    ram_used_gb: 0,
    ram_total_gb: 0,
    ram_usage_percent: 0,
    swap_used_gb: 0,
    memory_pressure: "Normal",
    thermal_level: "Nominal",
    on_ac_power: true,
    battery_percent: 0,
    ollama_running: false,
    ollama_rss_mb: 0,
    ollama_cpu_percent: 0,
  },
  guard_public: "",
  guard_private: "",
  telemetry: {
    total_runs: 0,
    local_runs: 0,
    cloud_runs: 0,
    overloaded_events: 0,
    peak_ollama_rss_mb: 0,
    avg_local_latency_ms: 0,
  },
};

type UiCopy = (typeof UI_COPY)[Lang];

type ApplicationRow = {
  file_name: string;
  company: string;
  role: string;
  applied?: string | null;
  resume_version: string;
  status: string;
  bucket: string;
  next?: string | null;
  overdue: boolean;
};

type ShortlistRole = {
  company: string;
  title: string;
  matched: string[];
  missing: string[];
  recommended: string;
};

type CareerBrief = {
  track: string;
  recommended: string;
  tips: string[];
  draft: string;
  resume_alias: string;
  letter_alias: string;
};

type JobBoard = JobHuntSummary & {
  awaiting_reply?: number;
  week_start?: string;
  applications?: ApplicationRow[];
  flagged?: ApplicationRow[];
  shortlist?: ShortlistRole[];
  career_docs?: string[];
};

type JobFilter = "all" | "awaiting" | "followup" | "interview" | "closed" | "flagged";

const JOB_STATUSES = ["已投遞", "HR 電話", "技術面試", "最終面試", "Offer", "被拒", "無回應"];

function formatJobScore(score: number | null | undefined, missing: string): string {
  if (score === null || score === undefined) return missing;
  return `${score} / 100`;
}

function jobTabCount(job: JobHuntSummary | undefined): string {
  if (!job || job.source_present === false) return "–";
  return `${job.applied_this_week}/${job.weekly_target}`;
}

function stageLabel(status: string, lang: Lang): string {
  const zh = lang === "zh";
  switch (status) {
    case "待投":
      return zh ? "待投" : "Not sent";
    case "已投遞":
      return zh ? "等待回覆" : "Awaiting";
    case "HR 電話":
      return zh ? "HR 電話" : "HR screen";
    case "技術面試":
      return zh ? "技術面試" : "Technical";
    case "最終面試":
      return zh ? "最終面試" : "Final";
    case "Offer":
      return "Offer";
    case "被拒":
      return zh ? "被拒" : "Rejected";
    case "無回應":
      return zh ? "無回應 · 已關閉" : "No reply · closed";
    default:
      return status || (zh ? "已關閉" : "Closed");
  }
}

function resumeLabel(version: string, lang: Lang): string {
  if (!version || version === "unknown") return lang === "zh" ? "未知" : "unknown";
  return version;
}

const fieldStyle: CSSProperties = {
  background: "rgba(15, 23, 42, 0.72)",
  color: "var(--text)",
  border: "1px solid var(--border)",
  borderRadius: 8,
  padding: "6px 8px",
  font: "inherit",
  fontSize: 12,
  width: "100%",
};

function PrivateJobDashboard({
  lang,
  t,
  job,
  filter,
  setFilter,
  editing,
  setEditing,
  draftStatus,
  setDraftStatus,
  draftNext,
  setDraftNext,
  saving,
  setSaving,
  roleQuery,
  setRoleQuery,
  roleIndex,
  setRoleIndex,
  track,
  setTrack,
  brief,
  summaryText,
  setSummaryText,
  onRefresh,
  auCounts,
  auScoreError,
}: {
  lang: Lang;
  t: UiCopy;
  job: JobBoard;
  filter: JobFilter;
  setFilter: (filter: JobFilter) => void;
  editing: string | null;
  setEditing: (id: string | null) => void;
  draftStatus: string;
  setDraftStatus: (status: string) => void;
  draftNext: string;
  setDraftNext: (next: string) => void;
  saving: boolean;
  setSaving: (saving: boolean) => void;
  roleQuery: string;
  setRoleQuery: (query: string) => void;
  roleIndex: number;
  setRoleIndex: (index: number) => void;
  track: string;
  setTrack: (track: string) => void;
  brief: CareerBrief | null;
  summaryText: string;
  setSummaryText: (text: string) => void;
  onRefresh: () => void;
  auCounts: AuCounts | null;
  auScoreError: string | null;
}) {
  const zh = lang === "zh";
  const apps = job.applications ?? [];
  const flagged = job.flagged ?? [];
  const counts: Record<JobFilter, number> = {
    all: apps.length,
    awaiting: apps.filter((row) => row.bucket === "awaiting").length,
    followup: apps.filter((row) => row.overdue).length,
    interview: apps.filter((row) => row.bucket === "interview").length,
    closed: apps.filter((row) => row.bucket === "closed").length,
    flagged: flagged.length,
  };
  const rows =
    filter === "flagged"
      ? flagged
      : apps.filter((row) => {
          if (filter === "all") return true;
          if (filter === "awaiting") return row.bucket === "awaiting";
          if (filter === "followup") return row.overdue;
          if (filter === "interview") return row.bucket === "interview";
          if (filter === "closed") return row.bucket === "closed";
          return false;
        });
  const filters: { id: JobFilter; label: string }[] = [
    { id: "all", label: zh ? "全部" : "All" },
    { id: "awaiting", label: zh ? "等待回覆" : "Awaiting" },
    { id: "followup", label: zh ? "跟進" : "Follow-up" },
    { id: "interview", label: zh ? "面試" : "Interview" },
    { id: "closed", label: zh ? "已關閉" : "Closed" },
    { id: "flagged", label: zh ? "可疑邀約" : "Flagged" },
  ];
  const countsKnown = job.source_present !== false;
  const pct =
    job.weekly_target > 0
      ? Math.min(100, Math.round((job.applied_this_week / job.weekly_target) * 100))
      : 0;
  const shownScore = (score: number | null | undefined) =>
    auCounts ? formatJobScore(score, t.scoreMissing) : auScoreError ? t.scoreMissing : "…";
  const docs = new Set(job.career_docs ?? []);
  const roles = job.shortlist ?? [];
  const visibleRoles = roles
    .map((role, index) => ({ role, index }))
    .filter(({ role }) =>
      `${role.company} ${role.title}`.toLowerCase().includes(roleQuery.trim().toLowerCase()),
    );
  const selected = roles[Math.min(roleIndex, Math.max(roles.length - 1, 0))];
  const chosenTrack = track || brief?.track || selected?.recommended || "ai";
  const resumeAlias = brief?.resume_alias ?? (chosenTrack === "backend" ? "backend.pdf" : "ai.pdf");
  const letterAlias = brief?.letter_alias ?? (chosenTrack === "backend" ? "backend-letter.pdf" : "ai-letter.pdf");

  async function saveRow(fileName: string) {
    setSaving(true);
    try {
      await invoke("save_job_application", {
        fileName,
        status: draftStatus,
        next: draftNext,
      });
      setEditing(null);
      onRefresh();
    } catch (err) {
      sonnerToast.error(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function openDoc(alias: string) {
    try {
      await invoke("open_career_doc", { alias });
    } catch (err) {
      sonnerToast.error(String(err));
    }
  }

  async function openRubric() {
    try {
      await invoke("open_au_rubric");
    } catch (err) {
      sonnerToast.error(String(err));
    }
  }

  async function copySummary() {
    try {
      await navigator.clipboard.writeText(summaryText);
      sonnerToast.success(zh ? "已複製英文摘要" : "Copied English summary");
    } catch (err) {
      sonnerToast.error(String(err));
    }
  }

  return (
    <section className="stack">
      <div className="card job-hunt-card">
        <div className="card-head">
          <span className="verdict-badge verdict-ready">{t.jobHuntBadge}</span>
          {auCounts && (
            <span className="muted">
              {zh
                ? `AU 個人短名單 ${auCounts.au_count} · 不確定 ${auCounts.uncertain_count} · 排除 ${auCounts.excluded_count}`
                : `AU personal shortlist ${auCounts.au_count} · uncertain ${auCounts.uncertain_count} · excluded ${auCounts.excluded_count}`}
            </span>
          )}
        </div>
        {countsKnown ? (
          <>
            <div className="score-strip">
              <div className="score-tile">
                <span>{zh ? "累計投遞" : "Submitted"}</span>
                <strong>{job.total_applied}</strong>
              </div>
              <div className="score-tile">
                <span>{zh ? "本週 / 目標" : "This week / goal"}</span>
                <strong>
                  {job.applied_this_week}/{job.weekly_target}
                </strong>
              </div>
              <div className="score-tile">
                <span>{zh ? "等待回覆" : "Awaiting"}</span>
                <strong>{job.awaiting_reply ?? counts.awaiting}</strong>
              </div>
              <div className="score-tile">
                <span>{zh ? "到期" : "Due"}</span>
                <strong>{job.followups_due}</strong>
              </div>
              <div className="score-tile">
                <span>{t.interviewsLabel}</span>
                <strong>{job.interviews}</strong>
              </div>
              <div className="score-tile">
                <span>Offers</span>
                <strong>{job.offers}</strong>
              </div>
            </div>
            <MarketPanel lang={lang} />
            <p className="job-progress">
              {t.weeklyProgress(job.applied_this_week, job.weekly_target, pct)}
              {job.week_start ? ` · ${zh ? "本週一" : "Week starting"} ${job.week_start}` : ""}
            </p>
            <div className="bar bar-lg">
              <div className="fill fill-ready" style={{ width: `${pct}%` }} />
            </div>
          </>
        ) : (
          <>
            <MarketPanel lang={lang} />
            <div className="next-step-box">
              <strong>{t.jobMissingTitle}</strong>
              <p className="muted">{t.jobMissingBody}</p>
            </div>
          </>
        )}
        {(auCounts || auScoreError) && <>
        <div className="score-strip">
          <div className="score-tile">
            <span>{t.resumeLabel}</span>
            <strong>{shownScore(job.resume_score)}</strong>
          </div>
          <div className="score-tile">
            <span>{t.linkedinLabel}</span>
            <strong>{shownScore(job.linkedin_score)}</strong>
          </div>
          <div className="score-tile">
            <span>{t.githubLabel}</span>
            <strong>{shownScore(job.github_score)}</strong>
          </div>
        </div>
        <p className="muted">
          {zh
            ? "履歷分＝澳洲職缺技能證據平均 × 文件可讀率 × 100。LinkedIn 和 GitHub 顯示資料與作品檢查通過率。分數無法預測錄取機率或判定工作權。"
            : "Resume = mean AU job evidence × parse pass rate × 100. LinkedIn and GitHub show profile and project check pass rates. Scores cannot predict hiring or establish eligibility."}
        </p>
        {auCounts && auCounts.au_count < 10 && (
          <p className="muted">
            {zh
              ? `樣本偏少：明列澳洲地點的職缺只有 ${auCounts.au_count} 筆（少於 10），分數只供參考。`
              : `Small sample: only ${auCounts.au_count} AU shortlist rows (under 10). Treat the scores as a rough check.`}
          </p>
        )}
        {auScoreError && (
          <p className="muted">
            {zh ? `AU 分數沒有更新，不顯示舊分數。${auScoreError}` : `AU scores were not updated, so old scores stay hidden. ${auScoreError}`}
          </p>
        )}
        <button type="button" onClick={() => void openRubric()}>
          {zh ? "查看澳洲評分依據" : "View Australian scoring guide"}
        </button>
        </>}
        {countsKnown && (
          <>
            <div className="tabs" style={{ display: "flex", marginBottom: 10 }}>
              {filters.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={filter === item.id ? "active" : ""}
                  onClick={() => setFilter(item.id)}
                >
                  {item.label} <em>{counts[item.id]}</em>
                </button>
              ))}
            </div>
            {rows.length === 0 ? (
              <p className="muted">{zh ? "這個篩選沒有申請。" : "No applications in this filter."}</p>
            ) : (
              rows.map((row) => (
                <div key={row.file_name} className="score-tile" style={{ marginBottom: 8 }}>
                  <strong>
                    {row.company} · {row.role}
                  </strong>
                  <span>
                    {row.applied || "—"} · {resumeLabel(row.resume_version, lang)} · {stageLabel(row.status, lang)} ·{" "}
                    {row.next || "—"}
                    {row.overdue ? ` · ${zh ? "待跟進" : "follow-up due"}` : ""}
                  </span>
                  {filter !== "flagged" && (
                    <div style={{ display: "flex", gap: 8, marginTop: 6, flexWrap: "wrap" }}>
                      {editing === row.file_name ? (
                        <>
                          <select
                            style={{...fieldStyle, width: "auto"}}
                            value={draftStatus}
                            onChange={(event) => setDraftStatus(event.target.value)}
                          >
                            {JOB_STATUSES.map((status) => (
                              <option key={status} value={status}>
                                {stageLabel(status, lang)}
                              </option>
                            ))}
                          </select>
                          <input
                            style={{...fieldStyle, width: "auto"}}
                            type="date"
                            value={draftNext}
                            onChange={(event) => setDraftNext(event.target.value)}
                          />
                          <button type="button" disabled={saving} onClick={() => void saveRow(row.file_name)}>
                            {zh ? "儲存" : "Save"}
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          onClick={() => {
                            setEditing(row.file_name);
                            setDraftStatus(JOB_STATUSES.includes(row.status) ? row.status : "已投遞");
                            setDraftNext(row.next || "");
                          }}
                        >
                          {zh ? "更新進度" : "Edit"}
                        </button>
                      )}
                    </div>
                  )}
                </div>
              ))
            )}
            {filter !== "flagged" && (
              <details>
                <summary className="muted">
                  {zh ? "可疑申請" : "Flagged"} <em>{flagged.length}</em>
                </summary>
                {flagged.length === 0 ? (
                  <p className="muted">{zh ? "沒有標記。" : "None flagged."}</p>
                ) : (
                  flagged.map((row) => (
                    <p key={row.file_name} className="muted">
                      {row.company} · {row.role}
                    </p>
                  ))
                )}
              </details>
            )}
            <div className="next-step-box">
              <strong>{t.todayJobAction}</strong> {localizeJobAction(job, lang)}
            </div>
          </>
        )}
      </div>
      <div className="card job-hunt-card">
        <div className="card-head">
          <span className="verdict-badge verdict-ready">{zh ? "候選職缺" : "Candidate shortlist"} · {roles.length}</span>
        </div>
        {roles.length === 0 ? (
          <p className="muted">
            {zh
              ? "本機 Career 資料夾還沒有 shortlist.json。"
              : "No shortlist.json in the local Career folder yet."}
          </p>
        ) : (
          <>
            <input
              style={{ ...fieldStyle, marginBottom: 8 }}
              value={roleQuery}
              placeholder={zh ? "搜尋公司或職稱" : "Search company or title"}
              onChange={(event) => {
                const q = event.target.value;
                setRoleQuery(q);
                const index = roles.findIndex(r => (r.company + " " + r.title).toLowerCase().includes(q.trim().toLowerCase()));
                if (index >= 0 && index !== roleIndex) { setRoleIndex(index); setTrack(""); }
              }}
            />
            <select
              aria-label={zh ? "選擇職缺" : "Choose a role"}
              style={{ ...fieldStyle, marginBottom: 10, width: "100%" }}
              value={visibleRoles.some(r => r.index === roleIndex) ? roleIndex : ""}
              onChange={e => { setRoleIndex(Number(e.target.value)); setTrack(""); }}
            >
              <option disabled value="">{visibleRoles.length ? (zh ? "選擇職缺" : "Choose a role") : (zh ? "沒有符合的職缺" : "No matching roles")}</option>
              {visibleRoles.map(({ role, index }) => (
                <option key={index} value={index}>{role.company} · {role.title}</option>
              ))}
            </select>
            {selected && visibleRoles.some(r => r.index === roleIndex) && (
              <>
                <p className="job-progress">
                  {selected.title} · {zh ? "建議" : "Recommended"}{" "}
                  {(brief?.recommended ?? selected.recommended) === "backend"
                    ? "Full-Stack Backend"
                    : "AI Systems"}
                </p>
                <div className="tabs" style={{ display: "flex", marginBottom: 10 }}>
                  <button
                    type="button"
                    className={(track || brief?.track || selected.recommended) === "ai" ? "active" : ""}
                    onClick={() => setTrack("ai")}
                  >
                    AI Systems
                  </button>
                  <button
                    type="button"
                    className={(track || brief?.track || selected.recommended) === "backend" ? "active" : ""}
                    onClick={() => setTrack("backend")}
                  >
                    Full-Stack Backend
                  </button>
                </div>
                <div className="score-strip">
                  <div className="score-tile">
                    <span>{zh ? "已匹配" : "Matched"}</span>
                    <strong>{selected.matched.length ? selected.matched.join(", ") : "—"}</strong>
                  </div>
                  <div className="score-tile">
                    <span>{zh ? "缺少" : "Missing"}</span>
                    <strong>{selected.missing.length ? selected.missing.join(", ") : "—"}</strong>
                  </div>
                </div>
                <ul>
                  {(brief?.tips ?? []).map((tip) => (
                    <li key={tip}>{tip}</li>
                  ))}
                </ul>
                <textarea
                  style={{ ...fieldStyle, minHeight: 96 }}
                  value={summaryText}
                  onChange={(event) => setSummaryText(event.target.value)}
                />
                <div style={{ display: "flex", flexWrap: "wrap", gap: 8, marginTop: 8 }}>
                  <button type="button" onClick={() => void copySummary()}>
                    {zh ? "複製摘要" : "Copy summary"}
                  </button>
                  <button type="button" disabled={!docs.has("cv.docx")} onClick={() => void openDoc("cv.docx")}>
                    CV
                  </button>
                  <button type="button" disabled={!docs.has(resumeAlias)} onClick={() => void openDoc(resumeAlias)}>
                    {zh ? "選定履歷" : "Selected resume"}
                  </button>
                  <button type="button" disabled={!docs.has(letterAlias)} onClick={() => void openDoc(letterAlias)}>
                    {zh ? "求職信" : "Cover letter"}
                  </button>
                </div>
              </>
            )}
          </>
        )}
      </div>
    </section>
  );
}

function JobHuntPanel({
  lang,
  t,
  job,
  onRefresh,
  auCounts,
  auScoreError,
}: {
  lang: Lang;
  t: UiCopy;
  job?: JobHuntSummary;
  onRefresh: () => void;
  auCounts: AuCounts | null;
  auScoreError: string | null;
}) {
  const board = job as JobBoard | undefined;
  const tauri = isTauriRuntime();
  const [filter, setFilter] = useState<JobFilter>("all");
  const [editing, setEditing] = useState<string | null>(null);
  const [draftStatus, setDraftStatus] = useState("已投遞");
  const [draftNext, setDraftNext] = useState("");
  const [saving, setSaving] = useState(false);
  const [roleQuery, setRoleQuery] = useState("");
  const [roleIndex, setRoleIndex] = useState(0);
  const [track, setTrack] = useState("");
  const [brief, setBrief] = useState<CareerBrief | null>(null);
  const [summaryText, setSummaryText] = useState("");

  const shortlist = board?.shortlist;
  useEffect(() => {
    if (!tauri || !shortlist || shortlist.length === 0) {
      setBrief(null);
      return;
    }
    const index = Math.min(roleIndex, shortlist.length - 1);
    let cancelled = false;
    setBrief(null);
    setSummaryText("");
    void invoke<CareerBrief>("career_brief", { index, track })
      .then((next) => {
        if (cancelled) return;
        setBrief(next);
        setSummaryText(next.draft);
      })
      .catch(() => {
        if (!cancelled) setBrief(null);
      });
    return () => {
      cancelled = true;
    };
  }, [tauri, shortlist, roleIndex, track]);

  if (!job) {
    return (
      <section className="stack">
        {tauri && <MarketPanel lang={lang} />}
        <div className="card empty">
          <strong>{t.jobMissingTitle}</strong>
          <p className="muted">{t.jobMissingBody}</p>
        </div>
        <CareerTools lang={lang} applications={[]} onRefresh={onRefresh} />
      </section>
    );
  }

  if (tauri) {
    return (
      <section className="stack">
      <PrivateJobDashboard
        lang={lang}
        t={t}
        job={board ?? job}
        filter={filter}
        setFilter={setFilter}
        editing={editing}
        setEditing={setEditing}
        draftStatus={draftStatus}
        setDraftStatus={setDraftStatus}
        draftNext={draftNext}
        setDraftNext={setDraftNext}
        saving={saving}
        setSaving={setSaving}
        roleQuery={roleQuery}
        setRoleQuery={setRoleQuery}
        roleIndex={roleIndex}
        setRoleIndex={setRoleIndex}
        track={track}
        setTrack={setTrack}
        brief={brief}
        summaryText={summaryText}
        setSummaryText={setSummaryText}
        onRefresh={onRefresh}
        auCounts={auCounts}
        auScoreError={auScoreError}
      />
      <CareerTools lang={lang} applications={board?.applications ?? []} onRefresh={onRefresh} />
      </section>
    );
  }

  const countsKnown = job.source_present !== false;
  const showPostings =
    job.resume_score != null ||
    job.linkedin_score != null ||
    job.github_score != null ||
    job.market_postings > 0;
  const pct =
    job.weekly_target > 0
      ? Math.min(100, Math.round((job.applied_this_week / job.weekly_target) * 100))
      : 0;

  return (
    <section className="stack">
      <div className="card job-hunt-card">
        <div className="card-head">
          <span className="verdict-badge verdict-ready">{t.jobHuntBadge}</span>
          {showPostings && <span className="muted">{(lang === "zh" ? "本機樣本 " : "Sample ") + job.market_postings}</span>}
        </div>
        <div className="score-strip">
          <div className="score-tile">
            <span>{t.resumeLabel}</span>
            <strong>{formatJobScore(job.resume_score, t.scoreMissing)}</strong>
          </div>
          <div className="score-tile">
            <span>{t.linkedinLabel}</span>
            <strong>{formatJobScore(job.linkedin_score, t.scoreMissing)}</strong>
          </div>
          <div className="score-tile">
            <span>{t.githubLabel}</span>
            <strong>{formatJobScore(job.github_score, t.scoreMissing)}</strong>
          </div>
        </div>
        {countsKnown ? (
          <>
            <p className="job-progress">
              {t.weeklyProgress(job.applied_this_week, job.weekly_target, pct)}
            </p>
            <div className="bar bar-lg">
              <div className="fill fill-ready" style={{ width: `${pct}%` }} />
            </div>
            <div className="score-strip">
              <div className="score-tile">
                <span>{t.interviewsLabel}</span>
                <strong>{job.interviews}</strong>
              </div>
              <div className="score-tile">
                <span>{t.followupsLabel}</span>
                <strong>{job.followups_due}</strong>
              </div>
            </div>
            <div className="next-step-box">
              <strong>{t.todayJobAction}</strong> {localizeJobAction(job, lang)}
            </div>
          </>
        ) : (
          <div className="next-step-box">
            <strong>{t.jobMissingTitle}</strong>
            <p className="muted">{t.jobMissingBody}</p>
          </div>
        )}
      </div>
      <CareerTools lang={lang} applications={[]} onRefresh={onRefresh} />
    </section>
  );
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function App({profile}: {profile: Profile}) {
  const career = useReady("career");
  const [lang, setLang] = useState<Lang>(() =>
    localStorage.getItem("learnforge_lang") ? detectInitialLang() : profile.language || detectInitialLang());
  const [activeDemo, setActiveDemo] = useState<{
    name: string;
    url: string;
    repoUrl: string | null;
    caseStudyUrl: string | null;
  } | null>(null);
  const [tab, setTab] = useState<TabKey>("home");
  const [data, setData] = useState<DashboardState>(BASE_FALLBACK);
  const [snapshotReady, setSnapshotReady] = useState(false);
  const [answered, setAnswered] = useState<Record<string, number>>({});
  const [combo, setCombo] = useState(0);
  const [searchQuery, setSearchQuery] = useState("");
  const [activeTag, setActiveTag] = useState<string | null>(null);
  const [showAnswerMap, setShowAnswerMap] = useState<Record<string, boolean>>({});
  /** The short being rendered now; only one runs at a time. */
  const [shortJob, setShortJob] = useState<{ slug: string; step: number } | null>(null);
  /** Blob URLs of the shorts rendered in this session, by concept slug. */
  const [shortVideos, setShortVideos] = useState<Record<string, string>>({});
  const [expandedProject, setExpandedProject] = useState<string | null>(null);
  const [showSlopDrawer, setShowSlopDrawer] = useState(false);
  const [appliedRepos, setAppliedRepos] = useState<Record<string, boolean>>({});
  const [sprintRecallOpen, setSprintRecallOpen] = useState(false);
  const [soundMuted, setSoundMutedState] = useState<boolean>(isSoundMuted);
  const [flameJustLit, setFlameJustLit] = useState(false);
  const [xpPulsing, setXpPulsing] = useState(false);
  const flamePillRef = useRef<HTMLSpanElement | null>(null);
  const flameStateRef = useRef({ lit: false, streak: 0 });
  flameStateRef.current = {
    lit: !!data.status.flame_lit_today,
    streak: data.status.current_streak || 0,
  };

  const t = UI_COPY[lang];

  const isZh = lang === "zh";
  const repoHookFor = (concept: ConceptSummary) => {
    const project = data.projects[0]?.name;
    return isZh ? `在${project || "自己的專案"}中實作「${concept.title}」，並用一個測試驗證。` :
      `Try ${concept.title} in ${project || "your project"} and verify it with a test.`;
  };

  const toggleSound = () => {
    const next = !soundMuted;
    setSoundMutedState(next);
    setSoundMuted(next);
    if (!next) playClick();
  };

  const pulseXp = useCallback(() => {
    setXpPulsing(true);
    window.setTimeout(() => setXpPulsing(false), 380);
  }, []);

  const toggleLang = () => {
    playClick();
    const next: Lang = lang === "zh" ? "en" : "zh";
    setLang(next);
    window.localStorage.setItem("learnforge_lang", next);
    document.documentElement.lang = next === "zh" ? "zh-Hant" : "en";
  };

  useEffect(() => {
    document.documentElement.lang = lang === "zh" ? "zh-Hant" : "en";
  }, [lang]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setShowSlopDrawer(false);
        setActiveDemo(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const flash = useCallback((msg: string, kind: "default" | "success" | "error" = "default") => {
    if (kind === "success") {
      sonnerToast.success(msg);
    } else if (kind === "error") {
      sonnerToast.error(msg);
    } else {
      sonnerToast(msg);
    }
  }, []);

  const refresh = useCallback(async () => {
    if (isTauriRuntime()) {
      try {
        const payload = await invoke<DashboardState>("get_dashboard_state");
        setData(payload);
        setSnapshotReady(true);
      } catch (err) {
        flash(String(err));
      }
      return;
    }

    setSnapshotReady(true);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Menu bar tray actions ("Start Today's Quest" / "Review Due Cards") jump
  // straight to a tab with fresh state.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const tabs: TabKey[] = ["network", "projects", "jobs", "channels", "quest", "wiki", "health"];
    const pending = listen<string>("navigate", (event) => {
      const next = event.payload as TabKey;
      if (tabs.includes(next) && (next !== "jobs" || career)) setTab(next);
      void refresh();
    });
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, [refresh]);

  const activeConcepts = data.concepts;
  const activeQuizzes = data.quizzes;
  const activeReviews = data.reviews;
  const activeHints = data.hints;
  const activeSlopLog = data.slop_log ?? [];
  const slopBlockedToday = data.status.slop_blocked_today ?? activeSlopLog.length;

  const sprintConcept = useMemo(() => {
    const sorted = [...activeConcepts].sort((a, b) => b.signal_score - a.signal_score);
    return sorted[0] ?? null;
  }, [activeConcepts]);

  const sprintQuiz = useMemo(() => {
    if (!sprintConcept) return activeQuizzes[0] ?? null;
    return (
      activeQuizzes.find((q) => q.concept_slug === sprintConcept.slug) ??
      activeQuizzes[0] ??
      null
    );
  }, [activeQuizzes, sprintConcept]);

  const lightFlameLocal = useCallback(
    (originEl?: HTMLElement | null): boolean => {
      if (flameStateRef.current.lit) return false;
      const nextStreak = flameStateRef.current.streak + 1;
      const hitMilestone = nextStreak > 0 && nextStreak % 7 === 0;
      flameStateRef.current = { lit: true, streak: nextStreak };

      setData((prev) => {
        if (prev.status.flame_lit_today) return prev;
        let freezes = prev.status.streak_freezes ?? 0;
        if (hitMilestone) {
          freezes = Math.min(2, freezes + 1);
        }
        return {
          ...prev,
          status: {
            ...prev.status,
            current_streak: nextStreak,
            flame_lit_today: true,
            streak_freezes: freezes,
          },
        };
      });

      setFlameJustLit(true);
      window.setTimeout(() => setFlameJustLit(false), 900);
      playFlameIgnite();
      if (hitMilestone) {
        burstMilestone();
        spawnFloatingXp("❄ +1 STREAK FREEZE!", flamePillRef.current, "flame");
      } else {
        burstFlameIgnite(originEl ?? flamePillRef.current);
        spawnFloatingXp("🔥 FLAME LIT!", flamePillRef.current, "flame");
      }
      return true;
    },
    [],
  );

  const handleApplyToRepo = (
    conceptId: string,
    slug: string,
    originEl?: HTMLElement | null,
  ) => {
    if (appliedRepos[conceptId]) return;
    if (isTauriRuntime()) {
      // Persist in SQLite; on failure (e.g. demo concept not in the DB) keep the
      // optimistic local update below.
      void invoke("apply_to_repo", { slug, project: null })
        .then(() => refresh())
        .catch(() => undefined);
    }
    setAppliedRepos((prev) => ({ ...prev, [conceptId]: true }));
    setData((prev) => ({
      ...prev,
      status: {
        ...prev.status,
        total_xp: prev.status.total_xp + BUILDER_APPLY_XP,
      },
    }));
    const ignitedNow = lightFlameLocal(originEl);
    if (!ignitedNow) {
      playBuilderApply();
      burstBuilderReward(originEl);
    }
    pulseXp();
    spawnFloatingXp(`+${BUILDER_APPLY_XP} Builder XP`, originEl, "builder");
    flash(
      isZh
        ? `🛠️ 已標記套用到 Repo · +${BUILDER_APPLY_XP} Builder XP`
        : `🛠️ Applied to repo · +${BUILDER_APPLY_XP} Builder XP`,
      "success",
    );
  };

  const allTags = useMemo(() => {
    const set = new Set<string>();
    for (const c of activeConcepts) {
      set.add(c.skill_domain);
      for (const tag of c.tags) set.add(tag);
    }
    return Array.from(set).sort();
  }, [activeConcepts]);

  const filteredConcepts = useMemo(() => {
    return activeConcepts.filter((c) => {
      if (activeTag) {
        const match =
          c.skill_domain === activeTag || c.category === activeTag || c.tags.includes(activeTag);
        if (!match) return false;
      }
      if (!searchQuery.trim()) return true;
      const haystack = `${c.title} ${c.tldr} ${c.mental_model} ${c.tags.join(" ")} ${c.real_world_cases
        .map((r) => `${r.company_or_system} ${r.problem}`)
        .join(" ")}`.toLowerCase();
      return haystack.includes(searchQuery.toLowerCase());
    });
  }, [activeConcepts, activeTag, searchQuery]);

  const handleAnswerQuiz = async (
    quizId: string,
    optionIdx: number,
    correctIdx: number,
    skillDomain: string,
    baseXp: number,
    originEl?: HTMLElement | null,
  ) => {
    if (answered[quizId] !== undefined) return;
    setAnswered((prev) => ({ ...prev, [quizId]: optionIdx }));
    if (optionIdx === correctIdx) {
      const nextCombo = combo + 1;
      setCombo(nextCombo);
      const earned = baseXp + Math.min(nextCombo, 5) * 10;
      const ignitedNow = lightFlameLocal(originEl);
      if (!ignitedNow) {
        playSuccess(nextCombo);
      }
      pulseXp();
      spawnFloatingXp(
        nextCombo >= 2 ? `+${earned} XP · ${nextCombo}x 🔥` : `+${earned} XP`,
        originEl,
        nextCombo >= 2 ? "combo" : "xp",
      );
      if (isTauriRuntime()) {
        await invoke("complete_quiz", { skillDomain, xp: earned, incrementStage: true });
        await refresh();
      } else {
        setData((prev) => ({
          ...prev,
          status: {
            ...prev.status,
            total_xp: prev.status.total_xp + earned,
            today_stages_completed: Math.min(3, prev.status.today_stages_completed + 1),
          },
        }));
      }
      flash(t.toastCorrect(nextCombo, earned), "success");
    } else {
      setCombo(0);
      playError();
      flash(t.toastWrong, "error");
    }
  };

  const handleReview = async (
    slug: string,
    rating: "again" | "hard" | "good" | "easy",
    originEl?: HTMLElement | null,
  ) => {
    if (rating === "good" || rating === "easy") {
      const ignitedNow = lightFlameLocal(originEl);
      if (!ignitedNow) playSuccess(1);
      spawnFloatingXp(rating === "easy" ? "⚡ Easy +XP" : "✓ Recall +XP", originEl, "xp");
      pulseXp();
    } else {
      playClick();
    }
    if (isTauriRuntime()) {
      const nextDate = await invoke<string>("submit_review", { slug, rating });
      await refresh();
      flash(t.toastReviewed(rating, nextDate), "success");
    } else {
      flash(t.toastReviewed(rating), "success");
    }
  };

  const [radarSnoozedUntil, setRadarSnoozedUntil] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    invoke<{ snoozed_until: string | null }>("radar_snooze_state")
      .then((r) => setRadarSnoozedUntil(r.snoozed_until))
      .catch(() => undefined);
  }, [data.hints]);

  const [radarStatus, setRadarStatus] = useState<RadarStatus | null>(null);

  // The tray and the background watcher change this too, so follow their event.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const load = () =>
      invoke<RadarStatus>("radar_status")
        .then((r) => {
          setRadarStatus(r);
          setRadarSnoozedUntil(r.snoozed_until);
        })
        .catch(() => undefined);
    void load();
    const pending = listen("radar-changed", () => void load());
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, []);

  const handleRadarToggle = async (enabled: boolean) => {
    try {
      setRadarStatus(await invoke<RadarStatus>("set_radar_enabled", { enabled }));
    } catch (err) {
      flash(String(err), "error");
    }
  };

  const handleRadarSnooze = async (snooze: boolean) => {
    if (!isTauriRuntime()) {
      setRadarSnoozedUntil(snooze ? new Date(Date.now() + 2 * 3600_000).toISOString() : null);
      return;
    }
    try {
      const r = snooze
        ? await invoke<{ snoozed_until: string | null }>("snooze_radar", { hours: 2 })
        : await invoke<{ snoozed_until: string | null }>("resume_radar");
      setRadarSnoozedUntil(r.snoozed_until);
      flash(
        snooze
          ? lang === "zh"
            ? "雷達已靜音 2 小時"
            : "Radar snoozed for 2h"
          : lang === "zh"
            ? "雷達已恢復"
            : "Radar resumed",
      );
    } catch (err) {
      flash(String(err), "error");
    }
  };

  const handleOpenHintCard = async (hintId: string) => {
    if (!isTauriRuntime()) {
      flash(lang === "zh" ? "桌面版才能開啟知識卡" : "Open cards in the desktop app");
      return;
    }
    try {
      await invoke("open_hint_card", { hintId });
    } catch (err) {
      flash(String(err), "error");
    }
  };

  const handleRateHint = async (hintId: string, feedback: "helpful" | "dismissed") => {
    if (isTauriRuntime()) {
      try {
        const outcome = await invoke<{ xp_awarded: number }>("rate_hint", { hintId, feedback });
        await refresh();
        if (feedback === "helpful" && outcome.xp_awarded === 0) {
          flash(lang === "zh" ? "這則提示已領過 XP" : "XP already awarded for this hint");
          return;
        }
      } catch (err) {
        flash(String(err), "error");
        return;
      }
    } else {
      setData((prev) => ({
        ...prev,
        hints: activeHints.map((h) => (h.id === hintId ? { ...h, user_feedback: feedback } : h)),
        status:
          feedback === "helpful"
            ? { ...prev.status, total_xp: prev.status.total_xp + 30 }
            : prev.status,
      }));
    }
    flash(feedback === "helpful" ? t.toastHelpful : t.toastDismissed);
  };

  const handleGenerateShort = async (slug: string) => {
    if (!isTauriRuntime()) {
      flash(t.toastShortWeb);
      return;
    }
    if (shortJob) return;
    setShortJob({ slug, step: 0 });
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<[string, number]>("short-progress", ({ payload }) => {
        if (payload[0] === slug) setShortJob({ slug, step: payload[1] });
      });
      const mp4 = await invoke<ArrayBuffer>("generate_short", { slug });
      const url = URL.createObjectURL(new Blob([mp4], { type: "video/mp4" }));
      setShortVideos((prev) => {
        if (prev[slug]) URL.revokeObjectURL(prev[slug]);
        return { ...prev, [slug]: url };
      });
      flash(`🎬 brain/media/${slug}-short.mp4`);
    } catch (err) {
      flash(String(err), "error");
    } finally {
      unlisten?.();
      setShortJob(null);
    }
  };

  return (
    <div className={`shell ${snapshotReady ? "is-ready" : "is-loading"}`}>
      <header className="topbar">
        <div className="brand">
          <div className="logo" aria-hidden>
            <img src="/logo-mark.png" alt="" width={40} height={40} />
          </div>
          <div>
            <h1>HengentOS</h1>
            <p className="subtitle">{isTauriRuntime() ? profile.name || t.subtitle : isZh ? "互動示範 · 虛構資料" : "Interactive demo · Sample data"}</p>
          </div>
        </div>
        <div className="hud-pills">
          <span
            ref={flamePillRef}
            className={`pill streak flame-pill ${data.status.flame_lit_today ? "lit" : ""} ${flameJustLit ? "just-lit" : ""}`}
            title={
              isZh
                ? "每日學習火焰：完成 1 次 FSRS / Quiz / Apply to Repo 即可點燃"
                : "Daily Learning Flame — light with 1 FSRS / Quiz / Apply to Repo"
            }
          >
            <span className="pill-label">🔥 flame</span>{" "}
            <NumberFlow value={data.status.current_streak} suffix="d" />
            {(data.status.streak_freezes ?? 0) > 0 && (
              <span className="freeze-chip">❄×{data.status.streak_freezes}</span>
            )}
          </span>
          {combo >= 2 && (
            <span
              className="pill combo-pill"
              title={isZh ? "連續答對加成" : "Active answer combo streak"}
            >
              ⚡ {combo}x
            </span>
          )}
          <button
            type="button"
            className="pill slop-shield-pill"
            onClick={() => {
              playClick();
              setShowSlopDrawer(true);
            }}
            title={isZh ? "開啟今日 Anti-Slop 攔截抽屜" : "Open today's Slop Shield quarantine drawer"}
          >
            <span className="pill-label">🛡️ shield</span>
            {isZh ? (
              <>
                攔截 <NumberFlow value={slopBlockedToday} /> 則標題黨
              </>
            ) : (
              <>
                Blocked <NumberFlow value={slopBlockedToday} /> hype items today
              </>
            )}
          </button>
          <span className={`pill xp ${xpPulsing ? "xp-pulse" : ""}`}>
            <span className="pill-label">xp</span> <NumberFlow value={data.status.total_xp} />
          </span>
          {isTauriRuntime() && snapshotReady && <span className="pill health">
            <span className="pill-label">ram</span>{" "}
            <NumberFlow value={Math.round(data.health.ram_usage_percent)} suffix="%" />
          </span>}
          <button
            type="button"
            className="lang-toggle sound-toggle"
            onClick={toggleSound}
            aria-label={soundMuted ? "Unmute tactile sound effects" : "Mute tactile sound effects"}
            title={
              soundMuted
                ? isZh
                  ? "開啟互動音效"
                  : "Enable sound effects"
                : isZh
                  ? "靜音互動音效"
                  : "Mute sound effects"
            }
          >
            {soundMuted ? "🔇" : "🔊"}
          </button>
          <button
            type="button"
            className="lang-toggle"
            onClick={toggleLang}
            aria-label="Switch language between English and Traditional Chinese"
            title={lang === "zh" ? "Switch to English" : "切換成繁體中文"}
          >
            <span className={lang === "zh" ? "lang-active" : ""}>繁中</span>
            <span className="lang-sep">/</span>
            <span className={lang === "en" ? "lang-active" : ""}>EN</span>
          </button>
        </div>
      </header>

      <nav className="tabs" aria-label="Primary">
        <button
          className={tab === "home" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("home");
          }}
        >
          {t.tabHome}
        </button>
        <button
          className={tab === "network" ? "active" : ""}
          onClick={() => setTab("network")}
          aria-current={tab === "network" ? "page" : undefined}
        >
          {lang === "zh" ? "網路" : "Network"}
        </button>
        <button
          className={tab === "projects" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("projects");
          }}
        >
          {t.tabProjects} <em>{snapshotReady ? data.projects.length : "…"}</em>
        </button>
        {career && <button
          className={tab === "jobs" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("jobs");
          }}
        >
          {t.tabJobs}
          <em>{jobTabCount(data.job_hunt)}</em>
        </button>}
        <button
          className={tab === "channels" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("channels");
          }}
        >
          {t.tabChannels}
        </button>
        <button
          className={tab === "quest" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("quest");
          }}
        >
          {t.tabQuest} <em>{data.status.today_stages_completed}/3</em>
        </button>
        <button
          className={tab === "wiki" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("wiki");
          }}
        >
          {t.tabWiki}
        </button>
        <button
          className={tab === "health" ? "active" : ""}
          onClick={() => {
            playClick();
            setTab("health");
          }}
        >
          Mac
        </button>
      </nav>

      <Toaster
        position="bottom-right"
        theme="dark"
        richColors
        toastOptions={{
          className: "lf-sonner-toast",
        }}
      />

      {showSlopDrawer && (
        <div
          className="slop-drawer-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Slop Shield quarantine"
          onClick={() => setShowSlopDrawer(false)}
        >
          <aside className="slop-drawer" onClick={(e) => e.stopPropagation()}>
            <div className="card-head">
              <div>
                <h3>
                  {isZh
                    ? `🛡️ Slop Shield：今日攔截 ${slopBlockedToday} 則`
                    : `🛡️ Slop Shield: Blocked ${slopBlockedToday} hype items today`}
                </h3>
                <p className="muted">
                  {isZh
                    ? "以下為 crates/ai/src/slop.rs 精確拒絕理由（quarantine drawer）"
                    : "Exact rejection reasons from crates/ai/src/slop.rs"}
                </p>
              </div>
              <button type="button" className="btn-ghost" onClick={() => setShowSlopDrawer(false)}>
                ✕
              </button>
            </div>
            <div className="slop-log-box">
              {activeSlopLog.map((item) => (
                <div key={item.id} className="slop-row">
                  <div className="card-head">
                    <span className="slop-score-pill">Signal {item.signal_score}/100</span>
                    <span className="muted">{item.source_name}</span>
                  </div>
                  <strong className="slop-title">{item.title}</strong>
                  <ul className="slop-reason-list">
                    {item.reasons.map((reason) => (
                      <li key={reason}>
                        <code>{reason}</code>
                      </li>
                    ))}
                  </ul>
                </div>
              ))}
            </div>
          </aside>
        </div>
      )}

      <main className="content">
        {tab === "home" && isTauriRuntime() && <Modules lang={lang} />}
        {tab === "home" && (
          <CommandCenter
            lang={lang}
            isDemo={!isTauriRuntime()}
            onOpenTab={setTab}
          />
        )}

        {tab === "network" && (
          <NetworkPanel lang={lang} isDemo={!isTauriRuntime()} />
        )}

        {(tab === "quest" || tab === "channels" || tab === "wiki") && sprintConcept && (
          <article className="card sprint-card">
            <div className="card-head">
              <div className="badge-group">
                <span className="verdict-badge verdict-ready">
                  {isZh ? "⚡ 5 分鐘班休 Sprint" : "⚡ 5-Min Shift-Break Sprint"}
                </span>
                <SignalBadge
                  score={sprintConcept.signal_score}
                  tags={evidenceTagsFor(sprintConcept)}
                />
              </div>
              <span className="muted">
                {data.status.flame_lit_today
                  ? isZh
                    ? "🔥 今日火焰已點燃"
                    : "🔥 Flame lit today"
                  : isZh
                    ? "完成下方任一動作即可點燃火焰"
                    : "Any action below lights today's flame"}
              </span>
            </div>
            <h3>{sprintConcept.title}</h3>
            <p className="tldr">{sprintConcept.tldr}</p>
            {sprintQuiz && (
              <div className="sprint-recall">
                <strong>{isZh ? "1 題主動回想" : "1 recall question"}</strong>
                {!sprintRecallOpen ? (
                  <button
                    type="button"
                    className="btn-primary"
                    onClick={() => setSprintRecallOpen(true)}
                  >
                    {isZh ? "顯示題目（~2 分鐘）" : "Reveal question (~2 min)"}
                  </button>
                ) : (
                  <>
                    <p className="prompt">{sprintQuiz.prompt}</p>
                    <div className="options">
                      {sprintQuiz.options.map((opt, idx) => {
                        const chosen = answered[sprintQuiz.id];
                        const stateClass =
                          chosen === undefined
                            ? ""
                            : idx === sprintQuiz.correct_index
                              ? "correct"
                              : idx === chosen
                                ? "wrong"
                                : "";
                        return (
                          <button
                            key={idx}
                            type="button"
                            className={`opt-btn ${stateClass}`}
                            onClick={(e) => {
                              void handleAnswerQuiz(
                                sprintQuiz.id,
                                idx,
                                sprintQuiz.correct_index,
                                sprintQuiz.skill_domain,
                                sprintQuiz.xp_reward,
                                e.currentTarget,
                              );
                            }}
                          >
                            {String.fromCharCode(65 + idx)}. {opt}
                          </button>
                        );
                      })}
                    </div>
                  </>
                )}
              </div>
            )}
            <div className="sprint-repo-hook">
              <strong>{isZh ? "1 行 Repo Hook" : "1 concrete repo hook"}</strong>
              <p className="muted">{repoHookFor(sprintConcept)}</p>
              <button
                type="button"
                className="btn-primary"
                disabled={!!appliedRepos[sprintConcept.id]}
                onClick={(e) => handleApplyToRepo(sprintConcept.id, sprintConcept.slug, e.currentTarget)}
              >
                {appliedRepos[sprintConcept.id]
                  ? isZh
                    ? `已套用 · +${BUILDER_APPLY_XP} XP`
                    : `Applied · +${BUILDER_APPLY_XP} XP`
                  : isZh
                    ? `Applied in code → +${BUILDER_APPLY_XP} Builder XP`
                    : `Applied in code → +${BUILDER_APPLY_XP} Builder XP`}
              </button>
            </div>
          </article>
        )}

        {(tab === "channels" || tab === "wiki" || tab === "quest") && !data.concepts.length &&
          <div className="card empty">{isZh ? "尚無學習紀錄。加入來源並執行第一次摘要。" : "No learning history yet. Add a source and run your first digest."}</div>}
        {tab === "channels" && data.concepts.length > 0 && (
          <ChannelWorlds
            lang={lang}
            concepts={data.concepts}
            quizzes={data.quizzes}
            slopLog={activeSlopLog}
            onStageCleared={(xp, stageTitle) => {
              setData((prev) => ({
                ...prev,
                status: {
                  ...prev.status,
                  total_xp: prev.status.total_xp + xp,
                  today_stages_completed: Math.min(3, prev.status.today_stages_completed + 1),
                },
              }));
              lightFlameLocal();
              playFlameIgnite();
              burstMilestone();
              pulseXp();
              spawnFloatingXp(`🏆 +${xp} XP`, null, "combo");
              flash(t.toastStageCleared(stageTitle, xp), "success");
              if (isTauriRuntime()) {
                void invoke("complete_quiz", {
                  skillDomain: "ai_workflow",
                  xp,
                  incrementStage: true,
                }).catch(() => {});
              }
            }}
          />
        )}

        {tab === "projects" && (
          <section className="stack">
              <div className="section-note">
                <strong>{t.projectsNoteStrong}</strong>
                {t.projectsNoteBody}
              </div>

            {!snapshotReady ? (
              <div className="card empty">
                {lang === "zh" ? "載入專案中…" : "Loading projects…"}
              </div>
            ) : data.projects.length === 0 ? (
              <div className="card empty">{t.noProjectsSnapshot}</div>
            ) : (
              data.projects.map((p) => {
                const isOpen = expandedProject === p.id;
                const verdictClass = p.ready_to_deploy ? "verdict-ready" : "verdict-wip";
                return (
                  <article key={p.id} className="card project-card">
                    <div className="card-head">
                      <div className="badge-group">
                        <span className={`verdict-badge ${verdictClass}`}>{p.ship_verdict}</span>
                        <span className="diff-badge">{p.role_focus}</span>
                      </div>
                      <strong className="pct-label">{p.completeness_pct}%</strong>
                    </div>

                    <h3>{p.name}</h3>
                    <p className="tldr">{p.core_pain_solved}</p>

                    <div className="bar bar-lg">
                      <div
                        className={`fill ${p.ready_to_deploy ? "fill-ready" : ""}`}
                        style={{ width: `${p.completeness_pct}%` }}
                      />
                    </div>

                    <>
                        <div className="next-step-box">
                          <strong>{t.nextStepLabel}</strong> {localizeProjectStep(p, lang)}
                        </div>

                        <div className="project-meta">
                          {p.git_branch && (
                            <span>
                              {t.branchLabel}: <code>{p.git_branch}</code> · {t.uncommittedLabel}:{" "}
                              {p.uncommitted_files}
                              {p.days_since_last_commit !== null
                                ? ` · ${t.lastCommitDays(p.days_since_last_commit)}`
                                : ""}
                            </span>
                          )}
                        </div>
                    </>

                    <div className="card-footer">
                      <div className="inline-tags">
                        {p.target_stack.map((st) => (
                          <span key={st} className="mini-tag static-tag">
                            {st}
                          </span>
                        ))}
                      </div>
                      <div className="hint-actions">
                        {p.demo_url && (
                          <button
                            type="button"
                            className="btn-demo"
                            onClick={() =>
                              setActiveDemo({
                                name: p.name,
                                url: p.demo_url!,
                                repoUrl: p.repo_url,
                                caseStudyUrl: p.case_study_url ?? null,
                              })
                            }
                          >
                            {lang === "zh" ? "▶ 觀看 45s 實機 Demo" : "▶ Watch 45s Demo"}
                          </button>
                        )}
                        {p.case_study_url && (
                          <a
                            className="btn-ghost link-btn"
                            href={p.case_study_url}
                            target="_blank"
                            rel="noreferrer"
                          >
                            {lang === "zh" ? "📖 問題與解法文件" : "📖 Case Study"}
                          </a>
                        )}
                        {p.live_url && (
                          <a className="btn-primary link-btn" href={p.live_url} target="_blank" rel="noreferrer">
                            {t.openLiveDemo}
                          </a>
                        )}
                        {p.repo_url && (
                          <a className="btn-ghost link-btn" href={p.repo_url} target="_blank" rel="noreferrer">
                            GitHub
                          </a>
                        )}
                        <button className="btn-ghost" onClick={() => setExpandedProject(isOpen ? null : p.id)}>
                          {isOpen ? t.collapseChecks : t.expandChecks}
                        </button>
                      </div>
                    </div>

                    {isOpen && (
                      <div className="checks-list">
                        {p.checks.map((ch) => (
                          <div key={ch.key} className="check-row">
                            <span>
                              {ch.passed ? "✅" : "⬜"} <strong>{ch.label}</strong> ({ch.weight}%)
                            </span>
                            <small className="muted">{ch.detail}</small>
                          </div>
                        ))}
                      </div>
                    )}
                  </article>
                );
              })
            )}
          </section>
        )}

        {career && tab === "jobs" && (
          <JobHuntPanel
            lang={lang}
            t={t}
            job={data.job_hunt}
            onRefresh={() => void refresh()}
            auCounts={data.au_counts ?? null}
            auScoreError={data.au_score_error ?? null}
          />
        )}

        {tab === "quest" && (
          <section className="stack">
            <div className="quest-banner">
              <h2>{t.questTitle}</h2>
              <div className="stage-grid">
                <div className={`stage ${data.status.today_stages_completed >= 1 ? "done" : ""}`}>
                  <span>Stage 1 · Scout</span>
                  <strong>{t.stage1Desc}</strong>
                  <small>+20 XP</small>
                </div>
                <div className={`stage ${data.status.today_stages_completed >= 2 ? "done" : ""}`}>
                  <span>Stage 2 · Boss Quiz</span>
                  <strong>{t.stage2Desc}</strong>
                  <small>+50 XP + Combo</small>
                </div>
                <div className={`stage ${data.status.today_stages_completed >= 3 ? "done" : ""}`}>
                  <span>Stage 3 · Recall / Ship</span>
                  <strong>{t.stage3Desc}</strong>
                  <small>+100 XP</small>
                </div>
              </div>
            </div>

            {activeQuizzes.map((q) => {
              const chosen = answered[q.id];
              return (
                <article key={q.id} className="card quiz-card">
                  <div className="card-head">
                    <span className="badge">{q.skill_domain}</span>
                    <span className="xp-tag">+{q.xp_reward} XP</span>
                  </div>
                  <h3>{q.concept_title}</h3>
                  <p className="prompt">{q.prompt}</p>
                  <div className="options">
                    {q.options.map((opt, idx) => {
                      const stateClass =
                        chosen === undefined
                          ? ""
                          : idx === q.correct_index
                            ? "correct"
                            : idx === chosen
                              ? "wrong"
                              : "";
                      return (
                        <button
                          key={idx}
                          className={`opt-btn ${stateClass}`}
                          onClick={(e) =>
                            void handleAnswerQuiz(
                              q.id,
                              idx,
                              q.correct_index,
                              q.skill_domain,
                              q.xp_reward,
                              e.currentTarget,
                            )
                          }
                        >
                          {String.fromCharCode(65 + idx)}. {opt}
                        </button>
                      );
                    })}
                  </div>
                  {chosen !== undefined && (
                    <div className="explanation">
                      <strong>{t.explanationLabel}</strong> {q.explanation}
                    </div>
                  )}
                </article>
              );
            })}

            <h3 className="subhead">{t.fsrsHeading}</h3>
            {activeReviews.map((r) => {
              const revealed = !!showAnswerMap[r.concept_slug];
              return (
                <article key={r.concept_slug} className="card">
                  <div className="card-head">
                    <span className="badge">{r.skill_domain}</span>
                    <span className="muted">
                      {t.scheduledLabel}: {r.due_at.slice(0, 10)} · {t.repsLabel(r.reps)}
                    </span>
                  </div>
                  <h3>{r.title}</h3>
                  <MermaidDiagram chart={r.mermaid_diagram} />
                  {!revealed ? (
                    <button
                      className="btn-primary"
                      onClick={() => setShowAnswerMap((m) => ({ ...m, [r.concept_slug]: true }))}
                    >
                      {t.revealRecall}
                    </button>
                  ) : (
                    <>
                      <p className="tldr">{r.tldr}</p>
                      <div className="rating-row">
                        <button
                          className="rate again"
                          onClick={(e) => void handleReview(r.concept_slug, "again", e.currentTarget)}
                        >
                          {t.rateAgain}
                        </button>
                        <button
                          className="rate hard"
                          onClick={(e) => void handleReview(r.concept_slug, "hard", e.currentTarget)}
                        >
                          {t.rateHard}
                        </button>
                        <button
                          className="rate good"
                          onClick={(e) => {
                            void handleReview(r.concept_slug, "good", e.currentTarget);
                          }}
                        >
                          {t.rateGood}
                        </button>
                        <button
                          className="rate easy"
                          onClick={(e) => {
                            void handleReview(r.concept_slug, "easy", e.currentTarget);
                          }}
                        >
                          {t.rateEasy}
                        </button>
                      </div>
                    </>
                  )}
                </article>
              );
            })}
          </section>
        )}

        {tab === "wiki" && (
          <section className="stack">
            {data.courses.length > 0 && (
              <>
                <h3 className="subhead">{t.coursesHeading}</h3>
                <div className="course-grid">
                  {data.courses.map((c) => {
                    const nudge = localizeCourseNudge(c, lang);
                    return (
                      <div key={c.id} className="skill-card">
                        <div className="skill-top">
                          <strong>{c.platform}</strong>
                          <span className="badge">{c.progress_pct}%</span>
                        </div>
                        <small className="muted">{c.title}</small>
                        <div className="bar">
                          <div className="fill" style={{ width: `${c.progress_pct}%` }} />
                        </div>
                        <div className="course-foot">
                          <small>
                            {t.lessonsCount(c.completed_lessons, c.total_lessons)}
                            {c.last_lesson ? ` · ${c.last_lesson}` : ""}
                          </small>
                          <a className="resume-link" href={c.resume_url} target="_blank" rel="noreferrer">
                            {t.resumeCourse}
                          </a>
                        </div>
                        {nudge && <small className="nudge-text">⏱ {nudge}</small>}
                      </div>
                    );
                  })}
                </div>
              </>
            )}

            <h3 className="subhead">{t.skillWikiHeading}</h3>
            <div className="skill-grid">
              {data.skill_tree.map((s) => (
                <div key={s.domain} className="skill-card">
                  <div className="skill-top">
                    <strong>{s.label}</strong>
                    <span className="badge">Lv.{s.level}</span>
                  </div>
                  <div className="bar">
                    <div className="fill" style={{ width: `${s.progress_pct}%` }} />
                  </div>
                  <small>
                    {s.xp} XP · {t.cardsCount(s.concepts_count)}
                  </small>
                </div>
              ))}
            </div>

            <input
              className="search-input"
              placeholder={t.searchPlaceholder}
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />

            <div className="tag-bar">
              <button className={`tag-chip ${activeTag === null ? "active" : ""}`} onClick={() => setActiveTag(null)}>
                {t.allTags}
              </button>
              {allTags.map((tag) => (
                <button
                  key={tag}
                  className={`tag-chip ${activeTag === tag ? "active" : ""}`}
                  onClick={() => setActiveTag(activeTag === tag ? null : tag)}
                >
                  #{tag}
                </button>
              ))}
            </div>

            {filteredConcepts.map((c) => (
              <article key={c.id} className="card">
                <div className="card-head">
                  <div className="badge-group">
                    <span className="badge">{c.skill_domain}</span>
                    <SignalBadge score={c.signal_score} tags={evidenceTagsFor(c)} />
                    <span className="diff-badge">{c.difficulty}</span>
                  </div>
                  <span className="muted">{c.source_name}</span>
                </div>
                <h3>{c.title}</h3>
                <p className="tldr">{c.tldr}</p>
                <p className="muted">{c.mental_model}</p>
                <MermaidDiagram chart={c.mermaid_diagram} />

                {c.real_world_cases.length > 0 && (
                  <div className="cases-block">
                    <h4>{t.casesHeading}</h4>
                    {c.real_world_cases.map((rc, i) => (
                      <div key={i} className="case-item">
                        <strong>{rc.company_or_system}</strong>
                        <p>
                          <span className="case-label">{t.problemLabel}</span>
                          {rc.problem}
                        </p>
                        <p>
                          <span className="case-label">{t.solutionLabel}</span>
                          {rc.how_concept_solves_it}
                        </p>
                        <p className="pitch">
                          <strong>Interview Pitch:</strong> &ldquo;{rc.interview_pitch}&rdquo;
                        </p>
                      </div>
                    ))}
                  </div>
                )}

                <div className="repo-apply-row">
                  <p className="muted">{repoHookFor(c)}</p>
                  <button
                    type="button"
                    className="btn-primary"
                    disabled={!!appliedRepos[c.id]}
                    onClick={(e) => handleApplyToRepo(c.id, c.slug, e.currentTarget)}
                  >
                    {appliedRepos[c.id]
                      ? `+${BUILDER_APPLY_XP} XP ✓`
                      : `Applied in code → +${BUILDER_APPLY_XP} Builder XP`}
                  </button>
                </div>

                <div className="card-footer">
                  <div className="inline-tags">
                    {c.tags.map((tag) => (
                      <button key={tag} className="mini-tag" onClick={() => setActiveTag(tag)}>
                        #{tag}
                      </button>
                    ))}
                  </div>
                  <button
                    className="btn-ghost"
                    disabled={shortJob !== null}
                    onClick={() => void handleGenerateShort(c.slug)}
                  >
                    {shortJob?.slug === c.slug ? shortStageLabel(shortJob.step, lang) : t.shortVideoBtn}
                  </button>
                </div>
                {shortJob?.slug === c.slug && (
                  <progress
                    max={4}
                    value={shortJob.step + 0.5}
                    aria-label={shortStageLabel(shortJob.step, lang)}
                    style={{ width: "100%", marginTop: 12 }}
                  />
                )}
                {shortVideos[c.slug] && (
                  <video
                    key={shortVideos[c.slug]}
                    src={shortVideos[c.slug]}
                    controls
                    autoPlay
                    playsInline
                    style={{ width: "100%", marginTop: 12, borderRadius: 12 }}
                  />
                )}
              </article>
            ))}
          </section>
        )}

        {tab === "health" && <MacCenter zh={isZh} demo={!isTauriRuntime()} />}
        {snapshotReady && tab === "health" && (
          <section className="stack">
            <ResourceMonitor lang={lang} isDemo={!isTauriRuntime()} />
            <details>
              <summary>{isZh ? "上次系統快照與模型狀態" : "Last system snapshot and model status"}</summary>
              <div className="metric-grid">
                <div className="metric-card">
                  <span>{t.cpuLabel}</span>
                  <strong>{data.health.cpu_usage_percent.toFixed(1)}%</strong>
                  <small>{t.cpuLimit}</small>
                </div>
                <div className="metric-card">
                  <span>{t.ramLabel}</span>
                  <strong>
                    {data.health.ram_used_gb.toFixed(1)} / {data.health.ram_total_gb.toFixed(0)} GB
                  </strong>
                  <small>
                    {data.health.ram_usage_percent.toFixed(1)}% · Pressure: {data.health.memory_pressure}
                  </small>
                </div>
                <div className="metric-card">
                  <span>{t.ollamaLabel}</span>
                  <strong>{data.health.ollama_rss_mb.toFixed(0)} MB</strong>
                  <small>{data.health.ollama_running ? t.ollamaRunning : t.ollamaIdle}</small>
                </div>
                <div className="metric-card">
                  <span>{t.overloadLabel}</span>
                  <strong>{data.telemetry.overloaded_events}</strong>
                  <small>
                    Gemini {data.telemetry.cloud_runs} · Ollama {data.telemetry.local_runs}
                  </small>
                </div>
              </div>
            </details>

            <div className="card">
              <h3>{t.guardHeading}</h3>
              <p className="muted">
                {t.publicGate}
                {data.guard_public}
              </p>
              <p className="muted">
                {t.privateGate}
                {data.guard_private}
              </p>
            </div>

            <div className="card">
              <div className="card-head">
                <h3>{t.radarHeading}</h3>
                {radarStatus && (
                  <button
                    type="button"
                    className="btn-ghost"
                    aria-pressed={radarStatus.state !== "off"}
                    onClick={() => void handleRadarToggle(radarStatus.state === "off")}
                  >
                    {radarStatus.state === "off"
                      ? lang === "zh"
                        ? "開啟雷達"
                        : "Turn radar on"
                      : lang === "zh"
                        ? "關閉雷達"
                        : "Turn radar off"}
                  </button>
                )}
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={radarStatus?.state === "off"}
                  onClick={() => void handleRadarSnooze(radarSnoozedUntil === null)}
                >
                  {radarSnoozedUntil === null
                    ? lang === "zh"
                      ? "😴 雷達靜音 2 小時"
                      : "😴 Snooze Radar 2h"
                    : lang === "zh"
                      ? `▶ 恢復雷達（靜音至 ${new Date(radarSnoozedUntil).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}）`
                      : `▶ Resume Radar (snoozed until ${new Date(radarSnoozedUntil).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })})`}
                </button>
              </div>
              {radarStatus && <p className="muted">{radarStatusText(radarStatus, lang)}</p>}
              {activeHints.length === 0 ? (
                <p className="muted">{t.radarEmpty}</p>
              ) : (
                activeHints.map((h) => (
                  <div key={h.id} className="hint-row">
                    <div>
                      <strong>
                        💡 [{h.project_name}] {h.concept_title}
                      </strong>
                      <p className="muted">
                        {t.fileLabel}
                        <code>{h.file_context}</code> — {h.concept_tldr}
                      </p>
                      <p className="muted">
                        {lang === "zh" ? "相似度" : "similarity"} {h.similarity_score.toFixed(2)}
                        {(h as RadarHint).match_method ? ` · ${(h as RadarHint).match_method}` : ""}
                      </p>
                    </div>
                    <div className="hint-actions">
                      <button className="btn-ghost" onClick={() => void handleOpenHintCard(h.id)}>
                        {lang === "zh" ? "查看卡片" : "Open card"}
                      </button>
                      {h.user_feedback ? (
                        <span className="badge">{h.user_feedback}</span>
                      ) : (
                        <>
                          <button className="btn-primary" onClick={() => void handleRateHint(h.id, "helpful")}>
                            {t.helpfulBtn}
                          </button>
                          <button className="btn-ghost" onClick={() => void handleRateHint(h.id, "dismissed")}>
                            {t.dismissBtn}
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                ))
              )}
            </div>
          </section>
        )}
      </main>

      {activeDemo && (
        <div
          className="demo-modal-backdrop"
          role="dialog"
          aria-modal="true"
          onClick={() => setActiveDemo(null)}
        >
          <div className="demo-modal" onClick={(e) => e.stopPropagation()}>
            <div className="card-head">
              <h3>
                🎬 {activeDemo.name} —{" "}
                {lang === "zh" ? "Computer-in-Use 實機演示" : "Computer-in-Use Walkthrough"}
              </h3>
              <button
                type="button"
                className="btn-ghost"
                onClick={() => setActiveDemo(null)}
              >
                ✕
              </button>
            </div>
            <video
              className="demo-video"
              src={activeDemo.url}
              controls
              autoPlay
              playsInline
              muted
            />
            <div className="card-footer" style={{ marginTop: 10 }}>
              <span className="muted">
                {lang === "zh"
                  ? "此 Demo 檔案存放於專案專屬 GitHub Repo 內，展現真實互動與系統驗證。"
                  : "Recorded directly from the live app and versioned inside this project's own GitHub repository."}
              </span>
              <div className="hint-actions">
                {activeDemo.caseStudyUrl && (
                  <a
                    className="btn-primary link-btn"
                    href={activeDemo.caseStudyUrl}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {lang === "zh" ? "📖 閱讀問題與解法紀錄" : "📖 Read Engineering Case Study"}
                  </a>
                )}
                {activeDemo.repoUrl && (
                  <a
                    className="btn-ghost link-btn"
                    href={activeDemo.repoUrl}
                    target="_blank"
                    rel="noreferrer"
                  >
                    GitHub
                  </a>
                )}
              </div>
            </div>
          </div>
        </div>
      )}

      <nav className="mobile-nav" aria-label="Mobile Navigation">
        <button className={tab === "home" ? "active" : ""} onClick={() => setTab("home")}>
          {t.mobHome}
        </button>
        <button
          className={tab === "network" ? "active" : ""}
          onClick={() => setTab("network")}
          aria-current={tab === "network" ? "page" : undefined}
        >
          {lang === "zh" ? "網路" : "Net"}
        </button>
        <button className={tab === "projects" ? "active" : ""} onClick={() => setTab("projects")}>
          {t.mobProjects}
        </button>
        {career && <button className={tab === "jobs" ? "active" : ""} onClick={() => setTab("jobs")}>
          {t.mobJobs}
        </button>}
        <button className={tab === "channels" ? "active" : ""} onClick={() => setTab("channels")}>
          {t.mobChannels}
        </button>
        <button className={tab === "quest" ? "active" : ""} onClick={() => setTab("quest")}>
          {t.mobQuest}
        </button>
        <button className={tab === "wiki" ? "active" : ""} onClick={() => setTab("wiki")}>
          {t.mobWiki}
        </button>
        <button className={tab === "health" ? "active" : ""} onClick={() => setTab("health")}>
          Mac
        </button>
      </nav>
    </div>
  );
}
