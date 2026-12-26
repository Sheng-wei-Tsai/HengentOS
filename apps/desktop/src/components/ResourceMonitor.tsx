import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Lang } from "../i18n";
import {
  demoSnapshot, distribution, formatValue, metrics, processList,
  type Filter, type Grouping, type Metric, type SampleProcess, type Snapshot,
} from "../resources";
import "../resources.css";

function useLive(isDemo: boolean, paused: boolean) {
  const [sample, setSample] = useState<Snapshot | null>(null);
  const [at, setAt] = useState<Date>();
  const [error, setError] = useState(false);
  const busy = useRef(false);
  useEffect(() => {
    if (isDemo || paused) return;
    let closed = false;
    let timer: number;
    const read = async () => {
      if (closed || document.hidden) return;
      if (busy.current) {
        timer = window.setTimeout(read, 350);
        return;
      }
      busy.current = true;
      let delay = 3000;
      try {
        const next = await invoke<Snapshot>("resource_snapshot");
        if (closed || document.hidden) return;
        setSample(next);
        setError(false);
        setAt(new Date());
        if (!next.seconds) delay = 1000;
      } catch {
        if (!closed) setError(true);
        delay = 5000;
      } finally {
        busy.current = false;
        if (!closed && !document.hidden) {
          window.clearTimeout(timer);
          timer = window.setTimeout(read, delay);
        }
      }
    };
    const visibility = () => {
      window.clearTimeout(timer);
      if (!document.hidden) void read();
    };
    document.addEventListener("visibilitychange", visibility);
    void read();
    return () => {
      closed = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [isDemo, paused]);
  return { sample: isDemo ? demoSnapshot : sample, at, error };
}

const pct = (n: number) => n > 0 && n < .001 ? "<0.1%" : (n * 100).toFixed(1) + "%";
const device = (n: number | null) => n == null ? "—" : n.toFixed(1) + "%";

export function ResourceMonitor({ lang, isDemo }: { lang: Lang; isDemo: boolean }) {
  const zh = lang === "zh";
  const [paused, setPaused] = useState(false);
  const [metric, setMetric] = useState<Metric>("energy_mw");
  const [by, setBy] = useState<Grouping>("project");
  const projects = by === "project";
  const [filter, setFilter] = useState<Filter>(null);
  const [query, setQuery] = useState("");
  const [onlyEligible, setOnlyEligible] = useState(false);
  const [limit, setLimit] = useState(8);
  const [confirming, setConfirming] = useState(false);
  const [notice, setNotice] = useState("");
  const { sample: s, at, error } = useLive(isDemo, paused || confirming);
  const data = useMemo(() => {
    const rows = s?.processes ?? [];
    return {
      chart: distribution(rows, metric, by),
      power: distribution(rows, "energy_mw"),
      list: processList(onlyEligible ? rows.filter(p => p.can_stop) : rows, metric, filter, query, by),
    };
  }, [s, metric, filter, query, onlyEligible, by]);
  const { chart, power, list } = data;
  const { slices } = chart;
  const top = slices[0];
  const selected = filter && "work" in filter ? slices.find(item => item.work === filter.work) : null;
  const focus = selected ?? top;
  const driver = top?.work && s ? processList(s.processes, metric, {work: top.work}, "", by)[0] : null;
  const words = zh
    ? { energy_mw: "即時功耗", cpu: "CPU", gpu_ms: "GPU", memory: "記憶體" }
    : { energy_mw: "Process power", cpu: "CPU", gpu_ms: "GPU", memory: "Memory" };
  const help = zh ? {
    energy_mw: "依 macOS 可讀取的程序耗能估算平均功率。螢幕和其他硬體耗電未計入。",
    cpu: "圓環依已測得的 CPU 時間分配。下方程序用量以整台 Mac 為 100%。",
    gpu_ms: "圓環依可歸屬的 GPU 執行時間分配。上方顯示整機 GPU 使用率。",
    memory: "圓環依可讀取的程序記憶體用量分配。共享和系統記憶體會使總和與整機不同。",
  } : {
    energy_mw: "Average power from available macOS process energy counters. Excludes the display and other hardware.",
    cpu: "Slices use measured CPU time. Process values below are percentages of total Mac capacity.",
    gpu_ms: "Slices use attributable GPU time. The GPU reading above is device utilization.",
    memory: "Slices use measured process footprints. Shared and system memory make the device total different.",
  };
  const warm = s && (!s.seconds || s.seconds > 12) && metric !== "memory";
  const other = projects ? (zh ? "其他專案" : "Other projects") : (zh ? "其他工作" : "Other work");
  const label = (key: string | null) => key === null ? other : key || (zh ? "未歸屬專案" : "Unattributed");
  const grouping = projects ? (zh ? "專案" : "Project") : (zh ? "工作與軟體" : "Work & apps");
  const val = (n: number | null, m = metric) => formatValue(n, m, s?.cores ?? 1);
  const labels = s && {
    energy_mw: !s.seconds || s.seconds > 12 || !power.measured ? "—" : val(power.total, "energy_mw"),
    cpu: s.seconds > 12 ? "—" : device(s.cpu),
    gpu_ms: device(s.gpu), memory: val(s.memory_used, "memory"),
  };
  const choose = (next: Filter) => {
    setFilter(next); setQuery(""); setLimit(8);
  };
  const stop = async (p: SampleProcess) => {
    if (confirming || paused || !p.can_stop || isDemo || error) return;
    setConfirming(true);
    setNotice("");
    try {
      const sent = await invoke<boolean>("confirm_resource_stop", { pid: p.pid, started: p.started, lang });
      setNotice(sent
        ? (zh ? `已向 ${p.name}（${p.pid}）送出結束要求，請查看更新後的清單。` : `Exit requested for ${p.name} (${p.pid}). Check the refreshed list.`)
        : (zh ? "已取消，程序未變更。" : "Cancelled. No change requested."));
    } catch {
      setNotice(zh ? "無法結束。程序可能已變更、結束或受保護，請重新確認。" : "Could not stop this process. It may have changed, exited or be protected.");
    } finally { setConfirming(false); }
  };
  let offset = 0;
  const othersLabel = filter && ("work" in filter ? label(filter.work) : other);
  return (
    <section className="rm" aria-label={zh ? "即時資源" : "Live resources"}>
      <header className="rm-header">
        <div>
          <h2>{zh ? "即時資源" : "Live resources"}</h2>
          <span className="rm-meta">
            <i className={isDemo || paused || error || confirming ? "rm-off" : ""} />
            {isDemo ? (zh ? "範例資料 · 僅供預覽" : "Sample data · Preview only") :
              error ? (zh ? "資料已過期 · 等待重試" : "Stale data · Retrying") :
              paused || confirming ? (zh ? "已暫停" : "Paused") :
              at ? (zh ? "每 3 秒更新" : "Refreshes every 3s") : (zh ? "正在取樣" : "Sampling")}
            {!isDemo && at && <time> · {at.toLocaleTimeString([], { hour12: false })}</time>}
          </span>
        </div>
        {!isDemo && <button disabled={confirming} className="rm-btn" onClick={() => setPaused(!paused)}>
          {paused ? (zh ? "繼續更新" : "Resume") : (zh ? "暫停更新" : "Pause")}
        </button>}
      </header>
      {error && <p role="alert">{zh ? "讀取失敗，請保持視窗開啟。顯示的是上次成功讀值。" : "Reading failed. Keep this window open. Any values shown are from the last update."}</p>}
      {s && labels && <>
        <div className="rm-metrics">
          {metrics.map(m => <button key={m} aria-pressed={m === metric}
            onClick={() => { setMetric(m); choose(null); }}>
            <span>{words[m]}</span><strong>{labels[m]}</strong>
            <small>{m === "memory" ? (zh ? "總計 " : "of ") + val(s.memory_total, m)
              : m === "energy_mw" ? (zh ? "已測程序合計" : "Measured processes")
              : (zh ? "整機使用率" : "Device usage")}</small>
          </button>)}
        </div>
        <div className="rm-groups" role="group" aria-label={zh ? "分組方式" : "Group by"}>
          <button aria-pressed={projects} onClick={() => { setBy("project"); choose(null); }}>{zh ? "按專案" : "Projects"}</button>
          <button aria-pressed={!projects} onClick={() => { setBy("work"); choose(null); }}>{zh ? "工作與軟體" : "Work & apps"}</button>
        </div>
        <div className="rm-body">
          <div className="rm-chart">
            <svg viewBox="0 0 120 120" role="img" aria-label={grouping + " · " + words[metric] + " · " + slices.map(v => label(v.work) + " " + pct(v.share)).join(", ")}>
              <circle cx="60" cy="60" r="49" fill="none" stroke="#262930" strokeWidth="14"/>
              {!warm && slices.map((slice, i) => {
                const start = offset;
                offset += slice.share;
                const gap = slices.length > 1 ? Math.min(.005, slice.share / 3) : 0;
                return <circle key={i} cx="60" cy="60" r="49" fill="none" stroke={slice.color} strokeWidth="14"
                  transform="rotate(-90 60 60)" pathLength="1" strokeDasharray={`${slice.share - gap} 1`}
                  strokeDashoffset={-start} onClick={() => choose(slice.work === null ? {others:[...chart.first]} : {work:slice.work})}>
                  <title>{label(slice.work)} · {pct(slice.share)}</title>
                </circle>;
              })}
            </svg>
            <div>
              <small>{!warm && focus ? label(focus.work) : grouping}</small>
              <b>{!warm && focus ? pct(focus.share) : "—"}</b>
            </div>
          </div>
          <div className="rm-legend">
            <h3>{grouping} · {words[metric]}{zh ? "佔比" : " share"} <small>{!warm && s.seconds > 0 && metric !== "memory" && (zh ? `過去 ${s.seconds.toFixed(1)} 秒` : `Last ${s.seconds.toFixed(1)}s`)}</small></h3>
            {warm ? <p>{zh ? "正在計算兩次取樣的差值…" : "Waiting for the next reading…"}</p> :
              !slices.length ? <p>{chart.measured ? (zh ? "這段時間未測得活動。" : "No measured activity.") : (zh ? "此 Mac 暫無可用的程序讀值，請切換其他指標。" : "Process readings unavailable. Try a different metric.")}</p> :
              slices.map(({ work, color, share, value }) => <button key={work ?? 0}
                aria-pressed={filter !== null && ("work" in filter ? filter.work === work : work == null)}
                onClick={() => choose(work === null ? { others: [...chart.first] } : { work })}>
                <i style={{ background: color }} /><span title={label(work)}>{label(work)}</span>
                <small>{val(value)}</small><b>{pct(share)}</b>
              </button>)}
          </div>
        </div>
        {!warm && driver && <p className="rm-cause">
          {projects ? (zh ? "用量最高的專案" : "Top project") : (zh ? "用量最高的工作" : "Top workload")}　<strong>{top.work}</strong> · {pct(top.share)}
          <span>　{zh ? "主要程序" : "Leading process"}　{driver.work !== top.work ? driver.work + " · " : ""}{driver.name} · PID {driver.pid}</span>
        </p>}
        <p className="rm-note">{help[metric]} {projects
          ? (zh ? "同一專案的工作區會合計。點選專案查看各工作區與程序，灰色代表無法歸屬的用量。" : "Worktrees count toward their project. Choose one to see its processes. Gray indicates unattributed usage.")
          : (zh ? "點選工作查看程序。" : "Select a workload to see its processes.")}</p>
        <div className="rm-tools">
          <h3>{zh ? "程序" : "Processes"} · {list.length}</h3>
          {filter && <button className="rm-btn" onClick={() => choose(null)}>{othersLabel} ×</button>}
          {!isDemo && <label><input type="checkbox" checked={onlyEligible} onChange={e => { setOnlyEligible(e.target.checked); setLimit(8); }}/>
            {zh ? "只看可結束的程序" : "Show stoppable only"}</label>}
          <input type="search" aria-label={zh ? "搜尋程序" : "Search processes"} placeholder={zh ? "專案、程序或 PID" : "Project, process or PID"}
            value={query} onChange={e => { setQuery(e.target.value); setLimit(8); }}/>
        </div>
        {notice && <p role="status">{notice}</p>}
        <div className="rm-table">
          {list.slice(0, limit).map(p =>
            <div className="rm-process" key={p.pid + "-" + p.started}>
              <div><strong>{p.name}</strong><small>{p.work} · PID {p.pid}</small></div>
              <b>{warm || (!p.started && metric !== "gpu_ms") ? "—" : val(p[metric])}</b>
              {p.can_stop && !isDemo ? <button className="rm-btn rm-stop" disabled={paused || confirming || error}
                aria-label={(zh ? "結束 " : "Stop ") + p.name + " PID " + p.pid} onClick={() => void stop(p)}>{zh ? "結束…" : "Stop…"}</button>
                : <small>{zh ? "唯讀" : "Read only"}</small>}
            </div>)}
        </div>
        {!list.length && <p>{zh ? "沒有符合的程序。" : "No matching processes."}</p>}
        {list.length > limit && <button className="rm-btn" onClick={() => setLimit(limit + 20)}>{zh ? "顯示更多" : "Show more"}</button>}
        {!isDemo && <div className="rm-footer"><p className="rm-note">{zh ? "僅能要求結束你啟動的部分開發與測試程序。macOS 會先請你確認。其他程序請使用「活動監視器」。" : "Only eligible development and test processes can be stopped after macOS confirmation. Use Activity Monitor for other processes."}</p>
          <button className="rm-btn" onClick={() => void invoke("open_activity_monitor").catch(() =>
            setNotice(zh ? "無法開啟活動監視器。" : "Cannot open Activity Monitor."))}>
            {zh ? "開啟活動監視器 ↗" : "Open Activity Monitor ↗"}
          </button>
        </div>}
      </>}
    </section>
  );
}
