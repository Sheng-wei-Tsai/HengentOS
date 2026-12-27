const { chromium } = require('playwright')
const assert = require('node:assert/strict')
const path = require('node:path')
const root = process.argv[2],
  extension = path.join(root, 'extension')
const replies = require('node:readline').createInterface({ input: process.stdin })[Symbol.asyncIterator]()
let chain = Promise.resolve()
function ipc(args = {}) {
  const next = chain.then(async () => {
    console.log(JSON.stringify(args))
    const result = JSON.parse((await replies.next()).value)
    if (result.Err) throw Error(result.Err)
    return result.Ok
  })
  chain = next.catch(() => {})
  return next
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms))
async function until(fn) {
  for (let i = 0; i < 75; i++) {
    const value = await fn()
    if (value) return value
    await wait(200)
  }
  throw Error('state timeout')
}
async function launch(name, bundle = extension) {
  const context = await chromium.launchPersistentContext(path.join(root, name), {
    executablePath: process.env.PW_CHROME,
    headless: true,
    args: [
      '--headless=new',
      '--no-first-run',
      '--disable-background-networking',
      '--no-proxy-server',
      '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
      '--disable-extensions-except=' + bundle,
      '--load-extension=' + bundle,
    ],
  })
  const worker =
    context.serviceWorkers()[0] || (await context.waitForEvent('serviceworker', { timeout: 10000 }))
  return { context, worker }
}
async function run() {
  const fs = require('node:fs')
  const legacy = path.join(root, 'legacy')
  // Synthetic MV3 fixture with the same public ID and the old storage format.
  fs.mkdirSync(legacy)
  const { key } = JSON.parse(fs.readFileSync(path.join(extension, 'manifest.json')))
  fs.writeFileSync(path.join(legacy, 'manifest.json'), JSON.stringify({
    manifest_version: 3, name: 'History fixture', version: '1.4.0', key,
    permissions: ['storage'], background: { service_worker: 'worker.mjs' },
  }))
  fs.writeFileSync(path.join(legacy, 'worker.mjs'), 'chrome.runtime.onInstalled.addListener(() => {})')
  const previous = await launch('profile', legacy)
  try {
    await previous.worker.evaluate(async () => {
      await chrome.storage.local.set({
        profileName: 'Studio',
        windowHistoryV1: JSON.stringify([
          {
            id: 'legacy',
            createdAt: 1798156800000,
            windows: [
              {
                tabs: ['Field notes', 'Release plan', 'Reading list'].map((title, index) => ({
                  index,
                  title,
                  url: 'https://example.test/' + index,
                  pinned: index === 0,
                  active: index === 1,
                })),
              },
            ],
          },
        ]),
      })
    })
  } finally {
    await previous.context.close()
  }
  const { context, worker } = await launch('profile')
  try {
    assert.equal(await worker.evaluate(() => chrome.runtime.getManifest().version), '1.5.0')
    assert.match(worker.url(), /hub-worker[.]mjs$/)
    const first = await until(async () => (await ipc()).find((p) => p.data.profileName === 'Studio'))
    const act = (action) => ipc({ source: first.id, action })
    assert.equal(first.data.past[0].id, 'legacy')
    console.error('PASS 1.4.0 to 1.5.0 upgrade: same profile, legacy history retained')
    assert.equal(await act({ op: 'restore', record: 'legacy', window: 0, selected: [] }), 3)
    const windows = () => worker.evaluate(() => chrome.windows.getAll({ populate: true }))
    const restored = (await windows()).find((w) => w.tabs.length === 3)
    assert.ok(restored)
    assert.deepEqual(
      restored.tabs.map((t) => t.url || t.pendingUrl),
      [0, 1, 2].map((i) => 'https://example.test/' + i),
    )
    assert.equal(restored.tabs[0].pinned, true)
    assert.equal(restored.tabs[1].active, true)
    console.error('PASS Chrome legacy restore: new window, order, pinned, active')
    const peers = await launch('other')
    try {
      const before = await peers.worker.evaluate(() => chrome.windows.getAll())
      await until(async () => (await ipc()).length === 2)
      const live = async () =>
        (await ipc()).find((p) => p.id === first.id).data.live.find((w) => w.id === restored.id)
      const current = await until(async () => {
        const w = await live()
        return w?.safe && w
      })
      const target = { window: current.id, signature: current.signature }
      await act({ ...target, op: 'rename', name: 'Product research' })
      await act({ ...target, op: 'save' })
      const manual = (await ipc()).find((p) => p.id === first.id).data.past[0]
      assert.equal(manual.windows[0].alias, 'Product research')
      await act({ op: 'auto', enabled: true })
      assert.ok((await ipc()).find((p) => p.id === first.id).data.past.some((r) => r.auto))
      console.error('PASS live rename, save and automatic snapshot')
      await desktop(first.id)
      const after = await windows()
      assert.ok(
        after.some(
          (w) => w.tabs.length === 2 && w.tabs[0].pinned && w.tabs[1].url === 'https://example.test/2',
        ),
      )
      assert.equal((await peers.worker.evaluate(() => chrome.windows.getAll())).length, before.length)
      console.error('PASS desktop selection restored only in source profile')
      const prior = await live()
      await act({ op: 'focus', window: prior.id, signature: prior.signature, tab: prior.tabs[2].id })
      assert.equal((await windows()).find((w) => w.id === prior.id).tabs[2].active, true)
      console.error('PASS switch live window and tab')
      const groupTarget = await live()
      await act({
        op: 'group',
        window: groupTarget.id,
        signature: groupTarget.signature,
        selected: groupTarget.tabs.slice(1).map((t) => t.id),
      })
      const grouped = await until(async () => {
        const w = await live()
        return w.tabs[1].groupId >= 0 && w
      })
      await act({
        op: 'save',
        window: grouped.id,
        signature: grouped.signature,
        confirmed: true,
        close: true,
      })
      assert.ok(!(await windows()).some((w) => w.id === grouped.id))
      const saved = (await ipc()).find((p) => p.id === first.id).data.past[0]
      await act({ op: 'restore', record: saved.id, window: 0, selected: [] })
      const recreated = (await windows()).find((w) => w.tabs.length === 3)
      assert.ok(recreated.tabs[1].groupId >= 0 && recreated.tabs[1].groupId === recreated.tabs[2].groupId)
      assert.equal(await act({ op: 'restore', record: 'legacy', window: 0, selected: [1] }), 1)
      console.error('PASS group, verified close, group restore, single tab, legacy retained')
    } finally {
      await peers.context.close()
    }
    const stale = await until(async () => (await ipc()).find((p) => p.id !== first.id && !p.online))
    await assert.rejects(ipc({ source: stale.id, action: { op: 'save' } }), /offline/)
    console.error('PASS disconnected profile rejected')
  } finally {
    await context.close()
  }
}
run().then(
  () => process.exit(0),
  (e) => {
    console.error(e)
    process.exit(1)
  },
)

async function desktop(source) {
  const { createServer } = await import('../desktop/node_modules/vite/dist/node/index.js')
  const app = await createServer({
    logLevel: 'silent',
    root: path.resolve(__dirname, '../desktop'),
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
  })
  await app.listen()
  const url = app.resolvedUrls.local[0]
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PW_CHROME,
    args: ['--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1'],
  })
  try {
    const page = await browser.newPage({ viewport: { width: 1120, height: 760 } })
    page.setDefaultTimeout(9000)
    page.on('pageerror', (e) => console.error(e.message))
    await page.exposeFunction('bridge', (cmd, args) => (cmd === 'browser_hub' ? ipc(args) : null))
    const html = await app.transformIndexHtml(
      '/',
      `<html><body><main id="root" class="shell is-ready"></main><script type="module">
    import React from 'react'
    import {createRoot} from 'react-dom/client'
    import {MacCenter} from '/src/components/MacCenter.tsx'
    import '/src/styles.css'
    import '/src/localApps.css'
    window.__TAURI_INTERNALS__={invoke:window.bridge}
    const root=createRoot(document.getElementById('root'))
    window.language=zh=>root.render(React.createElement(MacCenter,{demo:false,zh}))
    window.language(true)
    </script></body></html>`,
    )
    await page.route('**/*', (route) =>
      route.request().url() === url
        ? route.fulfill({ contentType: 'text/html', body: html })
        : route.request().url().startsWith(url)
          ? route.continue()
          : route.abort(),
    )
    await page.goto(url)
    await page.getByRole('button', { name: '瀏覽器', exact: true }).click()
    await page.locator('.bh select').selectOption(source)
    const row = page.locator('.bh-row').filter({ hasText: 'Release plan' }).last()
    await row.locator('.bh-head').click()
    await row.locator('input').first().check()
    await row.locator('input').last().check()
    const proof = path.resolve(__dirname, '../../docs/proof/browser-hub')
    require('node:fs').mkdirSync(proof, { recursive: true })
    await page.screenshot({ path: path.join(proof, 'history.png'), fullPage: true })
    await page.evaluate(() => window.language(false))
    await page.setViewportSize({ width: 390, height: 844 })
    await page.getByText('Restore selected', { exact: false }).waitFor()
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390)
    await page.screenshot({ path: path.join(proof, 'mobile.png'), fullPage: true })
    await row.getByText('Restore selected', { exact: false }).click()
    await page.getByText('Opened 2 tabs', { exact: false }).waitFor()
    await page.getByText('Live windows', { exact: true }).click()
    await page.getByText('Product research', { exact: true }).first().click()
    await page.screenshot({ path: path.join(proof, 'live.png'), fullPage: true })
    await page.getByText('Smart groups', { exact: true }).click()
    await page.screenshot({ path: path.join(proof, 'smart.png'), fullPage: true })
    await page.getByText('Connections', { exact: true }).click()
    await page.screenshot({ path: path.join(proof, 'settings.png'), fullPage: true })
    console.error('PASS MacCenter zh/en history, 390px, desktop, live')
  } finally {
    await browser.close()
    await app.close()
  }
}
