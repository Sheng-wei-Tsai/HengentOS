import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  type Profile,
  type Win,
  type Past,
  label,
  matches,
  timeline,
} from "../browserHub";
import "../browserHub.css";

type Translate = (zh: string, en: string) => string;
type Run = (p: Profile, a: Record<string, unknown>) => void;
const browsers = ["Chrome", "Zen", "Firefox", "Safari", "Edge", "Brave"];
const categories: Record<string, string> = {
  開發工具: "Development",
  "AI 工具": "AI tools",
  文件與協作: "Documents",
  課程與研究: "Research",
  影音: "Media",
  社群: "Social",
  Browser: "Browser",
};

function Name({
  value,
  save,
  t,
  disabled,
}: {
  value?: string;
  save: (name: string) => void;
  t: Translate;
  disabled: boolean;
}) {
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        save(String(new FormData(e.currentTarget).get("name")));
      }}
    >
      <input
        key={value}
        disabled={disabled}
        maxLength={40}
        name="name"
        aria-label={t("名稱", "Name")}
        defaultValue={value}
        placeholder={t("自訂名稱", "Custom name")}
      />
      <button disabled={disabled}>{t("命名", "Rename")}</button>
    </form>
  );
}
function WindowRow({
  w,
  p,
  index,
  record,
  t,
  run,
  blocked,
  smart,
  zh,
}: {
  w: Win;
  p: Profile;
  index: number;
  record?: Past;
  t: Translate;
  run: Run;
  blocked: boolean;
  smart: boolean;
  zh: boolean;
}) {
  const [selected, set] = useState<number[]>([]);
  const [confirm, ask] = useState<string>();
  const [expanded, expand] = useState(smart);
  const off = blocked || !p.online;
  const title =
    w.alias ||
    w.tabs.find((tab) => tab.active)?.title ||
    w.tabs[0]?.title ||
    t("視窗", "Window") + " " + (index + 1);
  const restore = (selected: number[]) =>
    run(p, { op: "restore", record: record?.id, window: index, selected });
  const act = (op: string, extra = {}) =>
    run(p, { op, window: w.id, signature: w.signature, ...extra });
  const buckets = new Map<string, number[]>();
  w.tabs.forEach((tab, i) => {
    const category = smart ? tab.category : "";
    if (!buckets.has(category)) buckets.set(category, []);
    buckets.get(category)!.push(i);
  });
  return (
    <article className="bh-row">
      <div className="bh-line">
        <button
          className="bh-head"
          aria-expanded={expanded}
          onClick={() => expand(!expanded)}
        >
          <span className="bh-chevron">{expanded ? "⌄" : "›"}</span>
          <span>
            <small>
              {label(p)}
              {!p.online && t(" · 離線", " · Offline")} ·{" "}
              {record
                ? new Date(record.createdAt).toLocaleString(
                    zh ? "zh-TW" : "en-AU",
                    { dateStyle: "medium", timeStyle: "short" },
                  )
                : w.focused
                  ? t("使用中", "Focused")
                  : t("即時", "Live")}
              {record?.auto && t(" · 自動", " · Auto")}
            </small>
            <strong>{title}</strong>
          </span>
        </button>
        <span className="bh-count">
          {w.tabs.length} {t("頁", w.tabs.length === 1 ? "tab" : "tabs")}
        </span>
        {record ? (
          <button
            className="bh-primary"
            disabled={off}
            onClick={() => restore([])}
          >
            {t("還原視窗", "Restore window")}
          </button>
        ) : (
          <button disabled={off} onClick={() => act("focus")}>
            {t("切換視窗", "Focus window")}
          </button>
        )}
      </div>
      {expanded && (
        <div className="bh-body">
          {record ? (
            <div className="bh-tools">
              <button
                disabled={off || !selected.length}
                onClick={() => restore(selected)}
              >
                {t("還原所選", "Restore selected")} ({selected.length})
              </button>
              <button disabled={!selected.length} onClick={() => set([])}>
                {t("清除", "Clear")}
              </button>
            </div>
          ) : (
            <div className="bh-tools">
              <Name
                disabled={off}
                value={w.alias}
                t={t}
                save={(name) => act("rename", { name })}
              />
              <button
                disabled={off || !w.safe || p.data.corrupt}
                onClick={() => act("save")}
              >
                {t("只收納", "Save only")}
              </button>
              <button
                disabled={off || !w.safe || p.data.corrupt}
                onClick={() => ask(w.signature)}
              >
                {t("收納並關閉…", "Save and close…")}
              </button>
              {!w.safe && (
                <small>
                  {t(
                    "含受限制頁面，無法完整收納。",
                    "Restricted page. Cannot save this entire window.",
                  )}
                </small>
              )}
            </div>
          )}
          {confirm && (
            <div className="bh-warn">
              {t(
                "將保存並關閉這個視窗的所有分頁，包含釘選頁。未送出的表單會遺失。",
                "Save and close every tab in this window, including pinned tabs. Unsaved forms will be lost.",
              )}
              <button onClick={() => ask(undefined)}>
                {t("取消", "Cancel")}
              </button>
              <button
                disabled={off || confirm !== w.signature}
                onClick={() => {
                  ask(undefined);
                  act("save", {
                    close: true,
                    confirmed: true,
                    signature: confirm,
                  });
                }}
              >
                {t("確認收納並關閉", "Confirm save and close")}
              </button>
            </div>
          )}
          {[...buckets].map(([category, indices]) => {
            const eligible = indices
              .map((i) => w.tabs[i])
              .filter(
                (tab) =>
                  tab.groupId === -1 && !tab.pinned && /^https?:/.test(tab.url),
              )
              .map((tab) => tab.id);
            return (
              <div key={category}>
                {smart && (
                  <div className="bh-tools">
                    <b>
                      {zh ? category : categories[category] || category} ·{" "}
                      {indices.length}
                    </b>
                    {p.data.groups && (
                      <button
                        disabled={off || !eligible.length}
                        onClick={() => act("group", { selected: eligible })}
                      >
                        {t("建立群組", "Group tabs")} ({eligible.length})
                      </button>
                    )}
                  </div>
                )}
                {indices.map((i) => {
                  const tab = w.tabs[i];
                  return (
                    <div key={i} className="bh-tab">
                      {record && (
                        <input
                          type="checkbox"
                          checked={selected.includes(i)}
                          aria-label={tab.title || tab.url}
                          onChange={(e) =>
                            set(
                              e.target.checked
                                ? [...selected, i]
                                : selected.filter((n) => n !== i),
                            )
                          }
                        />
                      )}
                      <small>{i + 1}</small>
                      {tab.icon ? (
                        <img width="20" height="20" src={tab.icon} alt="" />
                      ) : (
                        <span className="bh-icon">
                          {(tab.title || tab.url || "•")[0].toUpperCase()}
                        </span>
                      )}
                      <div className="bh-info">
                        <div>
                          {tab.active && <em>{t("活動頁", "Active")}</em>}
                          {tab.pinned && <em>{t("釘選", "Pinned")}</em>}
                          {tab.group?.title && <em>{tab.group.title}</em>}
                          {tab.title || tab.url}
                        </div>
                        <small title={tab.url}>{tab.url}</small>
                        {tab.destination && <small>→ {tab.destination}</small>}
                      </div>
                      <button
                        disabled={off}
                        onClick={() =>
                          record ? restore([i]) : act("focus", { tab: tab.id })
                        }
                      >
                        {record ? t("還原", "Restore") : t("切換", "Focus")}
                      </button>
                    </div>
                  );
                })}
              </div>
            );
          })}
        </div>
      )}
    </article>
  );
}

function sampleProfiles(): Profile[] {
  const project: Win = {
    id: 1, safe: true, focused: true,
    tabs: [
      { title: "Release plan", url: "https://docs.example.com/plan", active: true, pinned: true, category: "文件與協作" },
      { title: "Build status", url: "https://code.example.com/build", active: false, pinned: false, category: "開發工具" },
    ],
  };
  const research: Win = {
    id: 2, safe: true,
    tabs: [
      { title: "Field notes", url: "https://research.example.com/notes", active: true, pinned: false, category: "課程與研究" },
    ],
  };
  return [{
    id: "Chrome/sample", online: true,
    data: {
      profileName: "Studio", groups: true, live: [project, research],
      past: [{ id: "sample", createdAt: Date.now() - 3600000, windows: [project, research] }],
    },
  }];
}

export function BrowserHub({ zh, demo }: { zh: boolean; demo: boolean }) {
  const t: Translate = (z, e) => (zh ? z : e);
  const [profiles, update] = useState<Profile[]>(() => demo ? sampleProfiles() : []);
  const [source, choose] = useState("");
  const [view, show] = useState(0);
  const [query, search] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, say] = useState("");
  const [failed, fail] = useState(false);
  const [browser, select] = useState("Chrome");
  useEffect(() => {
    if (demo) return;
    let active = true,
      timer: number;
    async function load() {
      try {
        const rows = await invoke<Profile[]>("browser_hub");
        if (active) {
          update(rows);
          fail(false);
        }
      } catch {
        if (active) fail(true);
      }
      if (active) timer = window.setTimeout(load, 2000);
    }
    void load();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [demo, busy]);
  const blocked = busy || demo || failed;
  async function run(p?: Profile, action?: Record<string, unknown>) {
    if (busy || demo) return;
    setBusy(true);
    say("");
    try {
      const result = p
        ? await invoke("browser_hub", { source: p.id, action })
        : await invoke("chrome_library", { browser });
      say(
        !p
          ? t("已在 Finder 顯示資料夾。", "Folder revealed in Finder.")
          : action?.op === "restore"
            ? t(
                "已在來源設定檔開啟 " + result + " 頁。",
                "Opened " +
                  result +
                  (result === 1 ? " tab" : " tabs") +
                  " in the source profile.",
              )
            : t("操作完成。", "Done."),
      );
    } catch (e) {
      const errors: Record<string, string> = {
        changed: t(
          "視窗已變動，請重新確認。",
          "The window changed. Check it again.",
        ),
        storage: t(
          "儲存驗證失敗，未關閉視窗。",
          "Save verification failed. No window closed.",
        ),
        partial: t(
          "僅完成部分操作，請檢查來源視窗。",
          "Partially completed. Check the source window.",
        ),
        timeout: t(
          "未收到回覆，請先檢查瀏覽器，避免重複操作。",
          "No reply. Check the browser before retrying.",
        ),
        modified: t(
          "資料夾內容有變更，已保留原檔。",
          "Folder modified. Existing files preserved.",
        ),
        offline: t("來源設定檔離線。", "Source profile offline."),
      };
      say(
        errors[String(e)] ||
          t(
            "操作失敗，請檢查連線和權限。",
            "Failed. Check connection and permissions.",
          ),
      );
    } finally {
      setBusy(false);
    }
  }
  const active = profiles.filter((p) => !source || p.id === source);
  const rows = timeline(active, query);
  const live = active
    .flatMap((p) => p.data.live.map((w, index) => ({ w, index, p })))
    .filter(({ w }) => matches(w, query));
  const connected = profiles.filter((p) => p.online).length;
  const gecko = ["Zen", "Firefox"].includes(browser);
  return (
    <section className="bh" aria-label={t("瀏覽器", "Browsers")}>
      <header className="bh-line">
        <h3>{t("瀏覽器", "Browsers")}</h3>
        <small className={connected && !failed ? "bh-on" : ""}>
          ●{" "}
          {demo ? t("範例資料 · 僅供預覽", "Sample data · Preview only") : failed
            ? t(
                "橋接失敗，請檢查本機連接埠 43879",
                "Bridge unavailable. Check local port 43879",
              )
            : connected
              ? connected +
                t(
                  " 個設定檔已連線",
                  connected === 1 ? " profile online" : " profiles online",
                )
              : t("尚未連線", "Disconnected")}
        </small>
      </header>
      <nav>
        {[
          t("歷史收納", "History"),
          t("即時視窗", "Live windows"),
          t("智慧分類", "Smart groups"),
          t("連線設定", "Connections"),
        ].map((name, i) => (
          <button
            key={i}
            aria-pressed={view === i}
            onClick={() => {
              show(i);
              say("");
              search("");
            }}
          >
            {name}
          </button>
        ))}
      </nav>
      <div role="status">{busy ? t("處理中…", "Working…") : message}</div>
      {view === 3 ? (
        <div className="bh-settings">
          {profiles.map((p) => (
            <article key={p.id}>
              <b>
                {label(p)} ·{" "}
                {p.online && !failed
                  ? t("已連線", "Online")
                  : t("離線", "Offline")}
              </b>
              <Name
                disabled={blocked || !p.online}
                value={p.data.profileName}
                t={t}
                save={(name) => run(p, { op: "profile", name })}
              />
              <label>
                <input
                  type="checkbox"
                  disabled={blocked || !p.online}
                  checked={!!p.data.autoEnabled}
                  onChange={(e) =>
                    run(p, { op: "auto", enabled: e.target.checked })
                  }
                />
                {t(
                  "每 15 分鐘自動快照，保留最近 10 次變更",
                  "Auto-snapshot every 15 minutes. Keep 10 changes.",
                )}
              </label>
            </article>
          ))}
          <h4>{t("連接新的設定檔", "Connect a profile")}</h4>
          <div className="bh-tools">
            <select
              value={browser}
              aria-label={t("瀏覽器", "Browser")}
              onChange={(e) => select(e.target.value)}
            >
              {browsers.map((b) => (
                <option key={b}>{b}</option>
              ))}
            </select>
            <button disabled={busy || demo} onClick={() => run()}>
              {t("準備並顯示資料夾", "Prepare and reveal folder")}
            </button>
          </div>
          <p>
            {browser === "Safari"
              ? t(
                  "需先以 Xcode 轉換並簽署 Safari Web Extension，尚未驗證。",
                  "Requires conversion and signing as a Safari Web Extension in Xcode. Untested.",
                )
              : gecko
                ? t(
                    "測試版。在 about:debugging 的「此 Firefox」暫時載入 manifest.json。重啟後需重載。",
                    "Experimental. Temporarily load manifest.json in about:debugging → This Firefox. Reload after restart.",
                  )
                : t(
                    "在目標設定檔開啟擴充功能管理，啟用開發人員模式，載入未封裝的 HengentOS " +
                      browser +
                      " 1.5.0 資料夾。舊版請保留資料並沿用原 ID，請勿解除安裝。",
                    "In the target profile, enable developer mode in Extensions and load the unpacked HengentOS " +
                      browser +
                      " 1.5.0 folder. Keep the existing ID and data. Do not uninstall 1.4.0.",
                  )}
          </p>
          <small>
            {t(
              "只在對應瀏覽器載入。允許一般分頁、本機儲存和 127.0.0.1。資料夾含私人配對金鑰，請勿分享。無痕視窗不收納。",
              "Load only in the named browser. Allow regular tabs, local storage and 127.0.0.1. Keep the pairing folder private. Incognito windows are excluded.",
            )}
          </small>
        </div>
      ) : (
        <>
          <div className="bh-tools">
            <input
              type="search"
              aria-label={t("搜尋", "Search")}
              placeholder={t(
                "搜尋視窗、標題或網址",
                "Find a window, title or URL",
              )}
              value={query}
              onChange={(e) => search(e.target.value)}
            />
            <select
              aria-label={t("設定檔", "Profile")}
              value={source}
              onChange={(e) => choose(e.target.value)}
            >
              <option value="">{t("所有設定檔", "All profiles")}</option>
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {label(p)}
                </option>
              ))}
            </select>
          </div>
          {active.some((p) => p.data.corrupt || p.data.autoError) && (
            <p className="bh-warn">
              {t(
                "歷史讀取或快照不完整，請檢查受限制頁面與儲存空間。",
                "History or snapshot incomplete. Check restricted tabs and storage.",
              )}
            </p>
          )}
          {view === 2 && (
            <p>
              {t(
                "依網站在本機分類。建立群組會略過釘選與已分組的頁面。",
                "Local site rules. Grouping skips pinned and grouped tabs.",
              )}
            </p>
          )}
          {!(view ? live : rows).length && (
            <div className="bh-empty">
              {connected
                ? t("沒有符合的視窗", "No matching windows")
                : t(
                    "開啟已配對的瀏覽器，或前往連線設定。",
                    "Open a paired browser or visit Connections.",
                  )}
              {!connected && (
                <button onClick={() => show(3)}>
                  {t("連線設定", "Connections")}
                </button>
              )}
            </div>
          )}
          {view === 0
            ? rows.map(({ record, p, w, index }) => (
                <WindowRow
                  key={p.id + record.id + index}
                  {...{ record, p, w, index, t, run, blocked, zh }}
                  smart={false}
                />
              ))
            : live.map(({ w, p, index }) => (
                <WindowRow
                  key={p.id + view + "-" + w.id}
                  {...{ w, p, index, t, run, blocked, zh }}
                  smart={view === 2}
                />
              ))}
        </>
      )}
    </section>
  );
}
