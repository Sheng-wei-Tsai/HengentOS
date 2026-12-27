const chrome = globalThis.browser || globalThis.chrome
import { breakdown, category, append, decode, eligible, group, host, label, maxBytes, read, restore, save } from './library.mjs'

const el = id => document.getElementById(id)
const controls = document.querySelector('#manual')
const status = message => { el('status').textContent = message }
const target = () => Number(el('windows').value)
const locked = fn => navigator.locks.request('library', fn)
let live = [], collections = []
const chosen = new Set(), saved = new Set(), names = new Map()

async function run(fn) {
  if (controls.disabled) return
  el('archive').disabled = controls.disabled = true
  status('')
  try { await fn() }
  catch (error) { status('操作中止，請重新整理。' + error.message) }
  finally { el('archive').disabled = controls.disabled = false }
}
function on(id, fn, event = 'click') {
  el(id).addEventListener(event, () => run(fn))
}

function row(container, tab, selection, update) {
  const item = document.createElement('label')
  const box = document.createElement('input')
  box.type = 'checkbox'
  box.checked = selection.has(tab)
  box.onchange = () => {
    if (box.checked) selection.add(tab)
    else selection.delete(tab)
    update?.()
  }
  item.append(box)
  const flags = (tab.pinned ? '【釘選】' : '') + (tab.groupId >= 0 ? '【群組 ' + tab.groupId + '】' : '')
  label(item, flags + tab.title + '\n' + tab.url)
  container.append(item)
}

function preview() {
  el('count').textContent = '已選 ' + chosen.size + ' 頁'
  el('rules').replaceChildren()
  const counts = new Map()
  for (const t of chosen) {
    if (t.pinned || t.groupId !== -1) continue
    const key = host(t.url)
    counts.set(key, (counts.get(key) || 0) + 1)
  }
  for (const [key, count] of counts) {
    const item = document.createElement('label')
    label(item, key + ' × ' + count)
    const input = document.createElement('input')
    if (!names.has(key)) names.set(key, el('mode').value === 'smart' ? category(key) : key)
    input.value = names.get(key)
    input.oninput = () => names.set(key, input.value)
    item.append(input)
    el('rules').append(item)
  }
}

function results() {
  const query = el('search').value.toLowerCase()
  return live.filter(t => (t.title + ' ' + t.url).toLowerCase().includes(query))
}
function render() {
  el('live').replaceChildren()
  const matches = results()
  for (const t of matches) row(el('live'), t, chosen, preview)
  if (!matches.length) label(el('live'), live.length ? '沒有符合的分頁，請試試其他關鍵字。' : '此視窗沒有可選取的網頁。')
  const skipped = snapshot.find(w => w.id === target())?.tabs.length - live.length
  if (skipped) label(el('live'), skipped + ' 頁為內建頁面、載入中或不支援手動選取。')
  preview()
}
async function loadTabs() {
  chosen.clear()
  names.clear()
  live = []
  render()
  el('editor').hidden = true
  const id = target()
  const tabs = visibleTabs(await chrome.tabs.query({ windowId: id }))
  snapshot.find(w => w.id === id).tabs = tabs
  overview(id)
  live = tabs.filter(t => eligible(t, id))
  render()
}
function showSaved() {
  saved.clear()
  el('saved').replaceChildren()
  for (const t of collections[el('collections').value]?.tabs ?? []) row(el('saved'), t, saved)
}
async function loadLibrary() {
  collections = (await read(chrome)).collections
  el('collections').replaceChildren()
  collections.forEach((c, i) => el('collections').add(new Option(
    c.name + ' · ' + c.tabs.length + ' 頁 · ' + new Date(c.date).toLocaleString('zh-TW'), i)))
  if (!collections.length) el('collections').add(new Option('尚無收藏'))
  showSaved()
}
const colors = { '開發':'#19756b', '學習':'#6263c6', YouTube:'#d55a49', Email:'#3082ba', '其他':'#8997a6' }
let snapshot = []
function element(tag, text = '') {
  const item = document.createElement(tag)
  item.textContent = text
  return item
}
function visibleTabs(tabs) {
  return tabs.filter(t => !(t.url || t.pendingUrl || '').startsWith(chrome.runtime.getURL('index.html')))
}
function overview(selected) {
  const list = el('overview')
  list.replaceChildren()
  el('windows').replaceChildren()
  let total = 0
  snapshot.forEach(({id, alias, focused, tabs}, i) => {
    const title = alias || '視窗 ' + (i + 1)
    const {parts, main} = breakdown(tabs)
    total += tabs.length
    el('windows').add(new Option(title + ' · ' + tabs.length + ' 頁 · ' + main, id, false, id === selected))
    const card = element('button')
    card.setAttribute('aria-pressed', String(id === selected))
    const heading = element('div')
    heading.append(element('b', title), element('small', tabs.length + ' 頁'))
    const bar = element('div'), legend = element('div')
    bar.className = 'bar'
    legend.className = 'legend'
    for (const [key, count] of parts) {
      const segment = element('i'), dot = element('i')
      segment.style.flex = count
      dot.style.background = segment.style.background = colors[key]
      bar.append(segment)
      const entry = element('small')
      entry.append(dot, key + ' ' + Math.round(count * 100 / tabs.length) + '%')
      entry.title = count + ' 頁'
      legend.append(entry)
    }
    card.append(heading, element('strong', main), focused ? ' · 目前使用' : '', bar, legend)
    card.onclick = () => run(async () => {
      el('windows').value = id
      await switchWindow()
      if (matchMedia('(max-width: 759px)').matches) el('windows').scrollIntoView({block:'start'})
    })
    list.append(card)
  })
  el('stats').textContent = snapshot.length + ' 個視窗 · ' + total + ' 個分頁'
}
async function switchWindow() {
  el('search').value = ''
  await loadTabs()
}
export async function refresh() {
  const previous = target()
  const windows = (await chrome.windows.getAll({ windowTypes: ['normal'], populate: true })).filter(w => !w.incognito)
  if (!windows.length) throw Error('找不到一般視窗')
  const aliases = await chrome.storage.session.get(windows.map(w => 'alias:' + w.id))
  snapshot = windows.map(w => ({id:w.id, focused:w === windows.find(item => item.focused), tabs:visibleTabs(w.tabs ?? []), alias:aliases['alias:' + w.id]}))
  const selected = windows.find(w => w.id === previous) || windows.find(w => w.focused) || windows[0]
  overview(selected.id)
  await loadTabs()
  await loadLibrary()
}
on('rename', () => {
  el('editor').hidden = false
  el('alias').value = snapshot.find(w => w.id === target()).alias || ''
})
el('rename').addEventListener('click', () => setTimeout(() => el('alias').focus()))
el('cancel').onclick = () => { el('editor').hidden = true }
el('editor').onsubmit = event => {
  event.preventDefault()
  run(async () => {
    const id = target(), alias = el('alias').value.trim()
    await chrome.storage.session.set({['alias:' + id]:alias})
    snapshot.find(w => w.id === id).alias = alias
    overview(id)
    el('editor').hidden = true
  })
}
for (const id of ['current','past']) {
  on(id, async () => {
    const past = id === 'past'
    el('manual').hidden = past
    el('sessions').hidden = !past
    el('current').setAttribute('aria-pressed', String(!past))
    el('past').setAttribute('aria-pressed', String(past))
    if (!past) await refresh()
  })
}
if (globalThis.location?.hash === '#smart') {
  el('mode').value = 'smart'
  el('preview').open = true
}
on('mode', () => {
  names.clear()
  el('preview').open = true
  preview()
}, 'change')
on('refresh', refresh)
on('windows', switchWindow, 'change')
on('collections', showSaved, 'change')
el('search').oninput = () => { chosen.clear(); render() }
on('all', () => { results().forEach(t => chosen.add(t)); render() })
on('none', () => { chosen.clear(); render() })
on('group', async () => {
  const { grouped, unnamed } = await group(chrome, target(), [...chosen], names)
  status('已分組 ' + grouped + ' 頁，略過 ' + (chosen.size - grouped) + ' 頁，命名失敗 ' + unnamed + ' 組')
  await loadTabs()
})
async function collect(close) {
  const tabs = [...chosen]
  const name = el('name').value.trim()
  if (!name || !tabs.length) throw Error('請輸入名稱並勾選分頁')
  if (close && !confirm('儲存所選 ' + tabs.length + ' 頁並關閉其中可關閉的分頁？表單及登入狀態不會儲存，無法偵測所有未送出的內容。將略過作用中、釘選、播放聲音及禁止自動捨棄的分頁。')) return
  const closed = await locked(() => save(chrome, target(), tabs, name, close))
  status('已儲存 ' + tabs.length + ' 頁，已關閉 ' + closed + ' 頁')
  el('name').value = ''
  await loadLibrary()
  await loadTabs()
}
on('save', () => collect(false))
on('close', () => collect(true))
on('restore', async () => {
  const selected = [...saved].sort((a, b) => a.index - b.index)
  const r = await restore(chrome, target(), selected)
  status('已開啟 ' + r.opened + ' 頁，重複 ' + r.duplicate + ' 頁，失敗 ' + r.failed + ' 頁')
  showSaved()
  await loadTabs()
})
on('export', async () => {
  const data = await read(chrome)
  const link = document.createElement('a')
  link.href = URL.createObjectURL(new Blob([JSON.stringify(data)], { type: 'application/json' }))
  link.download = 'hengentos-tabs.json'
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
})
el('import').onclick = () => el('file').click()
on('file', async () => {
  const file = el('file').files[0]
  el('file').value = ''
  if (!file) return
  if (file.size > maxBytes) throw Error('超過 2 MiB')
  const { collections } = decode(await file.text())
  await locked(() => append(chrome, collections))
  await loadLibrary()
  status('已匯入 ' + collections.length + ' 個集合，未開啟分頁')
}, 'change')
run(refresh)
