// Run from this directory on macOS with Playwright and its Chrome for Testing.
const { chromium } = require("playwright");
const assert = require("node:assert/strict");

// Poll from Node so the next action sees a completed Chrome API response.
async function eventually(page, predicate, arg) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const value = await page.evaluate(predicate, arg)
    if (value) return value
    await new Promise(resolve => setTimeout(resolve, 50))
  }
  throw Error('Chrome tab state timed out: ' + predicate)
}

const path = require("node:path");
const { createHash } = require("node:crypto");
const key = Buffer.from(require("./manifest.json").key, "base64");
const id = createHash("sha256")
  .update(key)
  .digest("hex")
  .slice(0, 32)
  .replace(/./g, (c) => String.fromCharCode(97 + parseInt(c, 16)));
const url = "chrome-extension://" + id + "/index.html";
const fs = require('node:fs')
const profile = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'hengent-'))
const out = path.resolve(__dirname, '../../docs/proof/chrome-overview')
async function launch() {
  const ctx = await chromium.launchPersistentContext(profile, {
    channel:'chromium', headless:true, viewport:{width:1050,height:900},
    args:['--disable-background-networking','--proxy-server=127.0.0.1:1',
      '--disable-extensions-except='+__dirname,'--load-extension='+__dirname]
  })
  ctx.setDefaultTimeout(6500)
  await ctx.route('https://**', route => route.fulfill({contentType:'text/html',
    body:'<title>Project '+new URL(route.request().url()).pathname+'</title>'}))
  const page = ctx.pages()[0]
  await page.goto(url)
  await page.locator('#archive:enabled').waitFor()
  return {ctx,page}
}
async function test() {
  let {ctx,page} = await launch()
  try {
    await page.evaluate(async () => {
      const w = await chrome.windows.getCurrent()
      await chrome.tabs.create({windowId:w.id,url:'https://github.com/one',active:false,pinned:true})
      await chrome.windows.create({url:Array.from({length:6},(_,i)=>'https://study.test/'+i),focused:false})
    })
    // Wait for the synthetic tabs before holding a navigation open.
    const slowId = await eventually(page, async () => {
      const tabs = await chrome.tabs.query({})
      return tabs.length === 8 && tabs.every(t => t.status === 'complete' && !t.pendingUrl)
        && tabs.find(t => t.url === 'https://study.test/4')?.id
    })
    assert.ok(Number.isInteger(slowId))
    await ctx.route('https://pending.test/next', () => {})
    await page.evaluate(id => chrome.tabs.update(id,{url:'https://pending.test/next'}), slowId)
    await eventually(page, async () => (await chrome.tabs.query({})).some(t=>
      t.url==='https://study.test/4' && t.pendingUrl==='https://pending.test/next'))
    let preview
    page.once('dialog',d=>{preview=d.message();return d.dismiss()})
    await page.click('#archive')
    await page.waitForFunction(()=>!document.querySelector('#archive').disabled)
    assert.match(preview,/1 頁另存新網址/)
    console.log('PASS pending navigation reached confirmation with both URLs')
    assert.equal(await page.evaluate(async()=> (await chrome.windows.getAll()).length),2)
    console.log('PASS cancel preserves both windows')
    page.once('dialog',async d=>{ console.log(d.message().split('？')[0]); await d.accept() })
    const done = Promise.all(ctx.pages().map(p=>p.waitForEvent('close',{timeout:8000})))
    await page.click('#archive').catch(e=>{if(!page.isClosed())throw e})
    await done.catch(async err=>{if(!page.isClosed())console.log(await page.locator('#status').innerText());throw err})
    assert.equal(ctx.pages().length,0)
    await ctx.close()
    console.log('PASS all normal windows closed')
    ;({ctx,page}=await launch())
    await page.click("#past")
    await page.getByText('2 個視窗 · 7 頁').waitFor()
    await page.fill('#lookup','pending.test/next')
    await page.getByText('開啟新網址').waitFor()
    await page.screenshot({path:path.join(out,'pending.png')})
    await page.getByText('開啟新網址').click()
    await eventually(page, async()=> (await chrome.tabs.query({})).some(t=>t.url==='https://pending.test/next'))
    console.log('PASS separate destination is searchable and opens after restart')
    const initial = await page.evaluate(async()=> (await chrome.tabs.query({})).length)
    await page.fill('#lookup','study.test/4')
    assert.equal(await page.getByText('開啟單頁').count(),1)
    await page.getByText('開啟單頁').click()
    await eventually(page, async()=> (await chrome.tabs.query({})).some(t=>t.url==='https://study.test/4'))
    await page.getByText('已開啟 1 頁',{exact:false}).waitFor()
    await page.fill('#lookup','')
    await page.locator('#records summary').filter({hasText:'6 頁'}).click()
    await page.screenshot({path:path.join(out,'history.png'),fullPage:true})
    await page.getByText('還原整個視窗').filter({visible:true}).click()
    await page.getByText('已開啟 6 頁',{exact:false}).waitFor()
    await page.getByText('全部還原').click()
    await page.getByText('已開啟 7 頁',{exact:false}).waitFor()
    const windows = await page.evaluate(async()=> (await chrome.windows.getAll({populate:true})).map(w=>w.tabs.map(t=>[t.pendingUrl||t.url,t.pinned])))
    assert.ok(windows.find(w=>w.some(([u])=>u===url)).some(([u])=>u==='https://study.test/4'))
    assert.deepEqual(windows.map(w=>w.length).sort(),[1,initial+1,6,6])
    assert.deepEqual(windows.find(w=>w.length===1),[['https://github.com/one',true]])
    for(const w of windows.filter(w=>w.length===6))assert.deepEqual(w.map(t=>t[0]),Array.from({length:6},(_,i)=>'https://study.test/'+i))
    assert.equal(await page.locator('#records article').count(),1)
    console.log('PASS restart, search, page, full window, all, pin, order and retained history')
    await eventually(page, async () => { const tabs = await chrome.tabs.query({}); return tabs.some(t=>t.url==="https://study.test/4") && tabs.every(t=>!t.pendingUrl && t.status==="complete") })
    page.once('dialog',d=>d.accept())
    const again = Promise.all(ctx.pages().map(p=>p.waitForEvent('close',{timeout:8000})))
    await page.click('#archive').catch(e=>{if(!page.isClosed())throw e})
    await again
    await ctx.close()
    ;({ctx,page}=await launch())
    await page.click("#past")
    await page.getByText('2 次收納').waitFor()
    await page.fill('#lookup','study.test/4')
    assert.equal(await page.locator('#records article').count(),2)
    await page.screenshot({path:path.join(out,'search.png')})
    console.log('PASS two archives survive second restart with cross-session search')
  } finally {await ctx.close();fs.rmSync(profile,{recursive:true,force:true})}
}
test().catch(e=>{console.error(e);process.exitCode=1})
