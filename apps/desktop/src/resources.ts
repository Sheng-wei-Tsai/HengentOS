export type SampleProcess = {
  pid: number;
  started: string;
  work: string;
  project: string | null;
  name: string;
  cpu: number;
  memory: number;
  gpu_ms: number | null;
  energy_mw: number | null;
  can_stop: boolean;
};

export type Snapshot = {
  cores: number;
  cpu: number | null;
  gpu: number | null;
  memory_total: number;
  memory_used: number;
  seconds: number;
  processes: SampleProcess[];
};

export const metrics = ["energy_mw", "cpu", "gpu_ms", "memory"] as const;
export type Metric = typeof metrics[number];
export const colors = ["#85a5ff", "#51d5ac", "#f9ba77", "#b99af9", "#f185a4", "#626c7e"];

export function amount(p: SampleProcess, metric: Metric) {
  const n = p[metric];
  return n && Number.isFinite(n) && n > 0 ? n : 0;
}

export function formatValue(n: number | null, metric: Metric, cores: number) {
  if (n == null || !Number.isFinite(n)) return "—";
  const rounded = (v: number) => v > 0 && v < 0.05 ? "<0.1" : v.toFixed(1);
  switch (metric) {
    case "cpu": return rounded(n / Math.max(1, cores)) + "%";
    case "memory": return n >= 1024 ** 3 ? rounded(n / 1024 ** 3) + " GB" : rounded(n / 1024 ** 2) + " MB";
    case "energy_mw": return n >= 1000 ? rounded(n / 1000) + " W" : rounded(n) + " mW";
    case "gpu_ms": return rounded(n) + " ms";
  }
}

// The denominator is observable work, never a claim that every Mac counter is readable.
export type Grouping = "project" | "work";
function groupKey(p: SampleProcess, by: Grouping) {
  return by === "project" ? p.project ?? "" : p.work;
}

export function distribution(rows: SampleProcess[], metric: Metric, by: Grouping = "project") {
  const groups = new Map<string, number>();
  let measured = 0;
  for (const p of rows) {
    if (p[metric] != null && Number.isFinite(p[metric])) measured++;
    const v = amount(p, metric);
    const key = groupKey(p, by);
    if (v) groups.set(key, (groups.get(key) ?? 0) + v);
  }
  // Keep unattributed usage visible without displacing a named project.
  const unknown = groups.get("") ?? 0;
  groups.delete("");
  const ranked = [...groups].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  const total = ranked.reduce((sum, [, n]) => sum + n, unknown);
  const first = ranked.slice(0, 5);
  const items: { work: string | null; value: number }[] = first.map(([work, value]) => ({ work, value }));
  if (ranked.length > 5) {
    items.push({ work: null, value: ranked.slice(5).reduce((sum, [, v]) => sum + v, 0) });
  }
  if (unknown) items.push({ work: "", value: unknown });
  return {
    total, measured, first: new Set([...first.map(([work]) => work), ""]),
    slices: items.map((item, index) => ({ ...item, share: item.value / total, color: item.work === "" ? "#525c6b" : item.work === null ? "#7acbd8" : colors[index] })),
  };
}

export type Filter = { work: string } | { others: string[] } | null;
export function processList(rows: SampleProcess[], metric: Metric, filter: Filter, query: string, by: Grouping = "project") {
  const q = query.trim().toLowerCase();
  return rows.filter(p => {
    const key = groupKey(p, by);
    if (filter && ("work" in filter ? filter.work !== key : filter.others.includes(key))) return false;
    return !q || [p.work, p.name, String(p.pid)].some(v => v.toLowerCase().includes(q));
  }).sort((a, b) => amount(b, metric) - amount(a, metric) || a.pid - b.pid);
}

// Fixed examples only. No native data goes into the web export.
export const demoSnapshot: Snapshot = {
  cores: 12, cpu: 62.4, gpu: 37, memory_used: 21.6 * 1024 ** 3, memory_total: 32 * 1024 ** 3, seconds: 3,
  processes: [
    ["Atlas / web-tests", "Chrome for Testing", 279, 391, 3340, 3800],
    ["Atlas / api-tests", "node", 58, null, 820, 930],
    ["Canvas-Web / preview", "Chrome for Testing", 154, 478, 2270, 4490],
    ["Motion-App / iOS", "Simulator", 114, 122, 1540, 5650],
    ["WindowServer", "WindowServer", 52, 94, 770, 640],
    ["Code", "Code Helper", 44, 16, 520, 1700],
    ["Finder", "Finder", 12, 6, 280, 590],
    ["Browser", "Browser", 35.8, 3, 460, 2900],
  ].map(([work, name, cpu, gpu_ms, energy_mw, mb], i) => ({
    project: i < 4 ? String(work).split(" / ")[0] : null,
    work: String(work), name: String(name), cpu: Number(cpu), gpu_ms: gpu_ms === null ? null : Number(gpu_ms),
    energy_mw: Number(energy_mw), memory: Number(mb) * 1024 ** 2, pid: 2530 + i, started: "demo", can_stop: false,
  })),
};
