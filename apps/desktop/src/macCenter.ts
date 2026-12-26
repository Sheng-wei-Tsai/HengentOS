import type { AppEntry } from "./localApps";

export type Service = {
  label: string;
  mode: "login" | "scheduled" | "keep-alive" | "on-demand";
  state: "running" | "idle" | "unknown";
  user: boolean;
  enabled: boolean | null;
};
export type ProcessGroup = {
  name: string;
  count: number;
  rss: number;
  cpu: number;
  observations?: number;
  peak?: number;
};
export type MacSnapshot = {
  time: string | null;
  samples: number;
  processes: ProcessGroup[];
  startup: Service[];
};

export function actionFor(app: AppEntry): "quit" | "trash" | null {
  if (!app.key || app.location === "system") return null;
  if (app.running) return app.canQuit ? "quit" : null;
  return !app.protected && app.canTrash ? "trash" : null;
}

// A process group can include multiple copies. Never guess which bundle to quit.
export function quitTarget(apps: AppEntry[], name: string) {
  const matches = apps.filter((a) => a.name === name);
  return matches.length === 1 && actionFor(matches[0]) === "quit"
    ? matches[0]
    : null;
}

export function sampleMac(): MacSnapshot {
  return {
    samples: 24,
    time: new Date().toISOString(),
    processes: [
      { name: "Atlas Browser", count: 14, rss: 1340, cpu: 21.4, observations: 19, peak: 1824 },
      { name: "node", count: 5, rss: 891, cpu: 42.2 },
      { name: "WindowServer", count: 1, rss: 408, cpu: 15.3 },
      { name: "Dock", count: 1, rss: 127, cpu: 0.2 },
      { name: "Finder", count: 1, rss: 76, cpu: 1.1 },
    ],
    startup: [
      {
        label: "local.mac-review.snapshot",
        mode: "scheduled",
        state: "idle",
        user: true,
        enabled: true,
      },
      {
        label: "demo.clipboard",
        mode: "login",
        state: "running",
        user: true,
        enabled: true,
      },
      {
        label: "demo.launcher",
        mode: "login",
        state: "idle",
        user: true,
        enabled: false,
      },
      {
        label: "demo.backup",
        mode: "keep-alive",
        state: "running",
        user: false,
        enabled: null,
      },
      {
        label: "demo.print.service",
        mode: "on-demand",
        state: "idle",
        user: false,
        enabled: null,
      },
    ],
  };
}
