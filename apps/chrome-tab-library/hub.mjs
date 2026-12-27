import { allowed, history, inspect, signature } from './sessions.mjs'
import { category, group, host } from './library.mjs'

function check(value, message = 'changed') {
  if (!value) throw Error(message)
}
async function normal(api) {
  return (await api.windows.getAll({ populate: true })).filter(
    (w) => w.incognito === false && w.type === 'normal' && w.tabs?.length && !w.tabs.some((t) => t.incognito),
  )
}

function describe(t) {
  const site = host(t.url)
  const icon = t.favIconUrl || t.icon
  return {
    ...t,
    category: category(site) || 'Browser',
    icon:
      typeof icon === 'string' &&
      icon.length < 8192 &&
      /^data:image\/(png|jpeg|webp|x-icon);base64,[\w+/=]+$/.test(icon)
        ? icon
        : undefined,
  }
}

// Read only the browser's internal icon cache. Never fetch favIconUrl.
const icons = new Map()
async function localIcons(api, tabs) {
  if (!api.runtime?.getURL('').startsWith('chrome-extension:')) return
  const pending = []
  for (const tab of tabs) {
    if (tab.icon || !host(tab.url)) continue
    if (!icons.has(tab.url) && icons.size < 96) {
      const url = new URL(api.runtime.getURL('_favicon/'))
      url.searchParams.set('pageUrl', tab.url)
      url.searchParams.set('size', '16')
      icons.set(
        tab.url,
        fetch(url, { redirect: 'error', signal: AbortSignal.timeout(1200) })
          .then(async (response) => {
            if (!response.ok || response.headers.get('content-type') !== 'image/png') return
            const bytes = new Uint8Array(await response.arrayBuffer())
            if (bytes.length <= 4096) return 'data:image/png;base64,' + btoa(String.fromCharCode(...bytes))
          })
          .catch(() => undefined),
      )
    }
    if (icons.has(tab.url))
      pending.push(
        icons.get(tab.url).then((icon) => {
          tab.icon = icon
        }),
      )
  }
  await Promise.all(pending)
}

async function records(api) {
  const manual = await history(api)
  const auto = JSON.parse((await api.storage.local.get('snapshotsV1')).snapshotsV1 ?? '[]')
  return [...manual, ...auto].sort((a, b) => b.createdAt - a.createdAt)
}

export async function state(api) {
  const { profileName, autoEnabled, autoError } = await api.storage.local.get([
    'profileName',
    'autoEnabled',
    'autoError',
  ])
  const live = []
  for (const w of await normal(api)) {
    const alias = (await api.storage.session.get('alias:' + w.id))['alias:' + w.id]
    const tabs = w.tabs.map(({ id, title, url, pendingUrl, active, pinned, groupId, favIconUrl }) =>
      describe({ id, title, url: url || pendingUrl || '', active, pinned, groupId, icon: favIconUrl }),
    )
    live.push({
      id: w.id,
      alias,
      focused: w.focused,
      tabs,
      signature: signature(w),
      safe: w.tabs.every((t) => allowed(t.url || t.pendingUrl) && (!t.pendingUrl || allowed(t.pendingUrl))),
    })
  }
  let past = [],
    corrupt = false
  try {
    past = (await records(api)).map((r) => ({
      ...r,
      windows: r.windows.map((w) => ({ ...w, tabs: w.tabs.map(describe) })),
    }))
  } catch {
    corrupt = true
  }
  await localIcons(
    api,
    [...live, ...past.flatMap((r) => r.windows)].flatMap((w) => w.tabs),
  )
  return {
    profileName,
    autoEnabled,
    autoError,
    live,
    past,
    corrupt,
    groups: !!(api.tabs.group && api.tabGroups?.update),
  }
}

async function capture(api, w) {
  const snapshot = await inspect(api, w.id)
  check(snapshot.targets[0].signature === signature(w) && snapshot.windows[0].tabs.length === w.tabs.length)
  snapshot.windows[0].tabs.forEach((t, i) => {
    const icon = describe({ icon: w.tabs[i].favIconUrl }).icon
    if (icon) t.icon = icon
  })
  return snapshot.windows[0]
}

async function verified(api, key, value) {
  try {
    await api.storage.local.set({ [key]: value })
    check(JSON.stringify((await api.storage.local.get(key))[key]) === JSON.stringify(value))
  } catch {
    throw Error('storage')
  }
}

export async function snapshot(api) {
  if (!(await api.storage.local.get('autoEnabled')).autoEnabled) return
  const windows = []
  let skipped = false
  for (const w of await normal(api)) {
    try {
      windows.push(await capture(api, w))
    } catch {
      skipped = true
    }
  }
  if (windows.length) {
    const old = JSON.parse((await api.storage.local.get('snapshotsV1')).snapshotsV1 ?? '[]')
    if (JSON.stringify(old[0]?.windows) !== JSON.stringify(windows)) {
      const record = { id: crypto.randomUUID(), createdAt: Date.now(), auto: true, windows }
      await verified(api, 'snapshotsV1', JSON.stringify([record, ...old.slice(0, 9)]))
    }
  }
  await api.storage.local.set({ autoError: skipped })
}

async function restore(api, a) {
  const record = (await records(api)).find((r) => r.id === a.record)
  const source = record?.windows[a.window]
  check(source && Array.isArray(a.selected))
  const chosen = new Set(a.selected)
  const tabs = source.tabs.filter((_, i) => !chosen.size || chosen.has(i))
  check(tabs.length && (!chosen.size || chosen.size === tabs.length) && tabs.every((t) => allowed(t.url)))
  const w = await api.windows.create({ url: tabs.map((t) => t.url), focused: true, incognito: false })
  try {
    const created = w.tabs?.length ? w.tabs : await api.tabs.query({ windowId: w.id })
    check(created.length === tabs.length && !w.incognito)
    const groups = new Map()
    for (const [i, t] of tabs.entries()) {
      const id = created[i].id
      if (t.pinned) await api.tabs.update(id, { pinned: true })
      if (t.group && !t.pinned && api.tabs.group && api.tabGroups?.update) {
        if (!groups.has(t.group.id)) groups.set(t.group.id, { ...t.group, tabIds: [] })
        groups.get(t.group.id).tabIds.push(id)
      }
    }
    for (const { title, color, tabIds } of groups.values()) {
      const groupId = await api.tabs.group({ createProperties: { windowId: w.id }, tabIds })
      await api.tabGroups.update(groupId, { title, color })
    }
    const active = tabs.findIndex((t) => t.active)
    if (active >= 0) await api.tabs.update(created[active].id, { active: true })
    if (source.alias) await api.storage.session.set({ ['alias:' + w.id]: source.alias })
    return tabs.length
  } catch {
    throw Error('partial')
  }
}

export async function perform(api, a) {
  if (a.op === 'restore') return restore(api, a)
  if (a.op === 'profile') return verified(api, 'profileName', a.name.trim().slice(0, 40))
  if (a.op === 'auto') {
    await verified(api, 'autoEnabled', a.enabled === true)
    return snapshot(api)
  }
  const current = async () => {
    const w = (await normal(api)).find((w) => w.id === a.window)
    check(w && signature(w) === a.signature)
    return w
  }
  const w = await current()
  if (a.op === 'focus') {
    if (a.tab !== undefined) {
      check(w.tabs.some((t) => t.id === a.tab))
      await api.tabs.update(a.tab, { active: true })
    }
    await api.windows.update(w.id, { focused: true })
  } else if (a.op === 'rename') {
    await api.storage.session.set({ ['alias:' + w.id]: a.name.trim().slice(0, 40) })
  } else if (a.op === 'group') {
    const tabs = w.tabs.filter((t) => a.selected.includes(t.id))
    const names = new Map(tabs.map((t) => [host(t.url), category(host(t.url))]))
    const result = await group(api, w.id, tabs, names)
    check(result.grouped === tabs.length && !result.unnamed && tabs.length, 'partial')
  } else if (a.op === 'save') {
    if (a.close === true) check(a.confirmed === true)
    const windows = [await capture(api, w)]
    const record = { id: crypto.randomUUID(), createdAt: Date.now(), windows }
    const raw = JSON.stringify([record, ...(await history(api))])
    await verified(api, 'windowHistoryV1', raw)
    if (a.close === true) {
      await current()
      await api.windows.remove(w.id)
    }
  } else throw Error('unknown')
}
