export const maxBytes = 2 * 1024 * 1024
export const batch = 5

function check(ok, message = '集合格式有誤或超過限制') {
  if (!ok) throw new Error(message)
}

export function host(url) {
  if (typeof url !== 'string' || !/^https?:\/\//i.test(url) || /[\s\\\x00-\x1f\x7f]/.test(url)) return ''
  try {
    const parsed = new URL(url)
    return parsed.username || parsed.password ? '' : parsed.hostname
  } catch {
    return ''
  }
}

const categories = [
  ['開發工具', ['github.com', 'gitlab.com', 'stackoverflow.com', 'developer.mozilla.org', 'npmjs.com', 'crates.io']],
  ['AI 工具', ['chatgpt.com', 'claude.ai', 'gemini.google.com', 'huggingface.co', 'openai.com']],
  ['文件與協作', ['docs.google.com', 'drive.google.com', 'notion.so', 'figma.com', 'slack.com']],
  ['課程與研究', ['arxiv.org', 'scholar.google.com', 'coursera.org', 'udemy.com', 'wikipedia.org']],
  ['影音', ['youtube.com', 'youtu.be', 'netflix.com', 'spotify.com']],
  ['社群', ['reddit.com', 'facebook.com', 'instagram.com', 'threads.net', 'x.com']],
]

export function category(site) {
  return categories.find(([, domains]) =>
    domains.some(domain => site === domain || site.endsWith('.' + domain)))?.[0] ?? site
}

function string(value, limit) {
  check(typeof value === 'string' && value.length <= limit)
  return value
}

function integer(value, min = 0) {
  check(Number.isSafeInteger(value) && value >= min)
  return value
}

export function decode(raw) {
  check(typeof raw === 'string' && raw.length <= maxBytes &&
    new TextEncoder().encode(raw).length <= maxBytes, '檔案或分頁庫超過 2 MiB')
  const data = JSON.parse(raw)
  check(data?.version === 1 && Array.isArray(data.collections) && data.collections.length <= 100)
  let count = 0
  const collections = data.collections.map(c => {
    check(c && string(c.name, 100).trim() && Number.isFinite(Date.parse(string(c.date, 32))))
    check(Array.isArray(c.tabs) && c.tabs.length && (count += c.tabs.length) <= 1000)
    const tabs = c.tabs.map(t => {
      check(t && host(string(t.url, 16384)) && typeof t.pinned === 'boolean')
      return { title: string(t.title, 4096), url: t.url, index: integer(t.index),
        pinned: t.pinned, groupId: integer(t.groupId, -1) }
    })
    return { name: c.name, date: c.date, tabs: tabs.sort((a, b) => a.index - b.index) }
  })
  return { version: 1, collections }
}

export async function read(api) {
  const { library } = await api.storage.local.get('library')
  return library === undefined ? { version: 1, collections: [] } : decode(JSON.stringify(library))
}

// All popup writers share the same extension origin.
export async function append(api, collections) {
  const old = await read(api)
  const library = decode(JSON.stringify({ version: 1, collections: [...collections, ...old.collections] }))
  await api.storage.local.set({ library })
  check(JSON.stringify(await read(api)) === JSON.stringify(library), '寫入後驗證失敗，已停止')
  return library
}

export function eligible(t, windowId) {
  return t && !t.incognito && t.windowId === windowId && !t.pendingUrl && !!host(t.url)
}

async function current(api, preview, windowId) {
  const t = await api.tabs.get(preview.id)
  check(eligible(t, windowId) && t.id === preview.id && t.url === preview.url, '分頁已變更')
  return t
}

export async function save(api, windowId, selected, name, close = false) {
  check(selected.length && name.trim(), '請選取分頁並輸入集合名稱')
  const tabs = []
  for (const preview of selected) {
    check(eligible(preview, windowId), '無法儲存此分頁')
    const { title, url, index, pinned, groupId } = await current(api, preview, windowId)
    tabs.push({ title: title ?? '', url, index, pinned, groupId })
  }
  await append(api, [{ name: name.trim(), date: new Date().toISOString(), tabs }])
  let closed = 0
  if (close) {
    for (const preview of selected) {
      try {
        const t = await current(api, preview, windowId)
        if ([preview, t].some(x => x.active || x.pinned || x.audible || x.autoDiscardable !== true)) continue
        await api.tabs.remove(t.id)
        closed++
      } catch { /* A moved or vanished tab must not interrupt the rest. */ }
    }
  }
  return closed
}

export async function group(api, windowId, selected, names) {
  const buckets = new Map()
  for (const t of selected) {
    if (!eligible(t, windowId) || t.pinned || t.groupId !== -1) continue
    const title = names.get(host(t.url))?.trim()
    if (!title) continue
    if (!buckets.has(title)) buckets.set(title, [])
    buckets.get(title).push(t)
  }
  let grouped = 0, unnamed = 0
  for (const [title, previews] of buckets) {
    let groupId
    for (const preview of previews) {
      try {
        const t = await current(api, preview, windowId)
        if (t.pinned || t.groupId !== -1) continue
        const target = groupId === undefined ? { createProperties: { windowId } } : { groupId }
        groupId = await api.tabs.group({ tabIds: [t.id], ...target })
        grouped++
      } catch { /* Skip stale previews and failed group changes. */ }
    }
    if (groupId !== undefined) {
      try { await api.tabGroups.update(groupId, { title }) } catch { unnamed++ }
    }
  }
  return { grouped, unnamed }
}

export async function restore(api, windowId, selected) {
  check(selected.length && selected.length <= batch, '每次請選 1 至 5 頁')
  const open = await api.tabs.query({})
  check(open.some(t => t.windowId === windowId && !t.incognito), '目標視窗已關閉，請重新整理')
  const seen = new Set(open.filter(t => !t.incognito).flatMap(t => [t.url, t.pendingUrl]))
  const result = { opened: 0, duplicate: 0, failed: 0 }
  for (const { url } of selected) {
    if (!host(url)) result.failed++
    else if (seen.has(url)) result.duplicate++
    else {
      try {
        await api.tabs.create({ windowId, url, active: false })
        seen.add(url)
        result.opened++
      } catch { result.failed++ }
    }
  }
  return result
}

export function label(parent, value) {
  const span = parent.ownerDocument.createElement('span')
  span.textContent = value
  parent.append(span)
  return span
}

// Separate from group names so saved rules stay compatible.
export function purpose(url) {
  const site = host(url)
  const matches = domains => domains.some(d => site === d || site.endsWith('.' + d))
  if (matches(['youtube.com', 'youtu.be'])) return 'YouTube'
  if (matches(['mail.google.com', 'gmail.com', 'outlook.live.com', 'outlook.office.com', 'mail.yahoo.com', 'mail.proton.me'])) return 'Email'
  if (category(site) === '課程與研究' || matches(['edx.org', 'khanacademy.org', 'open.edu'])) return '學習'
  if (category(site) === '開發工具' || matches(['localhost', '127.0.0.1', 'vercel.com'])) return '開發'
  return '其他'
}

export function breakdown(tabs) {
  const counts = new Map()
  for (const t of tabs) {
    const key = purpose(t.url || t.pendingUrl)
    counts.set(key, (counts.get(key) || 0) + 1)
  }
  const parts = [...counts].sort((a,b) => b[1]-a[1])
  const [name, count] = parts[0] || []
  return { parts, main: !count ? '空白' : count > tabs.length / 2 ? name : '混合' }
}
