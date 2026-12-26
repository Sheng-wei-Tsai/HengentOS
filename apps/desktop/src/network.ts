export type LocalReport = {
  at: number;
  ipv4_route: boolean;
  wifi: {
    band: string;
    security: string | null;
    width: number | null;
    channel: number;
    signal: number | null;
    noise: number | null;
    link_mbps: number | null;
  } | null;
  airdrop: "everyone" | "contacts" | "off" | null;
  firewall: boolean | null;
  listeners: { loopback: number; other: number } | null;
  can_ping: boolean;
};
export type Speed = {
  at: number;
  down: number;
  up: number;
  down_rpm: number | null;
  up_rpm: number | null;
};
export type Latency = { at: number; samples: (number | null)[] };

export function summarize(samples: Latency["samples"]) {
  const replies = samples.filter((n): n is number => n !== null && Number.isFinite(n) && n >= 0);
  if (!replies.length) return null;
  return {
    average: replies.reduce((sum, v) => sum + v, 0) / replies.length,
    max: Math.max(...replies),
    lost: samples.length - replies.length,
  };
}

export function change(value: number, previous: number) {
  if (!(previous > 0)) return "—";
  const pct = Math.round((value / previous - 1) * 100);
  return (pct > 0 ? "+" : "") + pct + "%";
}

export function weakSecurity(security?: string | null) {
  return !!security && ["open", "WEP", "WPA", "WPA/WPA2"].includes(security);
}

// Heuristics for reversible comparisons. A single reading never proves a cause.
export function recommendations(local: LocalReport, speed: Speed | null, latency: Latency | null) {
  const list: ("place" | "width" | "airdrop" | "upload" | "repeat" | "jitter")[] = [];
  const stats = latency && summarize(latency.samples);
  if (stats && (stats.lost > 0 || stats.max > 50)) list.push("jitter");
  if (speed?.up_rpm != null && speed.up_rpm < 600) list.push("upload");
  if (local.wifi?.signal != null && local.wifi.signal < -67) list.push("place");
  if (local.wifi && local.airdrop === "everyone") list.push("airdrop");
  if (local.wifi?.width === 160 && local.wifi.band === "5") list.push("width");
  if (!list.length) list.push("repeat");
  return list;
}

// Deliberately fictional. No private devices, locations, saved measurements or identifiers.
export const EXAMPLE: LocalReport = {
  at: 0,
  ipv4_route: true,
  can_ping: true,
  wifi: { band: "5", security: "WPA3", channel: 44, width: 160, signal: -56, noise: -88, link_mbps: 960 },
  airdrop: "contacts",
  firewall: true,
  listeners: { loopback: 7, other: 2 },
};
export const EXAMPLE_SPEED: Speed = { at: 0, down: 418.6, up: 52.7, down_rpm: 1020, up_rpm: 410 };
export const EXAMPLE_PING: Latency = {
  at: 0,
  samples: [3, 5, 4, 6, 3, 4, 8, 5, 4, 5, 3, 4, 3, 6, 4, 3],
};
