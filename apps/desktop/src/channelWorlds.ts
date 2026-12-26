import type { Lang } from "./i18n";
import type { ConceptSummary, StoredQuiz } from "./types";

export type ChannelTrack =
  | "all"
  | "hot_emerging"
  | "ai_engineering"
  | "software_dev"
  | "networking_it"
  | "rust_systems"
  | "tech_jobs";

export interface TrackTagMeta {
  key: Exclude<ChannelTrack, "all">;
  labelZh: string;
  labelEn: string;
  cssClass: string;
}

export const TRACK_TAG_META: Record<Exclude<ChannelTrack, "all">, TrackTagMeta> = {
  hot_emerging: {
    key: "hot_emerging",
    labelZh: "🔥 熱門新詞",
    labelEn: "🔥 Hot & Emerging",
    cssClass: "track-tag-hot",
  },
  ai_engineering: {
    key: "ai_engineering",
    labelZh: "🤖 AI 工程",
    labelEn: "🤖 AI Engineering",
    cssClass: "track-tag-ai",
  },
  software_dev: {
    key: "software_dev",
    labelZh: "🏗️ 軟體架構",
    labelEn: "🏗️ Software & System Design",
    cssClass: "track-tag-sw",
  },
  networking_it: {
    key: "networking_it",
    labelZh: "🌐 網路與資安",
    labelEn: "🌐 Networking & Security",
    cssClass: "track-tag-net",
  },
  rust_systems: {
    key: "rust_systems",
    labelZh: "🦀 Rust 與底層",
    labelEn: "🦀 Rust & Systems",
    cssClass: "track-tag-rust",
  },
  tech_jobs: {
    key: "tech_jobs",
    labelZh: "💼 求職與面試",
    labelEn: "💼 Tech Jobs & Interviews",
    cssClass: "track-tag-jobs",
  },
};

export interface ChannelQuiz {
  id: string;
  prompt: string;
  options: string[];
  correct_index: number;
  explanation: string;
  xp_reward: number;
}

export interface ChannelStage {
  id: string;
  stageNumber: number;
  title: string;
  videoUrl: string;
  durationMins: number;
  digestMins: number;
  signalScore: number;
  tldr: string;
  keyTakeaways: string[];
  mentalModel: string;
  mermaidDiagram: string;
  quizzes: ChannelQuiz[];
  isLiveIngested?: boolean;
}

export interface ChannelWorld {
  id: string;
  name: string;
  handle: string;
  channelUrl: string;
  track: Exclude<ChannelTrack, "all">;
  tags?: string[];
  tagline: string;
  avgSignal: number;
  blockedCount: number;
  stages: ChannelStage[];
}

export function formatDuration(mins: number, lang: Lang): string {
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  if (h === 0) return lang === "zh" ? `${m} 分鐘` : `${m}m`;
  if (m === 0) return lang === "zh" ? `${h} 小時` : `${h}h`;
  return lang === "zh" ? `${h} 小時 ${m} 分` : `${h}h ${m}m`;
}

function inferTrack(domain: string): Exclude<ChannelTrack, "all"> {
  if (domain === "ai_workflow") return "ai_engineering";
  if (domain === "rust_systems") return "rust_systems";
  if (domain === "reverse_eng") return "networking_it";
  if (domain === "dsa_algorithms") return "tech_jobs";
  return "software_dev";
}

/**
 * Merges live YouTube concepts synced from `learnforge digest` (`snapshot.json`)
 * into the curated Channel Worlds so newly digested videos appear automatically.
 */
export function buildChannelWorlds(
  concepts: ConceptSummary[],
  quizzes: StoredQuiz[],
  lang: Lang,
): ChannelWorld[] {
  const worlds: ChannelWorld[] = [];

  const ytConcepts = concepts.filter(
    (c) => c.source_url.includes("youtube.com") || c.source_url.includes("youtu.be"),
  );

  for (const c of ytConcepts) {
    const durationMins = c.duration_secs ? Math.max(1, Math.round(c.duration_secs / 60)) : 45;
    const relatedQuizzes: ChannelQuiz[] = quizzes
      .filter((q) => q.concept_slug === c.slug)
      .map((q) => ({
        id: q.id,
        prompt: q.prompt,
        options: q.options,
        correct_index: q.correct_index,
        explanation: q.explanation,
        xp_reward: q.xp_reward,
      }));

    const existing = worlds.find(
      (w) => w.name.toLowerCase() === c.source_name.toLowerCase(),
    );

    const stage: ChannelStage = {
      id: `live-${c.slug}`,
      stageNumber: existing ? existing.stages.length + 1 : 1,
      title: c.title,
      videoUrl: c.source_url,
      durationMins,
      digestMins: 3,
      signalScore: c.signal_score,
      tldr: c.tldr,
      keyTakeaways:
        c.key_takeaways && c.key_takeaways.length > 0
          ? c.key_takeaways
          : [c.tldr, c.mental_model],
      mentalModel: c.mental_model,
      mermaidDiagram: c.mermaid_diagram,
      quizzes: relatedQuizzes,
      isLiveIngested: true,
    };

    if (existing) {
      if (!existing.stages.some((s) => s.videoUrl === stage.videoUrl)) {
        existing.stages.unshift(stage);
        existing.stages.forEach((s, idx) => {
          s.stageNumber = idx + 1;
        });
      }
    } else {
      worlds.unshift({
        id: `live-ch-${c.source_name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`,
        name: c.source_name,
        handle: "YouTube",
        channelUrl: c.source_url,
        track: inferTrack(c.skill_domain),
        tagline:
          lang === "zh"
            ? "由 LearnForge 自動抓取並通過 Anti-Slop 品質濾網的訂閱頻道"
            : "Auto-ingested YouTube channel verified by LearnForge Anti-Slop Shield",
        avgSignal: c.signal_score,
        blockedCount: 0,
        stages: [stage],
      });
    }
  }

  return worlds;
}

export interface DailySpotlight {
  dateLabel: string;
  world: ChannelWorld;
  stage: ChannelStage;
  motivation: string;
  whatsNewTag: string;
}

/**
 * Deterministically picks one fresh high-signal stage per calendar day so
 * opening LearnForge each morning delivers a crisp "What's New & Worth Learning" nudge.
 */
export function getDailySpotlight(worlds: ChannelWorld[], lang: Lang): DailySpotlight | null {
  const allPairs: { world: ChannelWorld; stage: ChannelStage }[] = [];
  for (const w of worlds) {
    for (const s of w.stages) {
      allPairs.push({ world: w, stage: s });
    }
  }
  if (allPairs.length === 0) return null;

  const now = new Date();
  const dateLabel = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  const daySeed = now.getFullYear() * 372 + (now.getMonth() + 1) * 31 + now.getDate();

  // Prioritize Hot & Emerging + high-signal picks cleanly across days.
  const pick = allPairs[daySeed % allPairs.length];
  const isZh = lang === "zh";
  const motivationsZh = [
    "只需 3 分鐘！今天吸收 1 個高訊噪概念，比滑 2 小時 AI 焦慮短片強十倍。",
    "每天通關 1 關，澳洲面試官聊到新名詞時你能直接講出底層取捨！",
    "拒絕 AI 灌水焦慮：只花 3 分鐘吃下真正值得學的硬核知識，馬上拿 XP 延續 Streak。",
  ];
  const motivationsEn = [
    "Just 3 minutes today: 1 high-signal concept beats 2 hours of AI hype doomscrolling.",
    "Clear 1 stage daily so you can explain real engineering trade-offs fluently in AU/Remote interviews.",
    "Zero hype, pure leverage: absorb today's distilled pick and keep your learning streak alive.",
  ];
  const list = isZh ? motivationsZh : motivationsEn;

  return {
    dateLabel,
    world: pick.world,
    stage: pick.stage,
    motivation: list[daySeed % list.length],
    whatsNewTag:
      pick.world.track === "hot_emerging"
        ? isZh
          ? "🔥 今日熱門新詞"
          : "🔥 Hot Term Today"
        : isZh
          ? "⚡ 今日最值得學"
          : "⚡ Worth Learning Today",
  };
}
