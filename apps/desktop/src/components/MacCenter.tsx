import { BrowserHub } from "./BrowserHub";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { example, type AppEntry, type Inventory } from "../localApps";
import {
  actionFor,
  quitTarget,
  sampleMac,
  type MacSnapshot,
  type Service,
} from "../macCenter";
import { LocalApps } from "./LocalApps";
import { LocalServers } from "./NetworkPanel";

type View = "browsers" | "apps" | "startup" | "processes" | "servers";
type Props = { zh: boolean; demo: boolean };

export function MacCenter({ zh, demo }: Props) {
  const t = (z: string, e: string) => (zh ? z : e);
  const [view, setView] = useState<View>("apps");
  const [mac, setMac] = useState<MacSnapshot | null>(() =>
    demo ? sampleMac() : null,
  );
  const [failed, setFailed] = useState(false);
  const [revision, refresh] = useState(0);
  const [snapshot, setSnapshot] = useState<
    { data: Inventory; at: number } | undefined
  >(() =>
    demo ? { data: example(Date.now() / 1000), at: Date.now() } : undefined,
  );
  const [scanning, setScanning] = useState(false);
  const [scanFailed, setScanFailed] = useState(false);
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState("");
  const [query, setQuery] = useState("");
  const [metric, setMetric] = useState<"rss" | "cpu">("rss");
  const [manageable, setManageable] = useState(false);

  useEffect(() => {
    if (demo || pending) return;
    let active = true;
    let loading = false;
    async function load() {
      if (document.hidden || loading) return;
      loading = true;
      try {
        const result = await invoke<MacSnapshot>("mac_snapshot");
        if (active) {
          setMac(result);
          setFailed(false);
        }
      } catch {
        if (active) setFailed(true);
      } finally {
        loading = false;
      }
    }
    void load();
    const timer =
      view === "processes" ? window.setInterval(load, 10000) : undefined;
    document.addEventListener("visibilitychange", load);
    return () => {
      active = false;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", load);
    };
  }, [demo, view, pending, revision]);

  async function scan() {
    if (scanning) return;
    setScanning(true);
    setScanFailed(false);
    try {
      const data = demo
        ? example(Date.now() / 1000)
        : await invoke<Inventory>("local_app_inventory");
      setSnapshot({ data, at: Date.now() });
    } catch {
      setScanFailed(true);
    } finally {
      setScanning(false);
    }
  }

  async function act(run: () => Promise<void>, success: string) {
    if (demo || pending) return;
    setPending(true);
    setMessage("");
    try {
      await run();
      setMessage(success);
    } catch (error) {
      const code = String(error);
      if (code === "cancelled" || code === "cancel") return;
      const errors: Record<string, string> = {
        running: t(
          "App 仍在執行，請先儲存工作並結束程式。",
          "Save your work and quit the running app first.",
        ),
        stale: t("狀態已改變，請重新掃描。", "State changed. Please rescan."),
        blocked: t("此項目受保護，無法操作。", "This item is protected."),
      };
      setMessage(
        errors[code] ??
          t(
            "操作未完成，請確認權限與最新狀態。",
            "Action incomplete. Check permissions and current status.",
          ),
      );
    } finally {
      setPending(false);
    }
  }

  function manage(app: AppEntry) {
    const action = actionFor(app);
    if (!action || scanning) return;
    void act(
      async () => {
        await invoke("app_action", { key: app.key, action, zh });
        if (action === "trash") {
          setSnapshot(
            (s) =>
              s && {
                ...s,
                data: {
                  ...s.data,
                  apps: s.data.apps.filter((a) => a.key !== app.key),
                },
              },
          );
        } else {
          void scan();
        }
      },
      app.name +
        " · " +
        (action === "trash"
          ? t("已移至垃圾桶", "Moved to Trash")
          : t(
              "已請求結束，請留意儲存提示。",
              "Quit requested. Check for save prompts.",
            )),
    );
  }

  function toggle(service: Service) {
    if (!service.user || service.enabled === null || failed) return;
    void act(
      () =>
        invoke("startup_action", {
          label: service.label,
          enabled: !service.enabled,
          zh,
        }),
      service.label +
        " · " +
        (service.enabled ? t("已停用", "Disabled") : t("已啟用", "Enabled")),
    );
  }

  const tabs: [View, string, number?][] = [
    ["apps", t("應用程式", "Apps"), snapshot?.data.apps.length],
    ["browsers", t("瀏覽器", "Browsers")],
    ["startup", t("啟動項目", "Startup"), mac?.startup.length],
    ["processes", t("背景程序", "Processes"), mac?.processes.length],
    ["servers", t("開發伺服器", "Servers")],
  ];
  const modes = {
    login: t("載入時啟動", "At load"),
    scheduled: t("排程執行", "Scheduled"),
    "keep-alive": t("維持執行", "Keep alive"),
    "on-demand": t("按需啟動", "On demand"),
  };
  const states = {
    running: t("執行中", "Running"),
    idle: t("待命", "Idle"),
    unknown: t("狀態未知", "Unknown"),
  };
  const match = (name: string) =>
    name.toLowerCase().includes(query.trim().toLowerCase());
  const services = (mac?.startup ?? []).filter(
    (s) => match(s.label) && (!manageable || (s.user && s.enabled !== null)),
  );
  const processes = (mac?.processes ?? [])
    .filter((p) => match(p.name))
    .sort((a, b) => b[metric] - a[metric]);
  const startup = view === "startup";
  const disabled = demo || pending || failed;
  const history = mac?.time && new Date(mac.time);
  return (
    <section
      className="mac-center"
      aria-label={t("Mac 系統管理中心", "Mac system center")}
    >
      <div className="mac-heading">
        <h2>{t("Mac 系統管理中心", "Mac system center")}</h2>
        <span>
          {demo
            ? t("範例資料 · 操作已停用", "Preview · Controls disabled")
            : history && !isNaN(history.getTime())
              ? t("最近取樣 ", "Last sample ") +
                history.toLocaleString(zh ? "zh-TW" : "en-AU") +
                " · " +
                mac?.samples +
                t(" 筆", " samples")
              : t("僅在本機處理", "On this Mac only")}
        </span>
      </div>
      <nav className="mac-nav" aria-label={t("管理工具", "Management tools")}>
        {tabs.map(([id, label, count]) => (
          <button
            key={id}
            aria-pressed={view === id}
            onClick={() => {
              setView(id);
              setQuery("");
            }}
          >
            {label}
            {count !== undefined && <span>{count}</span>}
          </button>
        ))}
      </nav>
      {message && <p role="status">{message}</p>}
      <div hidden={view !== "apps"}>
        <LocalApps
          zh={zh}
          demo={demo}
          snapshot={snapshot}
          busy={scanning}
          pending={pending}
          error={scanFailed}
          scan={scan}
          onAction={manage}
        />
      </div>
      {view === "browsers" && <BrowserHub zh={zh} demo={demo} />}
      {view === "servers" && (
        <div className="net">
          <LocalServers lang={zh ? "zh" : "en"} isDemo={demo} />
        </div>
      )}
      {(startup || view === "processes") && (
        <section className="la">
          <header>
            <h3>
              {startup
                ? t("登入與背景服務", "Login & background services")
                : t("程序資源用量", "Process usage")}
            </h3>
            <button
              disabled={pending || demo}
              onClick={() => refresh((v) => v + 1)}
            >
              {t("更新", "Refresh")}
            </button>
          </header>
          {failed && (
            <p role="alert">
              {t(
                "更新失敗，現有資料可能已過期。",
                "Refresh failed. Results may be stale.",
              )}
            </p>
          )}
          {!mac && !failed && <p role="status">{t("讀取中…", "Loading…")}</p>}
          <div className="la-tools">
            <input
              type="search"
              aria-label={t("搜尋", "Search")}
              value={query}
              placeholder={
                startup
                  ? t("搜尋服務名稱", "Search services")
                  : t("搜尋程序名稱", "Search processes")
              }
              onChange={(e) => setQuery(e.target.value)}
            />
            {startup ? (
              <>
                <button
                  aria-pressed={manageable}
                  onClick={() => setManageable(!manageable)}
                >
                  {t("可管理", "Manageable")}
                </button>
                <button
                  disabled={demo || pending}
                  onClick={() => void act(() => invoke("open_login_items"), "")}
                >
                  {t("系統登入項目 ↗", "Login Items settings ↗")}
                </button>
              </>
            ) : (
              <select
                aria-label={t("排序", "Sort")}
                value={metric}
                onChange={(e) =>
                  setMetric(e.target.value === "cpu" ? "cpu" : "rss")
                }
              >
                <option value="rss">{t("記憶體優先", "Highest RSS")}</option>
                <option value="cpu">{t("CPU 優先", "Highest CPU")}</option>
              </select>
            )}
          </div>
          <p>
            {startup
              ? t(
                  "這裡列出 launchd 服務。停用會停止該服務並關閉自動啟動。登入時開啟的 App 請至系統登入項目調整。",
                  "Disabling a launchd service stops it and prevents automatic startup. Manage login apps in Login Items settings.",
                )
              : t(
                  "每 10 秒更新。RSS 包含共用記憶體。掃描 App 後可結束已確認的應用程式。",
                  "Updates every 10s. RSS includes shared memory. Scan apps to quit verified applications.",
                )}
          </p>
          {!startup && !snapshot && (
            <button disabled={scanning || pending} onClick={scan}>
              {scanning
                ? t("盤點中…", "Scanning…")
                : t("掃描 App", "Scan apps")}
            </button>
          )}
          {!startup && scanFailed && (
            <p role="alert">
              {t("App 掃描失敗，請重試。", "App scan failed. Try again.")}
            </p>
          )}
          <div className="la-results">
            {mac && !(startup ? services : processes).length && (
              <p>{t("沒有符合條件的項目。", "No matching entries.")}</p>
            )}
            {startup
              ? services.map((s, index) => (
                  <article className="mac-row" key={s.label + s.user + index}>
                    <div>
                      <strong>{s.label}</strong>
                      <small>
                        {s.user ? t("個人", "User") : t("全機", "Machine")} ·{" "}
                        {modes[s.mode]}
                      </small>
                    </div>
                    <span className={s.state === "running" ? "la-keep" : ""}>
                      {states[s.state]}
                    </span>
                    {s.enabled === null || !s.user ? (
                      <small>{t("唯讀", "Read only")}</small>
                    ) : (
                      <button disabled={disabled} onClick={() => toggle(s)}>
                        {s.enabled ? t("停用", "Disable") : t("啟用", "Enable")}
                      </button>
                    )}
                  </article>
                ))
              : processes.map((p) => {
                  const target = quitTarget(snapshot?.data.apps ?? [], p.name);
                  return (
                    <article key={p.name} className="mac-row">
                      <div>
                        <strong>{p.name}</strong>
                        <small>
                          {p.count}{" "}
                          {t("個程序", p.count === 1 ? "process" : "processes")}
                          {!!p.observations && (
                            <> · {t("取樣出現 ", "Seen in ")}{p.observations}/{mac?.samples}
                              {t(" 次，峰值 ", " samples, peak ")}{p.peak} MiB</>
                          )}
                        </small>
                      </div>
                      <div>
                        <b>{p.rss.toLocaleString()} MiB</b>
                        <small>CPU {p.cpu.toFixed(1)}%</small>
                        <div aria-hidden="true" className="mac-meter">
                          <div
                            style={{
                              width:
                                (p[metric] /
                                  Math.max(1, processes[0][metric])) *
                                  100 +
                                "%",
                            }}
                          />
                        </div>
                      </div>
                      {target ? (
                        <button
                          className="mac-quit"
                          disabled={disabled || scanning}
                          onClick={() => manage(target)}
                        >
                          {t("結束", "Quit")}
                        </button>
                      ) : (
                        <small>{t("唯讀", "Read only")}</small>
                      )}
                    </article>
                  );
                })}
          </div>
        </section>
      )}
    </section>
  );
}
