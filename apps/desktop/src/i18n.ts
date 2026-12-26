import type {
  CourseProgressView,
  JobHuntSummary,
  ProjectReadinessReport,
} from "./types";

export type Lang = "zh" | "en";

export const GENERATE_COPY: Record<Lang, { generate: string; reveal: string }> = {
  en: {
    generate: "Generate resume + cover letter",
    reveal: "Reveal in Finder",
  },
  zh: {
    generate: "產生履歷與求職信",
    reveal: "在 Finder 中顯示",
  },
};

export function detectInitialLang(): Lang {
  if (typeof window === "undefined") return "zh";
  const param = new URLSearchParams(window.location.search).get("lang");
  if (param === "en" || param === "zh") return param;
  const saved = window.localStorage.getItem("learnforge_lang");
  if (saved === "en" || saved === "zh") return saved;
  return "zh";
}

export const UI_COPY: Record<
  Lang,
  {
    subtitle: string;
    tabHome: string;
    tabProjects: string;
    tabJobs: string;
    tabChannels: string;
    tabQuest: string;
    tabWiki: string;
    tabHealth: string;
    mobHome: string;
    mobProjects: string;
    mobJobs: string;
    mobChannels: string;
    mobQuest: string;
    mobWiki: string;
    mobHealth: string;
    jobHuntBadge: string;
    alignedPostings: (n: number) => string;
    resumeLabel: string;
    linkedinLabel: string;
    githubLabel: string;
    weeklyAppsLabel: string;
    interviewsFollowupsLabel: string;
    todayJobAction: string;
    jobMissingTitle: string;
    jobMissingBody: string;
    weeklyProgress: (done: number, target: number, pct: number) => string;
    interviewsLabel: string;
    followupsLabel: string;
    scoreMissing: string;
    showcaseJobsNote: string;
    projectsNoteStrong: string;
    projectsNoteBody: string;
    noProjectsSnapshot: string;
    nextStepLabel: string;
    branchLabel: string;
    uncommittedLabel: string;
    lastCommitDays: (d: number) => string;
    openLiveDemo: string;
    expandChecks: string;
    collapseChecks: string;
    questTitle: string;
    stage1Desc: string;
    stage2Desc: string;
    stage3Desc: string;
    explanationLabel: string;
    fsrsHeading: string;
    scheduledLabel: string;
    repsLabel: (n: number) => string;
    revealRecall: string;
    rateAgain: string;
    rateHard: string;
    rateGood: string;
    rateEasy: string;
    coursesHeading: string;
    lessonsCount: (done: number, total: number) => string;
    resumeCourse: string;
    skillWikiHeading: string;
    cardsCount: (n: number) => string;
    searchPlaceholder: string;
    allTags: string;
    casesHeading: string;
    problemLabel: string;
    solutionLabel: string;
    shortVideoBtn: string;
    cpuLabel: string;
    cpuLimit: string;
    ramLabel: string;
    ollamaLabel: string;
    ollamaRunning: string;
    ollamaIdle: string;
    overloadLabel: string;
    guardHeading: string;
    publicGate: string;
    privateGate: string;
    radarHeading: string;
    radarEmpty: string;
    fileLabel: string;
    helpfulBtn: string;
    dismissBtn: string;
    toastCorrect: (combo: number, xp: number) => string;
    toastWrong: string;
    toastReviewed: (rating: string, date?: string) => string;
    toastHelpful: string;
    toastDismissed: string;
    toastShortWeb: string;
    toastShortGenerating: string;
    toastStageCleared: (title: string, xp: number) => string;
  }
> = {
  zh: {
    subtitle: "指揮中心 · 專案推進 · 求職 · 學習",
    tabHome: "指揮中心",
    tabProjects: "專案進度與部署",
    tabJobs: "求職進度",
    tabChannels: "📺 YouTube 頻道闖關",
    tabQuest: "每日闖關與複習",
    tabWiki: "Wiki 與 8 大課程",
    tabHealth: "macOS 效能與雷達",
    mobHome: "總覽",
    mobProjects: "專案",
    mobJobs: "求職",
    mobChannels: "頻道",
    mobQuest: "闖關",
    mobWiki: "Wiki",
    mobHealth: "系統",
    jobHuntBadge: "🎯 求職進度",
    alignedPostings: (n) => `對齊 ${n} 份澳洲即時職缺`,
    resumeLabel: "Resume (AU)",
    linkedinLabel: "LinkedIn",
    githubLabel: "GitHub",
    weeklyAppsLabel: "本週投遞",
    interviewsFollowupsLabel: "面試 / 待跟進",
    todayJobAction: "📌 今日求職行動：",
    jobMissingTitle: "尚未讀到求職來源",
    jobMissingBody: "沒有來源時不會把進度顯示成 0。本機有申請紀錄後，重新整理即可看到本週進度、面試與待跟進。",
    weeklyProgress: (done, target, pct) => `本週進度 ${done} / ${target}（${pct}%）`,
    interviewsLabel: "面試",
    followupsLabel: "待跟進",
    scoreMissing: "未評分",
    showcaseJobsNote: "展示模式不顯示私人求職數字。",
    projectsNoteStrong: "客觀完整度檢查（拒絕過度設計 / 縫合怪）",
    projectsNoteBody:
      "：每個專案只看 6 項真實工程證據（README、乾淨 Git、核心測試、CI、決策文件、線上部署），直接告訴你能不能 Deploy 與唯一最該做的下一步。",
    noProjectsSnapshot:
      "尚無專案。請在 portfolio.toml 加入要追蹤的專案。",
    nextStepLabel: "🎯 客觀建議（下一步）：",
    branchLabel: "分支",
    uncommittedLabel: "未提交",
    lastCommitDays: (d) => `上次提交：${d} 天前`,
    openLiveDemo: "開啟 Live Demo",
    expandChecks: "展開 6 項證據",
    collapseChecks: "收合檢查項",
    questTitle: "今日三階段闖關（10 分鐘多巴胺迴圈）",
    stage1Desc: "讀一張高訊噪比卡片 + 業界案例",
    stage2Desc: "答對 2 題實戰架構 / DSA 情境題",
    stage3Desc: "完成 3/7 天複習或推進專案下一步",
    explanationLabel: "解析：",
    fsrsHeading: "3 天 / 7 天 FSRS 圖表主動回想",
    scheduledLabel: "排程",
    repsLabel: (n) => `已複習 ${n} 次`,
    revealRecall: "我想好了，顯示重點回想",
    rateAgain: "忘記了 (1天)",
    rateHard: "有點卡 (2天)",
    rateGood: "記得住 (3/7/21天)",
    rateEasy: "秒懂 (+50 XP)",
    coursesHeading: "8 大付費影音課程平台進度追蹤",
    lessonsCount: (done, total) => `${done}/${total} 堂`,
    resumeCourse: "繼續上課 →",
    skillWikiHeading: "技能樹與 Anti-Slop 知識庫",
    cardsCount: (n) => `${n} 張知識卡`,
    searchPlaceholder: "搜尋概念、標籤、DSA 或真實公司案例（Stripe、Cloudflare、Outbox、Trie）...",
    allTags: "全部標籤",
    casesHeading: "🏢 真實業界案例（為什麼要學這個抽象概念？）",
    problemLabel: "痛點：",
    solutionLabel: "解法：",
    shortVideoBtn: "🎬 60s 語音短片",
    cpuLabel: "CPU 使用率",
    cpuLimit: "安全門檻 ≤ 70%",
    ramLabel: "統一記憶體 (RAM)",
    ollamaLabel: "Ollama 程序佔用",
    ollamaRunning: "執行中",
    ollamaIdle: "已釋放 / 閒置",
    overloadLabel: "近 7 天過載次數",
    guardHeading: "macOS Resource Guard + Anti-Slop 品質雙閘門",
    publicGate: "公開任務閘門：",
    privateGate: "私有任務閘門：",
    radarHeading: "專案概念雷達提示（FSEvents + MCP）",
    radarEmpty: "啟動 learnforge watch 或連接 MCP 即可在寫專案時自動觸發概念提醒。",
    fileLabel: "檔案：",
    helpfulBtn: "這招有用 +30 XP",
    dismissBtn: "忽略",
    toastCorrect: (combo, xp) => `🔥 答對了！Combo x${combo} (+${xp} XP)`,
    toastWrong: "看一眼解析與業界案例，3 天後 FSRS 會再幫你強化記憶！",
    toastReviewed: (rating, date) =>
      date
        ? `已記錄 FSRS 複習（${rating}），下次複習：${date}`
        : `已記錄 FSRS 評分 (${rating})，卡片將依 3/7/21 天節奏排程`,
    toastHelpful: "💡 專案實戰應用 +30 XP",
    toastDismissed: "已忽略此提示",
    toastShortWeb: "在 Mac 本機模式可呼叫系統語音 `say` + `ffmpeg` 產出 60s 離線複習短片",
    toastShortGenerating: "正在用 macOS 語音與 ffmpeg 合成 60 秒複習短片...",
    toastStageCleared: (title, xp) => `🏆 通關成功！「${title}」(+${xp} XP)`,
  },
  en: {
    subtitle: "Command Center · Projects · Career · Learning",
    tabHome: "Command Center",
    tabProjects: "Projects & Ship",
    tabJobs: "Job Hunting",
    tabChannels: "📺 Channel Worlds",
    tabQuest: "Daily Quest & FSRS",
    tabWiki: "Wiki & Courses",
    tabHealth: "macOS Guard & Radar",
    mobHome: "Home",
    mobProjects: "Projects",
    mobJobs: "Jobs",
    mobChannels: "Channels",
    mobQuest: "Quest",
    mobWiki: "Wiki",
    mobHealth: "System",
    jobHuntBadge: "🎯 Job Hunt",
    alignedPostings: (n) => `Calibrated on ${n} live AU/Remote JDs`,
    resumeLabel: "Resume (AU)",
    linkedinLabel: "LinkedIn",
    githubLabel: "GitHub",
    weeklyAppsLabel: "Weekly Apps",
    interviewsFollowupsLabel: "Interviews / Due",
    todayJobAction: "📌 Today's Job Action:",
    jobMissingTitle: "Job source missing",
    jobMissingBody:
      "A missing source is not shown as zero. Refresh after local applications exist to see weekly progress, interviews, and follow-ups.",
    weeklyProgress: (done, target, pct) => `This week ${done} of ${target} (${pct}%)`,
    interviewsLabel: "Interviews",
    followupsLabel: "Follow-ups due",
    scoreMissing: "Not scored",
    showcaseJobsNote: "Showcase hides private job numbers.",
    projectsNoteStrong: "Objective Ship-Readiness (Anti-Overengineering)",
    projectsNoteBody:
      ": Each repo is scored strictly on 6 real engineering checks (README, clean Git, tests, CI, ADRs/PRD, live demo) to tell you whether it is ready to deploy and the single best next step.",
    noProjectsSnapshot:
      "No projects yet. Add repositories to portfolio.toml.",
    nextStepLabel: "🎯 Objective Next Step:",
    branchLabel: "Branch",
    uncommittedLabel: "uncommitted",
    lastCommitDays: (d) => `last commit: ${d}d ago`,
    openLiveDemo: "Open Live Demo",
    expandChecks: "Inspect 6 Checks",
    collapseChecks: "Hide Checks",
    questTitle: "Daily 3-Stage Quest (10-Minute Dopamine Loop)",
    stage1Desc: "Read 1 high-signal card + real-world case",
    stage2Desc: "Pass 2 practical System Design / DSA scenarios",
    stage3Desc: "Complete Day 3/7 review or ship 1 project step",
    explanationLabel: "Explanation:",
    fsrsHeading: "Day 3 / Day 7 FSRS Active Recall",
    scheduledLabel: "Due",
    repsLabel: (n) => `${n} review(s)`,
    revealRecall: "Show Key Takeaway",
    rateAgain: "Again (1d)",
    rateHard: "Hard (2d)",
    rateGood: "Good (3/7/21d)",
    rateEasy: "Easy (+50 XP)",
    coursesHeading: "8 Learning Platforms Progress Tracker",
    lessonsCount: (done, total) => `${done}/${total} lessons`,
    resumeCourse: "Resume →",
    skillWikiHeading: "Skill Tree & Anti-Slop Knowledge Wiki",
    cardsCount: (n) => `${n} cards`,
    searchPlaceholder: "Search concepts, tags, DSA, or production cases (Stripe, Cloudflare, Outbox, Trie)...",
    allTags: "All Tags",
    casesHeading: "🏢 Real-World Production Cases (Why This Matters)",
    problemLabel: "Bottleneck: ",
    solutionLabel: "Solution: ",
    shortVideoBtn: "🎬 60s Voice Short",
    cpuLabel: "CPU Usage",
    cpuLimit: "Guard limit ≤ 70%",
    ramLabel: "Unified Memory (RAM)",
    ollamaLabel: "Ollama Process RSS",
    ollamaRunning: "Running",
    ollamaIdle: "Released / Idle",
    overloadLabel: "7-Day Overload Events",
    guardHeading: "macOS Resource Guard + Anti-Slop Quality Gate",
    publicGate: "Public task gate: ",
    privateGate: "Private task gate: ",
    radarHeading: "Contextual Project Radar (FSEvents + MCP)",
    radarEmpty: "Start `learnforge watch` or connect MCP to receive learned concept hints while coding.",
    fileLabel: "File: ",
    helpfulBtn: "Helpful +30 XP",
    dismissBtn: "Dismiss",
    toastCorrect: (combo, xp) => `🔥 Correct! Combo x${combo} (+${xp} XP)`,
    toastWrong: "Review the explanation & production case — FSRS will test you again in 3 days!",
    toastReviewed: (rating, date) =>
      date
        ? `Logged FSRS review (${rating}) — next due: ${date}`
        : `Logged FSRS rating (${rating}) on Day 3/7/21 cadence`,
    toastHelpful: "💡 Applied in production +30 XP",
    toastDismissed: "Hint dismissed — cooldown updated",
    toastShortWeb: "Run locally on macOS to synthesize a 60s narrated MP4 via `say` + `ffmpeg`",
    toastShortGenerating: "Generating 60s narrated diagram short via macOS `say` + `ffmpeg`...",
    toastStageCleared: (title, xp) => `🏆 Stage Cleared! "${title}" (+${xp} XP)`,
  },
};

export function localizeJobAction(jh: JobHuntSummary, lang: Lang): string {
  if (jh.source_present === false) {
    return lang === "zh" ? "尚未讀到求職來源。" : "Job source is missing.";
  }
  if (lang === "zh") return jh.next_action;
  if (jh.followups_due > 0) {
    return `${jh.followups_due} application follow-up(s) due today — send a brief email or LinkedIn ping.`;
  }
  if (jh.applied_this_week < jh.weekly_target) {
    const rem = Math.min(2, jh.weekly_target - jh.applied_this_week);
    return `Weekly applications ${jh.applied_this_week}/${jh.weekly_target}: send ${rem} targeted applications and log via funnel.py.`;
  }
  return "Weekly target hit! Focus on interview prep, Day 3/7 FSRS reviews, and active follow-ups.";
}

export function localizeProjectStep(p: ProjectReadinessReport, lang: Lang): string {
  if (lang === "zh") return p.concrete_next_step;
  if (p.live_url && p.completeness_pct >= 85) {
    return "Showcase-ready! Avoid feature creep — feature it on your resume and practice a 2-min architecture walkthrough.";
  }
  if (p.ready_to_deploy && !p.live_url) {
    if (p.uncommitted_files > 0) {
      return `Core checks passed (${p.completeness_pct}%): commit & push ${p.uncommitted_files} pending change(s), then publish a live URL.`;
    }
    return "Tests & deploy config are ready — stop adding features, deploy now, and record live_url.";
  }
  if (p.uncommitted_files > 0) {
    return `Clean up and commit ${p.uncommitted_files} uncommitted path(s) so progress is reproducible and deployable.`;
  }
  const firstFail = p.checks.find((c) => !c.passed);
  return firstFail ? firstFail.detail : "Complete one focused end-to-end user flow before shipping.";
}

export function localizeCourseNudge(c: CourseProgressView, lang: Lang): string | null {
  if (!c.nudge) return null;
  if (lang === "zh") return c.nudge;
  if (c.stale_days !== null && c.stale_days >= 5 && c.progress_pct < 100) {
    return `${c.stale_days}d since last lesson — do a 2-min recap to resume effortlessly`;
  }
  if (c.completed_lessons === 0) {
    return "Not logged yet — use the 1-click browser bookmarklet after your next video lesson";
  }
  return c.nudge;
}
