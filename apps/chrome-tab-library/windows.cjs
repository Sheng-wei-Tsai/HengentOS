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
const proof = path.resolve(__dirname, "../../docs/proof/chrome-overview");
async function test(stable) {
  const ctx = await chromium.launchPersistentContext("", {
    channel: stable ? "chrome" : "chromium",
    headless: true,
    args: [
      "--disable-background-networking",
      "--proxy-server=127.0.0.1:1",
      ...(stable
        ? []
        : [
            "--disable-extensions-except=" + __dirname,
            "--load-extension=" + __dirname,
          ]),
    ],
  });
  try {
    ctx.setDefaultTimeout(6000);
    await ctx.route("**/*", (route) => {
      const u = new URL(route.request().url());
      if (u.protocol === "chrome-extension:") return route.continue();
      if (!u.hostname.endsWith(".test") && !["github.com", "gitlab.com", "coursera.org", "youtube.com", "mail.google.com"].includes(u.hostname)) return route.abort();
      return route.fulfill({
        contentType: "text/html",
        body:
          "<title>Note " + u.pathname + "</title><input><textarea></textarea>",
      });
    });
    const a = ctx.pages()[0];
    await a.goto("https://work.test/1");
    const cdp = await ctx.newCDPSession(a);
    const bPromise = ctx.waitForEvent("page");
    await cdp.send("Target.createTarget", {
      url: "about:blank",
      newWindow: true,
    });
    const b = await bPromise;
    await b.goto("https://study.test/2");
    const windowId = async (p) =>
      (await (await ctx.newCDPSession(p)).send("Browser.getWindowForTarget"))
        .windowId;
    assert.notEqual(await windowId(a), await windowId(b));
    for (const p of [a, b]) {
      await p.bringToFront();
      console.log(p.url(), await p.title());
      await p.locator("input").pressSequentially("abc123");
      await p.keyboard.press("Tab");
      await p.keyboard.insertText("繁體中文");
      assert.equal(await p.locator("input").inputValue(), "abc123");
      assert.equal(await p.locator("textarea").inputValue(), "繁體中文");
    }
    console.log(
      ctx.browser().version(),
      "PASS two windows, keys, focus and Chinese text",
    );
    if (stable) return;
    const ui = await ctx.newPage();
    await ui.goto(url);
    const el = (selector) => ui.locator(selector);
    await el("#live input").first().waitFor();
    assert.equal(await el("#windows option").count(), 2);
    const ids = await el("#windows option").evaluateAll((opts) =>
      opts.map((o) => o.value),
    );
    const select = async (i, host) => {
      await el("#windows").selectOption(i);
      await el("#live").getByText(host).first().waitFor();
    };
    const source = String(
      await ui.evaluate(
        async () =>
          (await chrome.tabs.query({ url: "https://work.test/*" }))[0].windowId,
      ),
    );
    const target = ids.find((i) => i !== source);
    assert.equal(await el("#stats").innerText(), "2 個視窗 · 2 個分頁");
    await el("#overview button").first().click();
    await el("#rename").click();
    await el("#alias").fill("研究筆記");
    await el("#alias").press("Enter");
    await el("#overview").getByText("研究筆記").waitFor();
    await ui.reload();
    await el("#overview").getByText("研究筆記").waitFor();
    await el("#past").click();
    assert.equal(await el("#live").isVisible(), false);
    await el("#current").click();
    await select(source, "work.test");
    await el("#search").pressSequentially("work");
    await el("#all").click();
    await el("#preview summary").click();
    await el("#rules input").fill("工作");
    await el("#group").click();
    await el("#status").getByText("已分組 1 頁").waitFor();
    assert.equal(
      await ui.evaluate(
        async () => (await chrome.tabGroups.query({}))[0].title,
      ),
      "工作",
    );
    await el("#all").click();
    await el("#name").fill("工作筆記");
    await b.bringToFront();
    await ui.bringToFront();
    assert.equal(await el("#name").inputValue(), "工作筆記");
    await el("#save").click();
    await el("#saved input").waitFor();
    await el("#search").fill("");
    await select(target, "study.test");
    const restore = async (text) => {
      await el("#saved input").check();
      await el("#restore").click();
      await el("#status").getByText(text).waitFor();
    };
    await restore("重複 1 頁");
    await a.goto("https://work.test/3");
    await restore("已開啟 1 頁");
    await eventually(ui, async (target) => {
      const [tab] = await chrome.tabs.query({ url: "https://work.test/1" });
      return tab?.status === "complete" && tab.windowId === Number(target) && !tab.active;
    }, target);
    await el("#refresh:enabled").waitFor();
    await el("#refresh").click();
    await el("#live").getByText("work.test").waitFor();
    assert.equal(await el("#live input").count(), 2);
    assert.match(await el("#windows option:checked").innerText(), /2 頁/);
    await el("#windows").focus();
    await ui.screenshot({ path: proof + "/windows.png", fullPage: true });
    console.log(
      "PASS extension page, group, save, deduplicate and restore to second window",
    );
    await el("#live label")
      .filter({ hasText: "work.test/1" })
      .locator("input")
      .check();
    await el("#name").fill("背景頁");
    ui.once("dialog", (d) => d.dismiss());
    await el("#close").click();
    await el("#close:enabled").waitFor();
    assert.equal(await el("#collections option").count(), 1);
    assert.equal(ctx.pages().length, 4);
    ui.once("dialog", (d) => d.accept());
    await el("#close").click();
    await el("#status").getByText("已關閉 1 頁").waitFor();
    assert.equal(
      await ui.evaluate(
        async () =>
          (await chrome.tabs.query({ url: "https://work.test/1" })).length,
      ),
      0,
    );
    assert.equal(
      await ui.evaluate(
        async () =>
          (await chrome.storage.local.get("library")).library.collections[0]
            .tabs[0].url,
      ),
      "https://work.test/1",
    );
    assert.equal(a.url(), "https://work.test/3");
    assert.equal(b.url(), "https://study.test/2");
    assert.equal(ctx.pages().length, 3);
    console.log(
      "PASS confirmed save and close only the selected synthetic background tab",
    );
    assert.match(await el("#collections option:checked").innerText(), /背景頁/);
    await restore("已開啟 1 頁");
    await eventually(ui, async (id) => {
      const tabs = await chrome.tabs.query({ url: "https://work.test/1" });
      return tabs.length === 1 && tabs[0].status === "complete" && tabs[0].windowId === Number(id) && !tabs[0].active;
    }, target);
    await ui.screenshot({ path: proof + "/restore.png", fullPage: true });
    console.log("PASS cancelled close, confirmed close and exact background restore from newest collection");

    await ui.goto(url + "#smart");
    await ui.reload();
    await el("#live input").first().waitFor();
    assert.equal(await el("#mode").inputValue(), "smart");
    await ui.evaluate(async (id) => {
      for (const site of ["github.com", "gitlab.com"]) {
        await chrome.tabs.create({ windowId: Number(id), active: false, url: "https://" + site + "/project" });
      }
    }, target);
    await eventually(ui, async () =>
      (await chrome.tabs.query({status: "complete"})).filter(t => t.url.endsWith("/project")).length === 2);
    await el("#refresh").click();
    await select(target, "gitlab.com");
    await el("#search").fill("/project");
    await el("#all").click();
    assert.deepEqual(await el("#rules input").evaluateAll(xs => xs.map(x => x.value)), ["開發工具", "開發工具"]);
    const projects = () => ui.evaluate(async () =>
      (await chrome.tabs.query({})).filter(t => t.url.endsWith("/project")).map(t => t.groupId));
    assert.deepEqual(await projects(), [-1, -1]);
    await ui.screenshot({ path: proof + "/smart.png", fullPage: true });
    await el("#group").click();
    await el("#status").getByText("已分組 2 頁").waitFor();
    const [one, two] = await projects();
    assert.ok(one >= 0 && one === two);
    assert.equal(await ui.evaluate(async id => (await chrome.tabGroups.get(id)).title, one), "開發工具");
    assert.equal(a.url(), "https://work.test/3");
    assert.equal(b.url(), "https://study.test/2");
    await ui.evaluate(async ([source,target]) => {
      for (const [id,hosts] of [[source,["coursera.org","youtube.com","coursera.org","coursera.org"]],[target,["github.com","mail.google.com"]]]) {
        for (const site of hosts) await chrome.tabs.create({windowId:Number(id),active:false,url:"https://"+site+"/notes"});
      }
    },[source,target]);
    await eventually(ui, async () => (await chrome.tabs.query({status:"complete"})).filter(t=>t.url.endsWith("/notes")).length===6);
    await ui.goto(url);
    await ui.reload();
    await el("#overview").getByText("學習 60%").waitFor();
    await el("#overview button").filter({hasText:"學習"}).click();
    await el("#live input").first().waitFor();
    await ui.screenshot({path:proof+"/overview.png",fullPage:true});
    await ui.setViewportSize({width:390,height:700});
    await el("#search").fill("coursera");
    assert.equal(await el("#live input").count(),3);
    assert.ok(await ui.evaluate(()=>document.documentElement.scrollWidth<=390));
    await ui.screenshot({path:proof+"/narrow.png",fullPage:true});
    console.log("PASS window totals, rename after reload, history switch, purpose shares, search, 390px");
    console.log("PASS smart preview unchanged until apply, two sites in one named group, other pages intact");
  } finally {
    await ctx.close();
  }
}
test(true)
  .then(() => test(false))
  .catch((err) => {
    console.error(err);
    process.exitCode = 1;
  });
