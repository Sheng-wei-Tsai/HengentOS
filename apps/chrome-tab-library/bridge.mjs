import { perform, snapshot, state } from './hub.mjs'

const api = globalThis.browser || chrome
const encode = (s) => new TextEncoder().encode(s)
let config,
  key,
  profile,
  connected = false,
  running = false,
  dirty = true,
  ack = {}
const locked = (task) => navigator.locks.request('windowSessions', task)

async function init() {
  config = await (await fetch(api.runtime.getURL('pairing.json'))).json()
  const browser = config.browser
  const engine = api.runtime.getURL('').split(':')[0]
  if (engine === 'chrome-extension') {
    const current = /Edg\//.test(navigator.userAgent)
      ? 'Edge'
      : (await navigator.brave?.isBrave?.())
        ? 'Brave'
        : 'Chrome'
    if (current !== browser) throw Error('Wrong browser bundle')
  } else if (engine === 'moz-extension') {
    const info = await api.runtime.getBrowserInfo()
    if ((/zen/i.test(info.name) ? 'Zen' : 'Firefox') !== browser) throw Error('Wrong browser bundle')
  } else if (engine !== 'safari-web-extension' || browser !== 'Safari') throw Error('Unsupported browser')
  key = await crypto.subtle.importKey(
    'raw',
    Uint8Array.from(atob(config.key), (c) => c.charCodeAt(0)),
    'AES-GCM',
    false,
    ['encrypt', 'decrypt'],
  )
  profile = (await api.storage.local.get('hubProfile')).hubProfile || crypto.randomUUID()
  await api.storage.local.set({ hubProfile: profile })
}

async function exchange(data) {
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const encrypted = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv, additionalData: encode('hub-v1') },
    key,
    encode(JSON.stringify({ profile, at: Date.now(), data, ...ack })),
  )
  const response = await fetch(config.endpoint, {
    method: 'POST',
    redirect: 'error',
    credentials: 'omit',
    signal: AbortSignal.timeout(5000),
    headers: { 'Content-Type': 'application/octet-stream' },
    body: new Blob([iv, encrypted]),
  })
  if (!response.ok) throw Error('offline')
  const buf = new Uint8Array(await response.arrayBuffer())
  const reply = await crypto.subtle.decrypt(
    { name: 'AES-GCM', iv: buf.slice(0, 12), additionalData: iv },
    key,
    buf.slice(12),
  )
  return JSON.parse(new TextDecoder().decode(reply))
}

async function connect() {
  if (running || api.extension?.inIncognitoContext) return
  running = true
  let delay = 1600
  try {
    if (!profile) await init()
    const refresh = dirty && connected
    if (refresh) dirty = false
    const reply = await exchange(refresh ? await state(api) : undefined)
    ack = {}
    connected = true
    if (reply.refresh || dirty) {
      dirty = true
      delay = 10
    }
    if (reply.action) {
      ack = { ack: reply.id }
      try {
        ack.result = await locked(() => perform(api, reply.action))
      } catch (e) {
        ack.error = e.message || 'failed'
      }
      dirty = true
      delay = 10
    }
  } catch {
    dirty = true
    connected = false
    delay = 5000
  } finally {
    running = false
    clearTimeout(timer)
    timer = setTimeout(connect, delay)
  }
}

let timer
for (const event of [
  api.windows.onFocusChanged,
  api.windows.onCreated,
  api.windows.onRemoved,
  api.tabs.onActivated,
  api.tabs.onMoved,
  api.tabs.onUpdated,
  api.tabs.onAttached,
  api.tabs.onRemoved,
  api.tabs.onCreated,
  api.storage.onChanged,
  api.tabGroups?.onUpdated,
]) {
  event?.addListener(() => {
    dirty = true
  })
}
api.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === 'hub-snapshot')
    locked(() => snapshot(api)).catch(() => api.storage.local.set({ autoError: true }))
  if (alarm.name === 'hub-reconnect') connect()
})
async function alarms() {
  for (const [name, periodInMinutes] of [
    ['hub-reconnect', 1],
    ['hub-snapshot', 15],
  ]) {
    if (!(await api.alarms.get(name))) api.alarms.create(name, { periodInMinutes })
  }
}
void alarms()
void connect()
