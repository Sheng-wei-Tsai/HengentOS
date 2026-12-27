const chrome = globalThis.browser || globalThis.chrome
import { refresh } from "./popup.mjs"
import { history, inspect } from './sessions.mjs'
import { category, host } from './library.mjs'

const byId = id => document.getElementById(id)
const panel = byId('sessions')
const status = text => { byId('status').textContent = text }
let records = []

function node(tag, text) {
  const item = document.createElement(tag)
  if (text) item.textContent = text
  return item
}

async function perform(task) {
  if (panel.disabled || byId('manual').disabled) return
  byId('archive').disabled = panel.disabled = byId('manual').disabled = true
  try {
    status('')
    await task()
  } catch (error) {
    status('操作中止。' + error.message)
  } finally {
    byId('archive').disabled = panel.disabled = byId('manual').disabled = false
  }
}

async function send(message) {
  const reply = await chrome.runtime.sendMessage(message)
  if (reply.error) throw Error(reply.error)
  return reply.result
}

byId('archive').onclick = () => perform(async () => {
  const {targets, count, pending, separate} = await inspect(chrome)
  const lastId = (await chrome.windows.getCurrent()).id
  const note = pending ? '\n有 ' + pending + ' 頁仍在載入，將保存可用網址。' +
    (separate ? '其中 ' + separate + ' 頁另存新網址，整窗還原會開啟原頁，可從歷史另開新網址。' : '') : ''
  if (!confirm('儲存 ' + count + ' 頁並關閉全部 ' + targets.length +
    ' 個一般視窗？包含作用中、釘選、播放中的分頁及分頁庫本身。' + note + '\n\n完整網址會保存在本機。無法保存未送出的表單、登入狀態或播放進度。請先儲存工作。')) return
  status('正在儲存並驗證…')
  const total = targets.length
  const {closed} = await send({action: 'archive', targets, lastId})
  status('已收納，關閉 ' + closed + ' / ' + total + ' 個視窗。' +
    (closed < total ? '視窗有變動或關閉被取消，已停止。' : ''))
  await load()
})

function restoreButton(label, id, win, tab, alternate = false) {
  const button = node('button', label)
  button.onclick = () => perform(async () => {
    status('正在還原…')
    const opened = await send({action: 'reopen', id, win, tab, alternate})
    await refresh()
    status('已開啟 ' + opened + ' 頁，原收納紀錄已保留。')
  })
  return button
}

function render() {
  const list = byId('records')
  const query = byId('lookup').value.trim().toLowerCase()
  list.replaceChildren()
  byId('total').textContent = records.length + ' 次收納'
  for (const {id, createdAt, windows} of records) {
    const card = node('article')
    const heading = node('div')
    const total = windows.reduce((n, w) => n + w.tabs.length, 0)
    heading.append(node('b', new Date(createdAt).toLocaleString('zh-TW')),
      restoreButton('全部還原', id))
    card.append(heading, node('small', windows.length + ' 個視窗 · ' + total + ' 頁'))
    windows.forEach(({tabs}, i) => {
      const matches = tabs.map((t, j) => ({...t, j})).filter(t =>
        (t.title + ' ' + t.url + ' ' + (t.destination || '')).toLowerCase().includes(query))
      if (!matches.length) return
      const detail = node('details')
      const site = host((tabs.find(t => t.active) || tabs[0]).url)
      detail.append(node('summary', '視窗 ' + (i + 1) + ' · ' + (category(site) || 'Chrome') +
        ' · ' + tabs.length + ' 頁'))
      detail.append(restoreButton('還原整個視窗', id, i))
      detail.open = !!query
      for (const t of matches) {
        const row = node('div')
        row.append(node('span', (t.pinned ? '【釘選】' : '') + t.title + '\n' + t.url),
          restoreButton('開啟單頁', id, i, t.j))
        detail.append(row)
        if (t.destination) {
          const next = node('div')
          next.append(node('span', '待載入網址\n' + t.destination),
            restoreButton('開啟新網址', id, i, t.j, true))
          detail.append(next)
        }
      }
      card.append(detail)
    })
    if (card.querySelector('details')) list.append(card)
  }
  if (!list.children.length) list.append(node('small', query ? '找不到符合的頁面' : '收納後，可在這裡找回每個視窗。'))
}

async function load() {
  records = await history(chrome)
  render()
}
byId('lookup').oninput = render
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === 'local' && changes.windowHistoryV1) load().catch(err => status(err.message))
})
load().catch(err => status(err.message))
