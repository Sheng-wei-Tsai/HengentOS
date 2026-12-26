import { useMemo, useState } from "react";
import { actionFor } from "../macCenter";
import {
  analyze,
  categories,
  type AppEntry,
  type Inventory,
} from "../localApps";
import "../localApps.css";

function size(n: number | null) {
  if (n === null) return "—";
  return n >= 2 ** 30
    ? (n / 2 ** 30).toFixed(1) + " GiB"
    : n < 2 ** 20
      ? Math.ceil(n / 1024) + " KiB"
      : Math.round(n / 2 ** 20) + " MiB";
}

type Props = {
  zh: boolean;
  demo: boolean;
  snapshot?: { data: Inventory; at: number };
  busy: boolean;
  pending: boolean;
  error: boolean;
  scan: () => void;
  onAction: (app: AppEntry) => void;
};

export function LocalApps({
  zh,
  demo,
  snapshot,
  busy,
  pending,
  error,
  scan,
  onAction,
}: Props) {
  const t = (z: string, e: string) => (zh ? z : e);
  const [query, setQuery] = useState(""),
    [category, setCategory] = useState(""),
    [scope, setScope] = useState(""),
    [sort, setSort] = useState("size");
  const all = useMemo(
    () => (snapshot ? analyze(snapshot.data.apps, snapshot.at / 1000) : []),
    [snapshot],
  );
  const group = (k: keyof typeof categories) => categories[k][zh ? 0 : 1];
  const loc = {
    system: t("系統", "System"),
    shared: t("共用", "Shared"),
    user: t("個人", "User"),
  };
  const unknown = t("未知", "Unknown");
  const list = all.filter(
    (a) =>
      (!category || category === a.group) &&
      (a.name + " " + a.id).toLowerCase().includes(query.toLowerCase().trim()),
  );
  const filters: [string, string, (a: (typeof all)[number]) => boolean][] = [
    ["", t("全部", "All"), () => true],
    ["review", t("考慮移除", "Review removal"), (a) => a.review],
    ["stale", t("90 天未開啟", "90+ days idle"), (a) => a.stale],
    ["peers", t("同類比較", "Alternatives"), (a) => a.peers.length > 0],
    ["unknown", t("日期未知", "Undated"), (a) => a.days === null],
    ["locked", t("受保護", "Protected"), (a) => !actionFor(a)],
    ["running", t("執行中", "Running"), (a) => a.running],
  ];
  if (all.some((a) => a.duplicate) || scope === "duplicate") {
    filters.push([
      "duplicate",
      t("重複安裝", "Duplicate IDs"),
      (a) => a.duplicate,
    ]);
  }
  const rows = list
    .filter(filters.find(([key]) => key === scope)![2])
    .sort((a, b) => {
      if (sort === "name") return a.name.localeCompare(b.name);
      if (sort === "group")
        return (
          group(a.group).localeCompare(group(b.group)) ||
          (b.last ?? 0) - (a.last ?? 0)
        );
      if (sort === "old") return (a.last ?? Infinity) - (b.last ?? Infinity);
      if (sort === "recent") return (b.last ?? 0) - (a.last ?? 0);
      return (b.bytes ?? -1) - (a.bytes ?? -1);
    });
  const available = rows.filter((a) => a.bytes !== null);
  const date = (v: number) =>
    new Date(v).toLocaleDateString(zh ? "zh-TW" : "en-AU");
  return (
    <section className="la">
      <header>
        <h3>{t("應用程式", "Applications")}</h3>
        <button disabled={busy || pending} onClick={scan}>
          {busy
            ? t("盤點中…", "Scanning…")
            : snapshot
              ? t("重新掃描", "Rescan")
              : t("掃描 App", "Scan apps")}
        </button>
      </header>
      {!snapshot && !busy && !error && (
        <p>
          {t(
            "掃描這台 Mac 的 App，查看容量、最後使用日期及同類替代選項。",
            "Scan this Mac for disk use, last activity and alternatives.",
          )}
        </p>
      )}
      {busy && (
        <p role="status">
          {t(
            "正在讀取本機 App 大小與 Spotlight 紀錄，可能需要數十秒。",
            "Reading local sizes and Spotlight activity. This can take a moment.",
          )}
        </p>
      )}
      {error && (
        <p role="alert">
          {t("無法完成掃描，請稍後重試。", "Scan failed. Try again shortly.")}
        </p>
      )}
      {snapshot && (
        <>
          {snapshot.data.incomplete && (
            <p role="alert">
              {t(
                "部分資料夾無法讀取，清單可能不完整。",
                "Some folders were inaccessible.",
              )}
            </p>
          )}
          <div className="la-tools">
            <input
              type="search"
              aria-label={t("搜尋 App", "Search apps")}
              placeholder={t("搜尋名稱或識別碼", "Search name or ID")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <select
              aria-label={t("功能分類", "Category")}
              value={category}
              onChange={(e) => setCategory(e.target.value)}
            >
              <option value="">{t("所有分類", "All categories")}</option>
              {[...new Set(all.map((a) => a.group))].sort().map((k) => (
                <option key={k} value={k}>
                  {group(k)} · {all.filter((a) => a.group === k).length}
                </option>
              ))}
            </select>
            <select
              aria-label={t("排序", "Sort")}
              value={sort}
              onChange={(e) => setSort(e.target.value)}
            >
              {Object.entries({
                size: t("容量大到小", "Largest first"),
                old: t("最久未使用", "Oldest use"),
                recent: t("最近使用", "Recent use"),
                group: t("依功能分類", "By category"),
                name: t("名稱", "Name"),
              }).map(([v, label]) => (
                <option key={v} value={v}>
                  {label}
                </option>
              ))}
            </select>
          </div>
          <div className="la-filters">
            {filters.map(([key, label, match]) => (
              <button
                key={key}
                aria-pressed={key === scope}
                onClick={() => setScope(key)}
              >
                {label} {list.filter(match).length}
              </button>
            ))}
          </div>
          <div className="la-summary">
            <strong>
              {rows.length} Apps ·{" "}
              {available.length
                ? size(available.reduce((n, a) => n + a.bytes!, 0))
                : "—"}
            </strong>
            <small>
              {t("已知佔用空間", "Known disk usage")} ·{" "}
              {new Date(snapshot.at).toLocaleTimeString()}
            </small>
          </div>
          <p>
            {t(
              "缺少 Spotlight 紀錄不能推斷閒置。解除安裝會將 App 移至垃圾桶，保留個人資料。含系統服務的 App 請用原廠移除工具。",
              "Missing Spotlight records cannot prove disuse. Uninstall moves the app to Trash and keeps personal data. Use the vendor uninstaller for bundled services.",
            )}
          </p>
          <div className="la-results">
            {!rows.length && (
              <p>{t("目前沒有符合條件的 App。", "No matching apps.")}</p>
            )}
            {rows.map((a, i) => (
              <article key={a.key || a.id + "-" + i}>
                <div>
                  <strong>{a.name}</strong>
                  <small>
                    {group(a.group)} · {loc[a.location]}
                    {a.running ? " · " + t("執行中", "Running") : ""}
                    {a.duplicate && " · " + t("相同識別碼", "Duplicate ID")}
                  </small>
                </div>
                <b>{size(a.bytes)}</b>
                <div>
                  {a.days === null
                    ? t("日期未知", "Date unknown")
                    : date(a.last! * 1000)}
                  <small>
                    {t("記錄次數", "Uses")} · {a.uses ?? unknown}
                  </small>
                </div>
                <div>
                  <span
                    className={
                      a.review
                        ? "la-review"
                        : a.running || (a.days !== null && a.days <= 30)
                          ? "la-keep"
                          : ""
                    }
                  >
                    {!actionFor(a)
                      ? t("受保護", "Protected")
                      : a.review
                        ? t("可考慮移除", "Review removal")
                        : a.days === null
                          ? t("資料不足", "Insufficient data")
                          : a.stale
                            ? t("90 天未開啟", "90+ days idle")
                            : a.days <= 30
                              ? t("建議保留", "Keep")
                              : t("持續觀察", "Monitor")}
                  </span>
                  {a.keep ? (
                    <small>
                      {t("優先保留 ", "Recent alternative · ")}
                      {a.keep.name}
                    </small>
                  ) : a.peers.length > 0 ? (
                    <small>
                      {t("同類 ", "Similar · ")}
                      {a.peers.map((p) => p.name).join(", ")}
                    </small>
                  ) : (
                    a.stale && (
                      <small>
                        {a.days} {t("天前", "days ago")}
                      </small>
                    )
                  )}
                </div>
                {actionFor(a) && (
                  <button
                    className={a.running ? "mac-quit" : "mac-trash"}
                    disabled={busy || pending || demo}
                    aria-label={
                      t(
                        a.running ? "結束 " : "解除安裝 ",
                        a.running ? "Quit " : "Uninstall ",
                      ) + a.name
                    }
                    onClick={() => onAction(a)}
                  >
                    {a.running ? t("結束", "Quit") : t("解除安裝", "Uninstall")}
                  </button>
                )}
              </article>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
