import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { detectInitialLang, type Lang } from "./i18n";
import "./setup.css";

type State = "ready" | "not_set_up" | "tool_missing";
export type Profile = {
  configured: boolean;
  language: Lang;
  name: string;
  modules: [string, State][];
};
const Context = createContext<Profile["modules"]>([]);
export function useReady(key: string) {
  return useContext(Context).some(([id, state]) => id === key && state === "ready");
}

const labels = {
  en: { ready: "Ready", not_set_up: "Not set up", tool_missing: "Tool missing",
    career: "Job search", market: "Job market", tailor: "Application drafts", au: "Australian scoring" },
  zh: { ready: "可使用", not_set_up: "尚未設定", tool_missing: "缺少工具",
    career: "求職紀錄", market: "職缺市場", tailor: "履歷與求職信", au: "澳洲評分" },
};
export function Modules({ lang }: { lang: Lang }) {
  const copy: Record<string, string> = labels[lang];
  const modules = useContext(Context);
  return <details className="modules" open={!isTauri()}>
    <summary>{lang === "zh" ? "選用模組" : "Optional modules"} <small>{modules.filter(([,s]) => s === "ready").length} / {modules.length}</small></summary>
    <ul>{modules.map(([key, state]) =>
      <li key={key}>{copy[key] ?? key}<span data-state={state}>{copy[state]}</span></li>)}</ul>
  </details>;
}

// The browser preview has no filesystem or IPC. It never persists preferences.
const preview: Profile = { configured: true, name: "", language: detectInitialLang(),
  modules: ["Ollama", "yt-dlp", "ffmpeg", "Mac Sentinel", "codexbar", "agentos-pm", "career", "market", "tailor", "au"]
    .map(key => [key, ["Ollama","yt-dlp","ffmpeg","codexbar","agentos-pm"].includes(key) ? "tool_missing" : "not_set_up"]) };

export function Setup({ children }: { children: (p: Profile) => ReactNode }) {
  const [profile, setProfile] = useState<Profile | null>(isTauri() ? null : preview);
  const [lang, change] = useState(detectInitialLang);
  const [error, fail] = useState(false);
  const [saving, save] = useState(false);
  const zh = lang === "zh";
  useEffect(() => {
    if (isTauri()) invoke<Profile>("setup_status").then(setProfile).catch(() => fail(true));
  }, []);
  useEffect(() => { document.documentElement.lang = zh ? "zh-Hant" : "en"; }, [zh]);
  if (profile?.configured) return <Context.Provider value={profile.modules}>{children(profile)}</Context.Provider>;
  if (!profile) return <main className="welcome">{error ? (zh ? "無法讀取設定，請檢查 learnforge.toml。" : "Cannot read settings. Check learnforge.toml.") : "HengentOS…"}</main>;

  const field = (name: string, label: string, placeholder = zh ? "使用預設值" : "Use default") =>
    <label>{label}<input name={name} autoComplete="off" placeholder={placeholder} /></label>;
  return <main className="welcome">
    <header><strong><img src="/logo-mark.png" width="32" alt="" /> HengentOS</strong>
      <button type="button" onClick={() => change(zh ? "en" : "zh")}>{zh ? "English" : "繁體中文"}</button>
    </header>
    <h1>{zh ? "設定你的工作空間" : "Set up your workspace"}</h1>
    <p>{zh ? "所有欄位都可以留白。確認後才會將設定儲存在這台 Mac。" : "Every field is optional. Settings stay on this Mac and are saved only when you confirm."}</p>
    <form onSubmit={async event => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      const read = (key: string) => String(data.get(key) ?? "").trim() || undefined;
      const preferences = { name: read("name") ?? "", language: lang, github: read("github"),
        projects: read("projects"), notes: read("notes"), courses: read("courses"), data: read("data"),
        zone: read("zone"), jobs: read("jobs"), au: data.has("au") };
      save(true);
      try {
        setProfile(isTauri() ? await invoke<Profile>("finish_setup", { preferences }) :
          { ...preview, configured: true, language: lang, name: preferences.name });
      } catch { fail(true); } finally { save(false); }
    }}>
      <div className="fields">
        {field("name", zh ? "顯示名稱" : "Display name", zh ? "你的名字" : "Your name")}
        {field("zone", zh ? "時區" : "Time zone", Intl.DateTimeFormat().resolvedOptions().timeZone)}
      </div>
      <details open>
        <summary>{zh ? "本機資料夾" : "Local folders"}</summary>
        <p>{zh ? "留白使用預設位置，或輸入完整路徑。" : "Leave blank for the defaults or enter absolute paths."}</p>
        <div className="fields">
          {field("projects", zh ? "專案" : "Projects", "~/Projects")}
          {field("courses", zh ? "課程" : "Courses", "~/Courses")}
          {field("notes", zh ? "筆記" : "Notes", "~/Documents/Notes")}
          {field("data", zh ? "資料" : "Data", "Application Support/LearnForge")}
        </div>
      </details>
      <details>
        <summary>{zh ? "選用模組 · 求職與 GitHub" : "Optional modules · Career and GitHub"}</summary>
        <p>{zh ? "指定現有的求職資料夾才會開啟求職功能。" : "Choose an existing job folder to enable career tools."}</p>
        <div className="fields">
          {field("jobs", zh ? "求職資料夾" : "Job folder", zh ? "預設關閉" : "Off by default")}
          {field("github", zh ? "GitHub 帳號" : "GitHub username", "GitHub")}
        </div>
        <label><input type="checkbox" name="au" /> {labels[lang].au}</label>
      </details>
      {error && <p role="alert">{zh ? "請檢查資料夾完整路徑、時區和寫入權限。" : "Check absolute paths, time zone and write permissions."}</p>}
      <footer><small>{isTauri() ? (zh ? "稍後可在設定檔修改" : "Edit later in your config file") : (zh ? "瀏覽器預覽，不會儲存" : "Browser preview · Nothing saved")}</small>
        <button type="submit" disabled={saving}>{zh ? "確認並開始" : "Confirm and start"} →</button>
      </footer>
    </form>
  </main>;
}
