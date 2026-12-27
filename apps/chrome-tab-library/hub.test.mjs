import { test } from 'node:test'
import assert from 'node:assert/strict'
import { state, perform, snapshot } from './hub.mjs'
import { signature } from './sessions.mjs'

function fixture() {
  const w = {
    id: 1,
    incognito: false,
    type: 'normal',
    tabs: [{ id: 7, index: 0, title: 'Test', url: 'https://example.test', active: true }],
  }
  const values = { autoEnabled: true }
  const events = []
  const storage = {
    async get(key) {
      return Object.fromEntries((Array.isArray(key) ? key : [key]).map((k) => [k, values[k]]))
    },
    async set(obj) {
      Object.assign(values, obj)
      events.push('saved')
    },
  }
  const api = {
    tabs: {},
    windows: {
      getAll: async () => [
        structuredClone(w),
        { ...w, id: 2, incognito: true },
        { ...w, id: 3, type: 'popup' },
      ],
      remove: async () => events.push('closed'),
    },
    storage: { local: storage, session: storage },
  }
  const action = { op: 'save', window: w.id, signature: signature(w), close: true, confirmed: true }
  return { api, w, values, events, action }
}

test('private and popup windows never appear in live or snapshots', async () => {
  const { api } = fixture()
  await snapshot(api)
  const data = await state(api)
  assert.equal(data.live.length, 1)
  assert.equal(data.past[0].windows.length, 1)
  await assert.rejects(perform(api, { op: 'focus', window: 2 }))
})

test('snapshot verification tolerates storage reordering keys and skips duplicates', async () => {
  const { api, values, w } = fixture()
  api.storage.local.set = async (obj) => {
    for (const [k, v] of Object.entries(obj))
      values[k] = typeof v === 'object' ? Object.fromEntries(Object.entries(v).reverse()) : v
  }
  await snapshot(api)
  await snapshot(api)
  assert.equal((await state(api)).past.length, 1)
  for (let i = 0; i < 12; i++) {
    w.tabs[0].title = String(i)
    await snapshot(api)
  }
  assert.equal((await state(api)).past.length, 10)
  assert.equal(values.windowHistoryV1, undefined)
})

test('closing requires confirmation, a verified save and unchanged tabs', async () => {
  for (const reason of ['no confirmation', 'write failure', 'stale', 'corrupt']) {
    const { api, w, values, events, action } = fixture()
    if (reason === 'no confirmation') action.confirmed = false
    if (reason === 'write failure') api.storage.local.set = async () => {}
    if (reason === 'stale')
      api.storage.local.set = async (obj) => {
        Object.assign(values, obj)
        w.tabs[0].url += '/'
      }
    if (reason === 'corrupt') values.windowHistoryV1 = 'invalid'
    await assert.rejects(perform(api, action))
    assert.ok(!events.includes('closed'))
    if (reason === 'corrupt') assert.equal(values.windowHistoryV1, 'invalid')
  }
})

test('invalid history URLs and missing selection indices cannot create windows', async () => {
  const { api, values } = fixture()
  let created = 0
  api.windows.create = async () => {
    created++
  }
  for (const url of ['javascript:alert(1)', 'https://example.test']) {
    values.windowHistoryV1 = JSON.stringify([{ id: 'legacy', createdAt: 1, windows: [{ tabs: [{ url }] }] }])
    await assert.rejects(
      perform(api, {
        op: 'restore',
        window: 0,
        record: 'legacy',
        selected: [url.startsWith('java') ? 0 : 5],
      }),
    )
  }
  assert.equal(created, 0)
})
