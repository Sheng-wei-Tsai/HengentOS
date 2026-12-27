import { host } from './library.mjs'

const key = 'windowHistoryV1'
export const allowed = url => host(url) || /^(about:(?:blank|newtab|home)|chrome:\/\/(newtab|history|downloads|extensions|bookmarks|settings)\/)$/.test(url)
function ensure(ok, reason) {
  if (!ok) throw Error(reason)
}

export async function history(api) {
  const value = (await api.storage.local.get(key))[key]
  if (value === undefined) return []
  const records = JSON.parse(value)
  ensure(Array.isArray(records) && records.every(r =>
    r.id && Number.isFinite(r.createdAt) && r.windows.length &&
    r.windows.every(w => w.tabs.length && w.tabs.every(t => typeof t.url === 'string' && allowed(t.url) &&
      (t.destination === undefined || (typeof t.destination === 'string' && allowed(t.destination)))))),
    '歷史格式異常，已保留原資料')
  return records
}

async function normal(api) {
  return (await api.windows.getAll({populate: true}))
    .filter(w => !w.incognito && (!w.type || w.type === 'normal'))
}

// Chrome window IDs alone cannot detect navigation or tabs moved after confirmation.
export function signature(w) {
  return JSON.stringify([w.id, w.tabs.map(t => [t.id, t.url, t.pendingUrl, t.pinned, t.active, t.groupId])])
}

export async function inspect(api, only) {
  const all = (await normal(api)).filter(w => only === undefined || w.id === only)
  const own = api.runtime?.getURL('index.html')
  const windows = []
  let count = 0, pending = 0, separate = 0
  for (const w of all) {
    ensure(w.tabs?.length, '讀不到完整分頁，未關閉任何視窗')
    const tabs = []
    for (const t of w.tabs) {
      const location = '視窗 ' + (all.indexOf(w) + 1) + ' 第 ' + (t.index + 1) + ' 頁'
      ensure(!t.incognito, location + ' 是無痕分頁，已停止')
      // A discarded tab or a first navigation can have only a pending URL.
      // Keep both sides of a transition without auto-opening the second URL.
      const addresses = [...new Set([t.url, t.pendingUrl].filter(Boolean))]
      ensure(addresses.length, location + ' 讀不到網址，請先開啟該頁')
      const pages = addresses.filter(u => !own || u.split('#')[0] !== own)
      if (!pages.length) continue
      ensure(pages.every(allowed), location + ' 有無法保存的頁面，未關閉任何視窗')
      const [url, destination] = pages
      if (t.pendingUrl) pending++
      if (destination) separate++
      tabs.push({title: t.url === url && t.title || url, url, index: t.index,
        ...(destination && {destination}),
        pinned: !!t.pinned, active: !!t.active})
    }
    if (tabs.length) {
      const alias = (await api.storage?.session?.get('alias:' + w.id))?.['alias:' + w.id]
      for (const t of tabs) {
        const source = w.tabs.find(x => x.index === t.index)
        if (source.groupId >= 0 && api.tabGroups?.get) {
          const {title,color} = await api.tabGroups.get(source.groupId)
          t.group = {id:source.groupId,title,color}
        }
      }
      windows.push({tabs, ...(alias && {alias})})
    }
    count += tabs.length
  }
  ensure(count, '沒有可收納的分頁')
  return {windows, count, pending, separate, targets: all.map(w => ({id: w.id, signature: signature(w)}))}
}

export async function archive(api, expected, lastId) {
  const {windows, targets} = await inspect(api)
  ensure(!expected || JSON.stringify(targets) === JSON.stringify(expected), '視窗已變動，請重新確認')
  const records = await history(api)
  records.unshift({id: crypto.randomUUID(), createdAt: Date.now(), windows})
  const raw = JSON.stringify(records)
  await api.storage.local.set({[key]: raw})
  ensure(JSON.stringify(await history(api)) === raw, '儲存驗證失敗，未關閉任何視窗')
  let closed = 0
  // Close the initiating window last so the user can see any interruption.
  targets.sort((a, b) => Number(a.id === lastId) - Number(b.id === lastId))
  for (const target of targets) {
    const current = (await normal(api)).find(w => w.id === target.id)
    if (!current || signature(current) !== target.signature) break
    try {
      await api.windows.remove(target.id)
      closed++
    } catch { break }
  }
  return {closed}
}

export async function reopen(api, id, win, tab, alternate = false) {
  const record = (await history(api)).find(r => r.id === id)
  ensure(record, '找不到這次收納')
  if (tab !== undefined) {
    const entry = record.windows[win].tabs[tab]
    const url = alternate ? entry.destination : entry.url
    ensure(url && allowed(url), '找不到可開啟的網址')
    await api.tabs.create({url, active: false})
    return 1
  }
  let opened = 0
  for (const {tabs} of win === undefined ? record.windows : [record.windows[win]]) {
    const w = await api.windows.create({url: tabs.map(t => t.url), focused: false})
    const created = w.tabs || await api.tabs.query({windowId: w.id})
    ensure(created.length === tabs.length, '部分頁面未開啟，原紀錄已保留')
    for (const [i, t] of tabs.entries()) {
      if (t.pinned || t.active) await api.tabs.update(created[i].id,
        {...(t.pinned && {pinned: true}), ...(t.active && {active: true})})
    }
    opened += tabs.length
  }
  return opened
}
