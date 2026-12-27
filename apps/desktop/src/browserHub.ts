export type Tab = {
  id?: number;
  title: string;
  url: string;
  destination?: string;
  active: boolean;
  pinned: boolean;
  category: string;
  icon?: string;
  group?: { title: string };
  groupId?: number;
};
export type Win = {
  alias?: string;
  tabs: Tab[];
  id?: number;
  signature?: string;
  safe?: boolean;
  focused?: boolean;
};
export type Past = {
  id: string;
  createdAt: number;
  auto?: boolean;
  windows: Win[];
};
export type Profile = {
  id: string;
  online: boolean;
  data: {
    profileName?: string;
    live: Win[];
    past: Past[];
    corrupt?: boolean;
    autoEnabled?: boolean;
    autoError?: boolean;
    groups: boolean;
  };
};
export function label(p: Profile) {
  const [browser, id] = p.id.split("/");
  return [browser, p.data.profileName, id.slice(0, 6)]
    .filter(Boolean)
    .join(" · ");
}
export function matches(w: Win, query: string) {
  const q = query.trim().toLowerCase();
  return (
    !q ||
    [
      w.alias,
      ...w.tabs.flatMap((t) => [t.title, t.url, t.destination, t.category]),
    ].some((value) => value?.toLowerCase().includes(q))
  );
}
export function timeline(profiles: Profile[], query: string) {
  return profiles
    .flatMap((p) =>
      p.data.past.flatMap((record) =>
        record.windows.map((w, index) => ({ p, record, w, index })),
      ),
    )
    .filter(
      ({ p, w }) =>
        matches(w, query) ||
        label(p).toLowerCase().includes(query.trim().toLowerCase()),
    )
    .sort((a, b) => b.record.createdAt - a.record.createdAt);
}
