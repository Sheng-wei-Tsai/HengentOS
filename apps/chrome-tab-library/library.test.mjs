import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { category, save, group, restore, decode, maxBytes, append } from './library.mjs'

function tab(id, extra = {}) {
  return { id, windowId: 1, index: id, title: '測試', url: 'https://a.test/' + id,
    pinned: false, active: false, audible: false, autoDiscardable: true,
    incognito: false, groupId: -1, ...extra }
}
const collection = { name: '工作', date: new Date().toISOString(), tabs: [tab(1)] }
const json = (c = collection) => JSON.stringify({ version: 1, collections: [c] })
function mock(list = [tab(1)]) {
  const events = [], data = {}
  return {
    events, data,
    storage: { local: {
      async get() { events.push('read'); return structuredClone(data) },
      async set(obj) { events.push('write'); Object.assign(data, structuredClone(obj)) }
    } },
    tabs: {
      async get(id) {
        events.push('get' + id)
        const t = list.find(t => t.id === id)
        if (!t) throw Error('gone')
        return structuredClone(t)
      },
      async query() { return list },
      async remove(id) { events.push('close' + id) },
      async group(params) { events.push(params); return 12 },
      async create(params) { events.push(params) }
    },
    tabGroups: { async update(id, opts) { events.push({ id, ...opts }) } }
  }
}

test('MV3 permissions and popup wiring', () => {
  const file = name => readFileSync(new URL(name, import.meta.url), 'utf8')
  const m = JSON.parse(file('manifest.json'))
  assert.equal(m.manifest_version, 3)
  assert.deepEqual(m.permissions, ['tabs', 'tabGroups', 'storage', 'alarms', 'favicon'])
  assert.equal(m.incognito, 'not_allowed')
  assert.deepEqual(m.host_permissions, ['http://127.0.0.1/*'])
  assert.ok(!('content_scripts' in m))
  assert.deepEqual(m.background, {service_worker: 'hub-worker.mjs', type: 'module'})
  assert.ok(file(m.background.service_worker).includes('chrome.runtime.onMessage'))
  const html = file(m.action.default_popup)
  for (const [, id] of file('popup.mjs').matchAll(/\b(?:on|el)\('([^']+)'/g)) assert.ok(html.includes('id="' + id + '"'), id)
})

test('save only by default, retain order, group, pin, date and URL', async () => {
  const list = [tab(2, { groupId: 9 }), tab(1, { pinned: true, url: 'https://a.test/?q=1#x' })]
  const api = mock(list)
  assert.equal(await save(api, 1, list, '工作'), 0)
  const c = api.data.library.collections[0]
  assert.ok(Date.parse(c.date))
  assert.deepEqual(c.tabs.map(t => [t.url, t.groupId, t.pinned]), [[list[1].url, -1, true], [list[0].url, 9, false]])
  assert.ok(!api.events.includes('close1'))
})

test('verified persistence before individual close', async () => {
  const api = mock()
  assert.equal(await save(api, 1, [tab(1)], '工作', true), 1)
  assert.deepEqual(api.events, ['get1', 'read', 'write', 'read', 'get1', 'close1'])
})

test('quota and readback mismatch leave tabs untouched', async () => {
  for (const set of [async () => { throw Error('quota') }, async () => {}]) {
    const api = mock()
    api.storage.local.set = set
    await assert.rejects(save(api, 1, [tab(1)], '工作', true), /quota|驗證/)
    assert.ok(!api.events.includes('close1'))
  }
})

test('stale, private and foreign previews abort before write', async () => {
  for (const t of [tab(2), tab(1, { incognito: true }), tab(1, { windowId: 2 })]) {
    const api = mock()
    await assert.rejects(save(api, 1, [t], '工作', true))
    assert.ok(!api.events.includes('write'))
  }
})

test('fresh check catches navigation, pending, move, privacy, vanished tab and partial close', async () => {
  const list = Array.from({ length: 7 }, (_, i) => tab(i))
  const api = mock(list)
  api.tabs.remove = async id => {
    api.events.push('close' + id)
    if (id === 0) {
      list[1].url += '#new'
      list[2].pendingUrl = 'https://b.test'
      list[3].windowId = 2
      list[4].incognito = true
      list.splice(5, 1)
      throw Error('gone')
    }
  }
  assert.equal(await save(api, 1, structuredClone(list), '工作', true), 1)
  assert.deepEqual(api.events.filter(e => e.startsWith('close')), ['close0', 'close6'])
})

test('protected tabs excluded at preview and at close', async () => {
  const list = [{ pinned: true }, { active: true }, { audible: true }, { autoDiscardable: false }].map((x, i) => tab(i, x))
  const api = mock(list)
  assert.equal(await save(api, 1, list.map(t => tab(t.id)), '工作', true), 0)
  assert.ok(!api.events.some(e => e.startsWith('close')))
})

test('exact host rules respect pinned, grouped, moved and private boundaries', async () => {
  const list = [tab(1), tab(2, { url: 'https://sub.a.test/' }), tab(3, { pinned: true }),
    tab(4, { groupId: 3 }), tab(5, { windowId: 2 }), tab(6, { incognito: true }), tab(7)]
  const api = mock(list)
  const preview = structuredClone(list)
  list[6].windowId = 3
  const rules = new Map([['a.test', '工作'], ['sub.a.test', '文件']])
  assert.equal((await group(api, 1, preview, rules)).grouped, 2)
  assert.deepEqual(api.events.filter(x => typeof x === 'object'), [
    { tabIds: [1], createProperties: { windowId: 1 } }, { id: 12, title: '工作' },
    { tabIds: [2], createProperties: { windowId: 1 } }, { id: 12, title: '文件' }])
})

test('deduplicate across windows and batch, preserve fragments, survive partial restore', async () => {
  const api = mock([tab(1), tab(2, { windowId: 2 })])
  const item = tab(3, { url: 'https://a.test/2?q=1#x' })
  api.tabs.create = async p => {
    if (p.url === tab(4).url) throw Error('gone')
    api.events.push(p)
  }
  assert.deepEqual(await restore(api, 1, [tab(2), tab(4), item, item]), { opened: 1, duplicate: 2, failed: 1 })
  assert.deepEqual(api.events, [{ windowId: 1, active: false, url: item.url }])
  await assert.rejects(restore(api, 2, Array(6).fill(item)))
  await assert.rejects(restore(api, 3, [item]))
})

test('block unsafe targets on import and restore', async () => {
  const api = mock()
  for (const url of ['javascript:alert(1)', 'data:text/html,x', 'file:///x', 'chrome-extension://abc/', 'https://', 'https://a@b.test']) {
    const tabs = [tab(1, { url })]
    assert.throws(() => decode(json({ ...collection, tabs })))
    assert.equal((await restore(api, 1, tabs)).failed, 1)
  }
  assert.deepEqual(api.events, [])
})

test('corrupt, oversized and excessive imports rejected, valid import only appends', async () => {
  for (const raw of ['{', '{}', json({ ...collection, date: 'bad' }), json({ ...collection, tabs: Array(1001).fill(tab(1)) }),
    ' '.repeat(maxBytes) + json(), json({ ...collection, tabs: [tab(1, { index: -1 })] })]) assert.throws(() => decode(raw))
  const api = mock()
  await append(api, decode(json()).collections)
  await append(api, decode(json()).collections)
  assert.equal(api.data.library.collections.length, 2)
  assert.deepEqual(api.events, ['read', 'write', 'read', 'read', 'write', 'read'])
})

test('synthetic popup renders HTML as text, cancels close and saves without closing', async () => {
  const attack = '<img src=x onerror=alert(1)>'
  const api = mock([tab(1, { title: attack })])
  api.runtime = { getURL: () => 'chrome-extension://example/index.html' }
  api.storage.session = { get: async () => ({}) }
  api.windows = { getAll: async () => [{ id: 1, focused: true }] }
  class Element {
    style = {}
    setAttribute() {}
    children = []
    value = ''
    ownerDocument = globalThis.document
    append(x) { this.children.push(x) }
    replaceChildren() { this.children = [] }
    add(x) { this.value = x.value }
    addEventListener(type, fn) { this['on' + type] = fn }
    set innerHTML(_) { assert.fail('unsafe HTML') }
  }
  const elements = {}
  const get = id => elements[id] ??= new Element()
  globalThis.document = { createElement: () => new Element(), getElementById: get, querySelector: get }
  globalThis.Option = class { constructor(text, value) { this.value = value } }
  globalThis.chrome = api
  globalThis.confirm = message => { assert.match(message, /1 頁.*表單.*登入/); return false }
  Object.defineProperty(navigator, 'locks', { value: { request: (_, fn) => fn() }, configurable: true })
  await import('./popup.mjs')
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(get('live').children[0].children[1].textContent, attack + '\n' + tab(1).url)
  await get('all').onclick()
  get('name').value = '測試'
  await get('close').onclick()
  assert.deepEqual(api.events, ['read'])
  await get('save').onclick()
  assert.equal(api.data.library.collections[0].tabs[0].title, attack)
  assert.ok(!api.events.includes('close1'))
})

test('same-name rule checks the next tab again after grouping moves another tab', async () => {
  const list = [tab(1), tab(2), tab(3, { url: 'https://b.test/' })]
  const api = mock(list)
  api.tabs.group = async params => {
    api.events.push(params)
    list[1].windowId = 2
    return 8
  }
  const names = new Map([['a.test', '工作'], ['b.test', '工作']])
  assert.deepEqual(await group(api, 1, structuredClone(list), names), { grouped: 2, unnamed: 0 })
  assert.deepEqual(api.events.filter(e => e.tabIds), [
    { tabIds: [1], createProperties: { windowId: 1 } }, { tabIds: [3], groupId: 8 }])
})

test('local categories match only exact domains and their subdomains', () => {
  assert.equal(category('docs.github.com'), '開發工具')
  assert.equal(category('gitlab.com'), '開發工具')
  assert.equal(category('arxiv.org'), '課程與研究')
  for (const site of ['notgithub.com', 'github.com.example.org', 'private.test'])
    assert.equal(category(site), site)
})

test('window purpose uses a strict majority, with safe domain boundaries', async () => {
  const { breakdown, purpose } = await import('./library.mjs')
  const mix = (...sites) => breakdown(sites.map(site => ({url:'https://' + site})))
  assert.equal(mix('github.com','gitlab.com','youtube.com').main, '開發')
  assert.equal(mix('mail.google.com','coursera.org').main, '混合')
  assert.equal(mix('udemy.com','arxiv.org').main, '學習')
  assert.equal(mix('gmail.com').main, 'Email')
  assert.equal(mix().main, '空白')
  assert.equal(purpose('https://youtube.com.fake.test'), '其他')
  assert.deepEqual(mix('m.youtube.com','youtu.be').parts, [['YouTube',2]])
})
