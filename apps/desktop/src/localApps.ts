export type AppEntry = {
  name: string;
  id: string;
  category: string;
  location: "shared" | "user" | "system";
  bytes: number | null;
  last: number | null;
  uses: number | null;
  running: boolean;
  protected: boolean;
  key: string;
  canQuit: boolean;
  canTrash: boolean;
};
export type Inventory = { apps: AppEntry[]; incomplete: boolean };
export const categories = {
  browser: ["瀏覽器", "Browsers"],
  player: ["影音播放", "Media players"],
  archive: ["壓縮工具", "Archivers"],
  notes: ["筆記", "Notes"],
  ai: ["AI 助理", "AI assistants"],
  dev: ["開發工具", "Development"],
  security: ["安全與連線", "Security & VPN"],
  storage: ["同步與備份", "Sync & backup"],
  chat: ["通訊與會議", "Communication"],
  creative: ["設計與影音", "Creative"],
  office: ["文書與效率", "Productivity"],
  games: ["遊戲", "Games"],
  utility: ["系統工具", "Utilities"],
  other: ["其他", "Other"],
};
type Category = keyof typeof categories;
// Only exact bundle IDs in narrow, comparable groups can trigger removal review.
const equivalents: Partial<Record<Category, string[]>> = {
  browser: [
    "com.google.chrome",
    "com.apple.safari",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "app.zen-browser.zen",
    "com.openai.atlas",
    "com.microsoft.edgemac",
    "com.brave.browser",
    "company.thebrowser.browser",
    "com.operasoftware.opera",
  ],
  player: [
    "org.videolan.vlc",
    "com.colliderli.iina",
    "com.apple.quicktimeplayerx",
    "io.mpv",
  ],
  archive: [
    "com.aone.keka",
    "cx.c3.theunarchiver",
    "com.macpaw.site.theunarchiver",
  ],
  notes: [
    "md.obsidian",
    "notion.id",
    "com.apple.notes",
    "com.microsoft.onenote.mac",
    "com.acreom.acreom-desktop",
    "com.evernote.evernote",
  ],
  ai: [
    "com.openai.chat",
    "com.anthropic.claudefordesktop",
    "com.google.gemini",
  ],
};
const rules: [Category, RegExp][] = [
  [
    "security",
    /vpn|password|keychain|antivirus|tailscale|security|firewall|authenticator|bitwarden|little snitch/,
  ],
  ["utility", /aiquotahub|codexbar/],
  ["notes", /onenote|acreom/],
  ["storage", /drive|dropbox|cloud|sync|backup|time machine/],
  [
    "dev",
    /developer|gitkraken|sourcetree|cmux|webstorm|eclipse|xcode|terminal|iterm|docker|visual studio|jetbrains|cursor|codex|orca|github|ollama|python|android studio|postman|antigravity|hengentos|homebrew|simulator|database|swift|sublime|warp|ghostty/,
  ],
  ["browser", /browser|chromium|firefox|safari/],
  ["ai", /chatgpt|claude|copilot|perplexity/],
  [
    "chat",
    /social-networking|messag|facetime|mail|zoom|slack|discord|telegram|wechat|whatsapp|teams|signal/,
  ],
  [
    "creative",
    /photo|video|music|design|graphics|adobe|figma|audio|sketch|canva|garageband|blender|capcut/,
  ],
  [
    "office",
    /business|productivity|office|calendar|word|excel|powerpoint|pages|numbers|keynote|reminders|pdf/,
  ],
  ["games", /games|steam/],
  ["utility", /utilities|monitor|settings|helper|installer|manager/],
];
export function classify(a: AppEntry): Category {
  const group = (Object.keys(equivalents) as Category[]).find((k) =>
    equivalents[k]?.includes(a.id.toLowerCase()),
  );
  return (
    group ??
    rules.find(([, re]) =>
      re.test((a.name + " " + a.category).toLowerCase()),
    )?.[0] ??
    "other"
  );
}
export function analyze(apps: AppEntry[], now: number) {
  const copies = new Map<string, number>();
  for (const { id } of apps) {
    const key = id.toLowerCase();
    if (key) copies.set(key, (copies.get(key) ?? 0) + 1);
  }
  const base = apps.map((a) => {
    const duplicate = (copies.get(a.id.toLowerCase()) ?? 0) > 1;
    const group = classify(a);
    const days =
      a.last !== null && a.last > 0 && a.last <= now
        ? Math.floor((now - a.last) / 86400)
        : null;
    const comparable =
      equivalents[group]?.includes(a.id.toLowerCase()) ?? false;
    const locked =
      duplicate ||
      a.protected ||
      a.location === "system" ||
      a.running ||
      ["dev", "security", "storage", "utility"].includes(group);
    return { ...a, group, days, comparable, locked, duplicate };
  });
  return base.map((a) => {
    const peers = a.comparable
      ? base.filter(
          (b) =>
            b.comparable &&
            a.group === b.group &&
            b.id.toLowerCase() !== a.id.toLowerCase(),
        )
      : [];
    const keep = peers
      .filter((b) => b.running || (b.days !== null && b.days <= 30))
      .sort(
        (x, y) =>
          Number(y.running) - Number(x.running) ||
          (y.last ?? 0) - (x.last ?? 0),
      )[0];
    const stale = !a.running && a.days !== null && a.days >= 90;
    const review =
      stale && !a.locked && !!keep && ["player", "archive"].includes(a.group);
    return { ...a, peers, keep, stale, review };
  });
}
export function example(now: number): Inventory {
  const make = (
    name: string,
    id: string,
    mb: number,
    days: number | null,
    uses: number | null,
    location: AppEntry["location"] = "shared",
  ): AppEntry => ({
    name,
    id,
    location,
    bytes: mb * 1048576,
    last: days === null ? null : now - days * 86400,
    uses,
    category: "",
    key: id,
    canQuit: days === 1,
    canTrash: days !== 1 && location !== "system",
    running: days === 1,
    protected: location === "system",
  });
  return {
    incomplete: false,
    apps: [
      make("Studio Design", "demo.design", 2310, 3, 47),
      make("Atlas Browser", "com.google.chrome", 980, 1, 128),
      make("North Browser", "org.mozilla.firefox", 820, 124, 4, "user"),
      make("Reel Player", "org.videolan.vlc", 510, 153, 2),
      make("Lumen Player", "com.colliderli.iina", 268, 2, 36),
      make("Field Notes", "md.obsidian", 156, null, null, "user"),
      make("Orbit Terminal", "demo.terminal", 92, 193, 7),
      make("System Monitor", "demo.monitor", 25, null, null, "system"),
    ],
  };
}
