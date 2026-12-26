import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { SettingsPane } from "../securityDetail";
import type { Lang } from "../i18n";
import {
  change,
  weakSecurity,
  EXAMPLE,
  EXAMPLE_PING,
  EXAMPLE_SPEED,
  recommendations,
  summarize,
  type Latency,
  type Speed,
} from "../network";
import { useSource } from "./ccShared";
import "../network.css";

type Props = { lang: Lang; isDemo: boolean };
type Check = "speed" | "ping" | "settings";

const tips = {
  upload: [
    "上傳反應較慢。試著調低同步軟體的上傳上限，再比較上傳 RPM。",
    "Low upload responsiveness. Try a lower upload cap in your sync app, then compare upload RPM.",
  ],
  width: [
    "目前為 160 MHz。若速度起伏大，可在自己的路由器試用 80 MHz，重測後保留較快的設定。",
    "Using 160 MHz. If speed varies, compare 80 MHz on your own router and keep the better result.",
  ],
  place: [
    "訊號較弱。把 Mac 往門口移半公尺，再測一次路由器延遲。",
    "Weak signal. Move the Mac half a metre towards the door and check router latency again.",
  ],
  airdrop: [
    "AirDrop 允許所有人。若偶爾卡頓，試著從控制中心暫停接收，再測一次路由器延遲。",
    "AirDrop accepts everyone. For intermittent stalls, pause receiving in Control Centre and retest router latency.",
  ],
  jitter: [
    "部分回應延遲較高或未送達。先停掉大檔傳輸再測，確認是否仍有尖峰。",
    "Late or missing replies. Pause large transfers and retest for spikes.",
  ],
  repeat: [
    "一次只改一個條件，在同一位置連測兩次，對照前後速度和回應時間。",
    "Change one thing at a time. Test twice in the same spot to compare speeds and response times.",
  ],
};

// A mode change discards in-flight results as well as previous measurements.
export function NetworkPanel(props: Props) {
  return <NetworkSession key={String(props.isDemo)} {...props} />;
}

function NetworkSession({ lang, isDemo }: Props) {
  const zh = lang === "zh";
  const t = (cn: string, en: string) => (zh ? cn : en);
  const [version, refresh] = useState(0);
  const local = useSource("network_local", EXAMPLE, isDemo, version);
  const [speeds, setSpeeds] = useState<Speed[]>(isDemo ? [EXAMPLE_SPEED] : []);
  const [pings, setPings] = useState<Latency[]>(isDemo ? [EXAMPLE_PING] : []);
  const [busy, setBusy] = useState<Check | null>(null);
  const locked = useRef(false);
  const [failure, setFailure] = useState<Check | "busy" | null>(null);
  const [speed, previous] = speeds;
  const [ping, before] = pings;
  const stats = ping && summarize(ping.samples);
  const old = before && summarize(before.samples);
  const info = local.data;
  const [clock, setClock] = useState(() => Date.now() / 1000);
  useEffect(() => {
    if (isDemo) return;
    const tick = window.setInterval(() => setClock(Date.now() / 1000), 30000);
    return () => window.clearInterval(tick);
  }, [isDemo]);
  const stale = (at?: number) => !isDemo && at != null && clock - at > 300;
  const tipsForLatest =
    info && !stale(info.at)
      ? recommendations(
          info,
          stale(speed?.at) ? null : (speed ?? null),
          stale(ping?.at) ? null : (ping ?? null),
        )
      : [];
  const wifi = info?.wifi;
  const unavailable = t("未知", "Unknown");
  const time = (at: number) =>
    at
      ? new Date(at * 1000).toLocaleTimeString(zh ? "zh-TW" : "en-GB", { hour12: false })
      : t("範例", "Example");
  const disabled = isDemo || busy !== null;
  async function run(kind: Check, pane: SettingsPane = "firewall") {
    if (isDemo || locked.current) return;
    locked.current = true;
    setBusy(kind);
    setFailure(null);
    try {
      if (kind === "speed") {
        const next = await invoke<Speed>("network_speed");
        setSpeeds((rows) => [next, ...rows.slice(0, 1)]);
      } else if (kind === "ping") {
        const next = await invoke<Latency>("network_router_latency");
        setPings((rows) => [next, ...rows.slice(0, 1)]);
      } else {
        await invoke("open_settings_page", { pane });
      }
    } catch (reason) {
      setFailure(reason === "busy" ? "busy" : kind);
    } finally {
      locked.current = false;
      setBusy(null);
      if (kind !== "settings") refresh((v) => v + 1);
    }
  }

  const errors = {
    speed: t(
      "測速未完成。請確認連線後重試，下方只保留先前成功的結果。",
      "Speed test incomplete. Check connectivity and retry. Only prior successful results are retained.",
    ),
    ping: t(
      "路由器未回應或連線已切換。請重新整理後再試。",
      "No router reply or route changed. Refresh and try again.",
    ),
    settings: t(
      "無法開啟對應頁面，請手動開啟「系統設定」。",
      "Could not open the pane. Open System Settings manually.",
    ),
    busy: t("已有測試進行中，請稍後重試。", "Another test is running. Try again shortly."),
  };
  const air = info?.airdrop;
  const other = info?.listeners?.other;
  return (
    <section className="net" aria-labelledby="net-title">
      <header className="net-head">
        <div>
          <h2 id="net-title">{t("網路", "Network")}</h2>
          <span>
            {isDemo
              ? t("示範資料 · 不讀取裝置或連線測速", "Sample data · No device access or speed tests")
              : t("僅此分頁保留結果，離開即清除", "Results clear when you leave this tab")}
          </span>
        </div>
        <button
          className="btn-ghost"
          disabled={disabled || local.isLoading}
          onClick={() => refresh((v) => v + 1)}
        >
          {local.isLoading ? t("檢查中…", "Checking…") : t("重新檢查本機", "Refresh local checks")}
        </button>
      </header>
      <LocalServers lang={lang} isDemo={isDemo} />
      <div role="status" className="net-message">
        {(stale(info?.at) || stale(speed?.at) || stale(ping?.at)) && (
          <p>
            {t(
              "部分結果已超過 5 分鐘，已從建議中排除。請重新檢查或測速。",
              "Results older than five minutes are excluded from tips. Refresh or test again.",
            )}
          </p>
        )}
        {local.error && (
          <p>{t("無法讀取本機狀態。請重新檢查。", "Could not read local status. Refresh to retry.")}</p>
        )}
        {failure && <p>{errors[failure]}</p>}
      </div>

      <div className="net-grid">
        <section className="net-box net-speed">
          <div className="net-line">
            <h3>{t("網際網路速度", "Internet speed")}</h3>
            {speed && <time>{time(speed.at)}</time>}
          </div>
          <div className="net-pair">
            {(["down", "up"] as const).map((k) => {
              const rpm = speed?.[k === "down" ? "down_rpm" : "up_rpm"];
              return (
                <div key={k}>
                  <span className="net-key">
                    {k === "down" ? t("↓ 下載", "↓ Download") : t("↑ 上傳", "↑ Upload")}
                  </span>
                  <div className="net-rate">
                    <strong>{speed ? speed[k].toFixed(1) : "—"}</strong> Mbps
                  </div>
                  <span>{rpm == null ? "—" : Math.round(rpm)} RPM</span>
                  {previous && (
                    <small>
                      {t("較上次", "vs last")} {change(speed[k], previous[k])}
                    </small>
                  )}
                </div>
              );
            })}
          </div>
          <p>{t("RPM 越高，網路忙碌時的反應越快。", "Higher RPM means quicker responses under load.")}</p>
          {previous && (
            <p>
              {t("上次", "Previous")} {time(previous.at)} · ↓ {previous.down.toFixed(1)} ↑{" "}
              {previous.up.toFixed(1)} Mbps
            </p>
          )}
          <div className="net-action">
            <button className="btn-primary" disabled={disabled} onClick={() => run("speed")}>
              {busy === "speed"
                ? t("測速中…", "Testing…")
                : speed
                  ? t("再次測速", "Test again")
                  : t("開始測速", "Run speed test")}
            </button>
            <p>
              {t(
                "使用 Apple 測速服務，約 20 秒。會消耗大量流量並短暫佔用頻寬。",
                "Uses Apple’s test service for about 20 seconds. May use substantial data and saturate the link.",
              )}
            </p>
          </div>
        </section>

        <section className="net-box">
          <div className="net-line">
            <h3>{t("到路由器的延遲", "Router latency")}</h3>
            {ping && <time>{time(ping.at)}</time>}
          </div>
          <div className="net-rate">
            <strong>{stats ? stats.average.toFixed(1) : "—"}</strong> ms
            <span>{t("平均", "average")}</span>
          </div>
          <div
            className="net-chart"
            role="img"
            aria-label={
              ping
                ? t("依序回應，單位毫秒", "Replies in ms") +
                  " · " +
                  ping.samples.map((n) => n?.toFixed(1) ?? "×").join(", ")
                : t("等待測試", "Awaiting test")
            }
          >
            {ping && stats ? (
              ping.samples.map((ms, index) => (
                <i
                  key={index}
                  className={ms == null ? "lost" : ms > 50 ? "slow" : ""}
                  title={ms == null ? t("未回應", "No reply") : ms.toFixed(1) + " ms"}
                  style={{
                    height: ms === null ? "100%" : Math.max(5, (100 * ms) / Math.max(10, stats.max)) + "%",
                  }}
                />
              ))
            ) : (
              <span>{t("測試 16 次本機到路由器的往返時間", "Measure 16 round trips to your router")}</span>
            )}
          </div>
          <p>
            {t("最高", "Peak")} {stats ? stats.max.toFixed(1) : "—"} ms · {t("未回應", "Missing")}{" "}
            {stats ? stats.lost + "/" + ping.samples.length : "—"}
          </p>
          {old && stats && (
            <p>
              {t("上次平均", "Previous mean")} {old.average.toFixed(1)} ms ·{" "}
              {change(stats.average, old.average)}
            </p>
          )}
          <div className="net-action">
            <button className="btn-ghost" disabled={disabled || !info?.can_ping} onClick={() => run("ping")}>
              {busy === "ping" ? t("測試中…", "Measuring…") : t("測試延遲", "Test latency")}
            </button>
            <p>
              {info?.can_ping
                ? t("只測本機到路由器，不代表外網延遲。", "Local link only. Internet latency can differ.")
                : t("需要直接連線的私人 IPv4 閘道。", "Requires a directly connected private IPv4 gateway.")}
            </p>
          </div>
        </section>

        <section className="net-box">
          <div className="net-line">
            <h3>{t("本機連線", "Local connection")}</h3>
            {info && <time>{time(info.at)}</time>}
          </div>
          <dl>
            <div>
              <dt>{t("預設路由", "Default route")}</dt>
              <dd>
                {!info
                  ? unavailable
                  : wifi
                    ? "Wi-Fi · " + wifi.band + " GHz"
                    : info.ipv4_route
                      ? t("IPv4 · 介面未識別", "IPv4 · Interface unknown")
                      : t("未偵測到 IPv4", "No IPv4 detected")}
              </dd>
            </div>
            <div>
              <dt>{t("頻道 / 寬度", "Channel / width")}</dt>
              <dd>{wifi ? wifi.channel + " / " + (wifi.width ?? "—") + " MHz" : "—"}</dd>
            </div>
            <div>
              <dt>{t("訊號 / 雜訊", "Signal / noise")}</dt>
              <dd>{wifi ? (wifi.signal ?? "—") + " / " + (wifi.noise ?? "—") + " dBm" : "—"}</dd>
            </div>
            <div>
              <dt>{t("Wi-Fi 傳送速率", "Wi-Fi transmit rate")}</dt>
              <dd>{wifi?.link_mbps ? wifi.link_mbps + " Mbps" : "—"}</dd>
            </div>
          </dl>
          <p>
            {t(
              "傳送速率是裝置與基地台的連線速率。上網速度請看測速結果。",
              "Transmit rate describes the local Wi-Fi link. Run a speed test for Internet throughput.",
            )}
          </p>
        </section>

        <section className="net-box">
          <div className="net-line">
            <h3>{t("暴露風險檢查", "Exposure checks")}</h3>
            <button className="net-link" disabled={disabled} onClick={() => run("settings")}>
              {t("開啟防火牆設定", "Firewall settings")} ↗
            </button>
          </div>
          <dl>
            <div>
              <dt>{t("應用程式防火牆", "App firewall")}</dt>
              <dd className={info?.firewall === false ? "warn" : ""}>
                {info?.firewall == null
                  ? unavailable
                  : info.firewall
                    ? t("已開啟", "On")
                    : t("已關閉", "Off")}
              </dd>
            </div>
            <div>
              <dt>{t("Wi-Fi 安全性", "Wi-Fi security")}</dt>
              <dd className={weakSecurity(wifi?.security) ? "warn" : ""}>
                {wifi?.security === "open" ? t("開放式", "Open") : (wifi?.security ?? unavailable)}
              </dd>
            </div>
            <div>
              <dt>AirDrop</dt>
              <dd className={air === "everyone" ? "warn" : ""}>
                {!air
                  ? unavailable
                  : air === "off"
                    ? t("接收關閉", "Receiving off")
                    : air === "everyone"
                      ? t("所有人", "Everyone")
                      : t("只限聯絡人", "Contacts only")}
              </dd>
            </div>
            <div>
              <dt>{t("TCP 監聽 · 僅本機", "TCP listeners · Loopback")}</dt>
              <dd>{info?.listeners?.loopback ?? unavailable}</dd>
            </div>
            <div>
              <dt>{t("TCP 監聽 · 其他介面或全部", "TCP listeners · Other or all interfaces")}</dt>
              <dd className={other ? "warn" : ""}>{other ?? unavailable}</dd>
            </div>
          </dl>
          {weakSecurity(wifi?.security) && (
            <p className="warn">
              {t("建議使用可信任的 WPA2（AES）或 WPA3 網路。", "Use a trusted WPA2 (AES) or WPA3 network.")}
            </p>
          )}
          {info?.firewall === false && (
            <p className="warn">
              {t(
                "防火牆未開啟，請檢查傳入連線和例外。",
                "Firewall off. Review incoming connections and exceptions.",
              )}
            </p>
          )}
          {other != null && other > 0 && (
            <p>
              {t(
                "到「一般 → 共享」檢查不需要的服務，開發伺服器可限制為本機。",
                "Review General → Sharing. Bind development servers to loopback when possible.",
              )}
            </p>
          )}
          <p>
            {t(
              "只統計目前帳號可見的 TCP 監聽，無法判定公網是否能連入。",
              "Only TCP listeners visible to this account are counted. Public reachability is unverified.",
            )}
          </p>
        </section>
      </div>
      {info && (
        <section className="net-box net-tips">
          <div className="net-line">
            <h3>{t("最佳化建議", "Optimization tips")}</h3>
            <div className="net-links">
              <button className="net-link" disabled={disabled} onClick={() => run("settings", "airdrop")}>
                AirDrop ↗
              </button>
              <button className="net-link" disabled={disabled} onClick={() => run("settings", "sharing")}>
                {t("共享設定", "Sharing settings")} ↗
              </button>
            </div>
          </div>
          <ul>
            {tipsForLatest.map((k) => (
              <li key={k}>
                {tips[k][zh ? 0 : 1]}
                {k === "upload" && speed && (
                  <span>
                    {" "}
                    {t("可先試實測上傳的 75%，約", "Try 75% of measured upload, about")}{" "}
                    {Math.max(1, Math.round(speed.up * 125 * 0.75))} KB/s{t("。", ".")}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </section>
  );
}

type LocalServer = {
  pid: number;
  process: string;
  project: string;
  addresses: string[];
  key: string;
  stopped: boolean;
  missing?: boolean;
};

const samples: LocalServer[] = [
  {
    pid: 4012,
    process: "node",
    project: "studio / web",
    addresses: ["127.0.0.1:5173"],
    key: "a",
    stopped: false,
  },
  {
    pid: 4028,
    process: "Python",
    project: "studio / api",
    addresses: ["127.0.0.1:8080"],
    key: "b",
    stopped: false,
  },
  {
    pid: 136,
    process: "ControlCenter",
    project: "",
    addresses: ["*:5000", "*:7000"],
    key: "",
    stopped: false,
  },
];

export function LocalServers({ lang, isDemo }: Props) {
  const zh = lang === "zh";
  const t = (cn: string, en: string) => (zh ? cn : en);
  const [rows, setRows] = useState<LocalServer[] | null>(isDemo ? samples : null);
  const [failed, setFailed] = useState(false);
  const [query, setQuery] = useState("");
  const [projects, setProjects] = useState(false);
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [version, refresh] = useState(0);

  useEffect(() => {
    if (isDemo || busy) return;
    let active = true;
    let pending = false;
    async function load() {
      if (pending || document.hidden) return;
      pending = true;
      try {
        const result = await invoke<LocalServer[]>("local_servers");
        if (active) {
          setRows(result);
          setFailed(false);
        }
      } catch {
        if (active) {
          setRows(null);
          setFailed(true);
        }
      } finally {
        pending = false;
      }
    }
    void load();
    const timer = window.setInterval(load, 5000);
    document.addEventListener("visibilitychange", load);
    return () => {
      active = false;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", load);
    };
  }, [isDemo, busy, version]);

  async function run(row: LocalServer, action: "start" | "stop" | "restart") {
    if (busy || isDemo || !row.key) return;
    setBusy(row.key);
    setMessage("");
    try {
      await invoke("server_action", { key: row.key, action, zh });
      setMessage(
        row.project +
          " · " +
          (row.missing ? t("已停止。", "Stopped.") : action === "stop"
            ? t(
                "已停止，可在本次使用期間再次啟動。",
                "Stopped. You can start it again in this session.",
              )
            : t("已確認原連接埠恢復監聽。", "Listening again on the original port.")),
      );
    } catch (error) {
      const errors: Record<string, string> = {
        cancel: "",
        busy: t("連接埠已被占用，請先檢查清單。", "Port in use. Check the list before starting."),
        timeout: t("程序仍在執行，未強制關閉。", "Still running. No force quit attempted."),
        launch: t("啟動失敗，請檢查專案環境。", "Start failed. Check the project environment."),
        unverified: t(
          "未確認原連接埠，請檢查程序清單。",
          "Original port unconfirmed. Check the process list.",
        ),
      };
      setMessage(
        errors[String(error)] ??
          t("狀態已變更或無法讀取，請重新確認。", "State changed or unavailable. Check again."),
      );
    } finally {
      setBusy("");
    }
  }

  const all = rows ?? [];
  const ports = new Set(
    all.filter((r) => !r.stopped).flatMap((r) => r.addresses.map((a) => a.split(":").pop())),
  );
  const filtered = all
    .filter(
      (r) =>
        (!projects || r.project) &&
        [r.project, r.process, r.pid, ...r.addresses]
          .join(" ")
          .toLowerCase()
          .includes(query.trim().toLowerCase()),
    )
    .sort(
      (a, b) =>
        Number(!!b.key) - Number(!!a.key) ||
        Number(!!b.project) - Number(!!a.project) ||
        a.project.localeCompare(b.project) ||
        a.pid - b.pid,
    );
  const locked = isDemo || !!busy;
  return (
    <section
      className="net-box"
      style={{ marginBottom: 14 }}
      aria-label={t("本機伺服器", "Local servers")}
    >
      <div className="net-line">
        <h3>
          {t("本機伺服器", "Local servers")}{" "}
          <span className="net-key"> · {rows ? ports.size : "—"} TCP</span>
        </h3>
        <time>
          {isDemo
            ? t("示範 · 操作已停用", "Preview · Controls disabled")
            : t("每 5 秒更新", "Updates every 5s")}
        </time>
      </div>
      <div className="net-line">
        <input
          type="search"
          aria-label={t("搜尋伺服器", "Search servers")}
          placeholder={t("搜尋專案、程序、PID 或連接埠", "Project, process, PID or port")}
          style={{
            flex: "1 1 200px",
            minWidth: 0,
            background: "transparent",
            color: "var(--text-bright)",
            border: "1px solid var(--border-strong)",
            borderRadius: 7,
            padding: "9px 12px",
          }}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <label>
          <input
            type="checkbox"
            checked={projects}
            onChange={(e) => setProjects(e.target.checked)}
          />{" "}
          {t("只看專案", "Projects only")}
        </label>
        <button className="btn-ghost" disabled={locked} onClick={() => refresh((v) => v + 1)}>
          {t("更新", "Refresh")}
        </button>
      </div>
      <div style={{ maxHeight: 320, overflowY: "auto" }}>
        {filtered.map((row) => (
          <div
            className="net-line"
            key={row.key || row.pid}
            style={{ padding: "12px 0", borderTop: "1px solid var(--border)" }}
          >
            <div style={{ flex: "1 1 175px", overflowWrap: "anywhere" }}>
              <strong style={{ color: "var(--text-bright)" }}>{row.project || row.process}</strong>
              <p>
                {row.project && row.process + " · "}
                {row.missing && t("目錄已移除 · ", "Directory removed · ")}
                {row.stopped ? t("已停止", "Stopped") : "PID " + row.pid}
              </p>
            </div>
            <code
              className={row.stopped ? "" : "net-key"}
              style={{
                flex: "1 1 155px",
                overflowWrap: "anywhere",
                background: "transparent",
                padding: 0,
              }}
            >
              {row.addresses.join(" · ")}
            </code>
            <div className="net-line" style={{ minWidth: 150, justifyContent: "flex-end" }}>
              {!row.key ? (
                t("唯讀", "Read only")
              ) : busy === row.key ? (
                t("處理中…", "Working…")
              ) : row.stopped ? (
                <button className="btn-ghost" disabled={locked} onClick={() => run(row, "start")}>
                  {t("啟動", "Start")}
                </button>
              ) : (
                <>
                  {!row.missing && (
                    <button className="btn-ghost" disabled={locked} onClick={() => run(row, "restart")}>
                      {t("重啟", "Restart")}
                    </button>
                  )}
                  <button
                    className="btn-ghost"
                    style={{ color: "#ffa8a2" }}
                    disabled={locked}
                    onClick={() => run(row, "stop")}
                  >
                    {t("停止", "Stop")}
                  </button>
                </>
              )}
            </div>
          </div>
        ))}
        {failed ? (
          <p role="alert">
            {t("無法讀取本機連接埠，請按更新重試。", "Cannot read local ports. Refresh to retry.")}
          </p>
        ) : !rows ? (
          <p>{t("正在讀取…", "Reading listeners…")}</p>
        ) : (
          !filtered.length && <p>{t("沒有符合的服務", "No matching services")}</p>
        )}
      </div>
      <p role="status" className={message ? "net-key" : ""}>
        {message ||
          t(
            "僅可控制已辨識、只在本機監聽的開發伺服器。* 表示監聽所有介面。",
            "Controls require a recognized loopback development server. * means all interfaces.",
          )}
      </p>
    </section>
  );
}
