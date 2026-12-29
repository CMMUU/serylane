// Headless, synthetic IPC only. Run against Vite with SERYLANE_PREVIEW_EDITION=atlas.
// node tests/atlas-orbit.browser.mjs <port> [screenshot directory]
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
const port = Number(process.argv[2]), out = process.argv[3];
assert(Number.isInteger(port) && port > 1023 && port < 65536);
const origin = "http://127.0.0.1:" + port;
if (out) await mkdir(out, { recursive: true });
const playwright = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const engine = process.env.PLAYWRIGHT_ENGINE || "chromium";
assert(["chromium", "webkit"].includes(engine));
const browser = await playwright[engine].launch({ headless: true, executablePath: process.env.PLAYWRIGHT_EXECUTABLE || undefined });
const page = await browser.newPage({ viewport: { width: 1096, height: 706 }, deviceScaleFactor: Number(process.env.SCALE || 1), locale: "zh-CN" });
const errors = [];
page.on("pageerror", e => errors.push(e.message));
page.setDefaultTimeout(9000);
await page.route("**/*", route => {
  if (new URL(route.request().url()).origin === origin) return route.continue();
  errors.push("external request");
  return route.abort();
});
const start = Date.parse("2026-12-29T11:15:12Z");
await page.clock.setFixedTime(new Date(start));
await page.addInitScript(() => {
  const theme = new URL(location.href).searchParams.get("atlasTheme");
  localStorage.setItem("routedeck:test-fixture:theme-preview:v1", JSON.stringify({theme, systemDark: theme === "dark"}));
});
const data = async (count = 121) => page.evaluate(async count => {
  const pulse = (x, x0, width, amount) => Math.exp(-(((x - x0) / width) ** 2)) * amount;
  for (let i = 121 - count; i <= 120; i++) {
    const t = i / 2;
    const down = t === 60 ? 18.42 : 5 + 3.1 * Math.sin(.53*t) + 1.2 * Math.sin(5.5*t) + 1.1 * Math.cos(11*t)
      + pulse(t,8,1.9,15) + pulse(t,24,2.1,17) + pulse(t,29,1.85,10) + pulse(t,39,1.9,8) + pulse(t,48,2.65,29) + pulse(t,58,4,11);
    const up = t === 60 ? 1.26 : 1.7 + .9 * Math.cos(.49*t) + .64 * Math.cos(5.7*t) + .5 * Math.sin(8*t)
      + pulse(t,10,1.8,4.2) + pulse(t,28,2.9,8.5) + pulse(t,49,2.7,9) + pulse(t,59,3.8,6);
    window.dispatchEvent(new CustomEvent("serylane-fixture-traffic", {detail: {
      enabled: true, sampledAt: new Date(Date.now() + (t - 60) * 1000).toISOString(),
      interfaces: ["fixture-only"], downloadBytesPerSecond: Math.max(0, Math.round(down * 2**20)),
      uploadBytesPerSecond: Math.max(0, Math.round(up * 2**20))
    }}));
  }
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
}, count);
const take = async name => {
  if (out) await page.locator("#app").screenshot({animations: "allow", path: join(out, name + ".png")});
};
const waitText = (selector, value) => page.waitForFunction(([selector, value]) =>
  document.querySelector(selector)?.textContent?.trim() === value, [selector, value]);
const phase = value => page.waitForSelector('.orbit-desk[data-phase="' + value + '"]');
const click = selector => page.locator(selector).click();
const move = pageName => click('.nav-item[data-view="' + pageName + '"]');
const pose = () => page.locator(".orbit-weave").evaluate(el => ["::before","::after"].map(pseudo => {
  const style = getComputedStyle(el, pseudo);
  return [style.animationName, style.animationPlayState, style.transform];
}));
const updateVisibility = async hidden => page.evaluate(hidden => {
  if (hidden) Object.defineProperty(document, "hidden", {configurable: true, value: true});
  else delete document.hidden;
  document.dispatchEvent(new Event("visibilitychange"));
}, hidden);
const checkCount = async n => assert.equal(await page.locator("html").getAttribute("data-fixture-orbit-actions"), String(n));
const open = async (theme = "dark", extra = "") => {
  await page.goto(origin + "/tests/fixtures/theme-preview.html?presentation=1&platform=macos&subscriptionScenario=table&atlasOrbit=1&atlasTheme=" + theme + extra);
  await page.locator("#orbit-node").waitFor();
  await page.locator(".atlas-find").waitFor();
  await page.evaluate(() => document.fonts.ready);
  await phase("live");
  await waitText(".orbit-route strong", "32 ms");
  await waitText(".orbit-route span:last-child", "AI 工具路由");
  await page.waitForSelector(".orbit-desk:not([data-still])");
};

// Optional slower matrix: use the real language selector and both directions
// of the control. Measure relative to the hero, not the native title bar.
async function checkLocalizedAnchors() {
  const languages = JSON.parse(await readFile(new URL("../locales/manifest.json", import.meta.url), "utf8"));
  const widths = [1240, 960, 816, 680, 1096];
  const button = page.locator("#orbit-power");
  const positions = async () => {
    const boxes = [];
    for (const width of widths) {
      await page.setViewportSize({width, height: 706});
      await page.evaluate(() => document.fonts.ready);
      const rect = await button.evaluate(el => {
        const {x, y, width, height} = el.getBoundingClientRect();
        const origin = el.closest(".orbit-hero").getBoundingClientRect();
        return {x:x-origin.x, y:y-origin.y, width, height, label:el.textContent.trim(),
          overflow:el.scrollWidth > el.clientWidth + 1};
      });
      assert(!rect.overflow);
      // The invisible width reservation must not affect the accessible name.
      assert.equal(await page.getByRole("button", {name:rect.label, exact:true}).and(button).count(), 1);
      boxes.push(rect);
    }
    return boxes;
  };
  await page.emulateMedia({reducedMotion:"reduce"});
  for (const {id} of languages) {
    await move("settings");
    await page.locator("#settings-language").selectOption(id);
    await page.waitForFunction(id => document.documentElement.lang === id &&
      !document.querySelector("#settings-language").disabled, id);
    await move("overview");
    await phase("live");
    await waitText(".orbit-route strong", "32 ms");
    const on = await positions();
    await button.click();
    await phase("idle");
    await page.waitForSelector("#orbit-node.muted");
    const off = await positions();
    for (const [i, width] of widths.entries()) {
      assert.notEqual(on[i].label, off[i].label);
      for (const key of ["x", "y", "width", "height"]) {
        assert(Math.abs(on[i][key] - off[i][key]) < 1, id + " " + width + "px: unstable " + key);
      }
    }
    await button.click();
    await phase("live");
  }
  console.log("PASS localized power controls", languages.length * widths.length);
}

try {
  await open();
  await waitText("#orbit-node", "日本 · 东京 01");
  await waitText(".orbit-status time", "02:36:18");
  assert.match(await page.locator(".orbit-quota").innerText(), /136 GB.*364 GB/);
  assert(await page.locator("#home-system-proxy").isChecked());
  assert(!(await page.locator("#home-tun").isChecked()));
  await waitText(".orbit-down strong","—");
  await data();
  await waitText(".orbit-down strong","18.42");
  await waitText(".orbit-up strong", "1.26");
  await waitText(".orbit-live", "LIVE / 60 SEC");
  const path = () => page.locator(".orbit-line-down").getAttribute("d");
  const trace = await path();
  assert.equal((trace.match(/[ML]/g) || []).length, 121);
  await data();
  assert.equal(await path(), trace, "repeated or older samples do not overwrite history");
  await take("reference");
  await page.locator(".orbit-plot").hover();
  const cursor = page.locator(".orbit-cursor");
  await cursor.waitFor();
  assert.match(await cursor.innerText(), /↓.+↑/);
  await page.mouse.move(1,1);
  await cursor.waitFor({state: "hidden"});

  const live = await pose();
  assert.deepEqual(live.map(a => a[0]), ["orbital-west","orbital-east"]);
  assert(live.every(a => a[1] === "running"));
  const timing = await page.evaluate(async () => {
    const stamps = [];
    let last = await new Promise(r => requestAnimationFrame(r));
    for (let i = 0; i < 120; i++) {
      const now = await new Promise(r => requestAnimationFrame(r));
      stamps.push(now - last);
      last = now;
    }
    stamps.sort((a,b) => a - b);
    return { frames: stamps.length, p50: stamps[59], p95: stamps[113], over50: stamps.filter(d => d > 50).length };
  });
  const shifted = await pose();
  assert(shifted.every((a, i) => a[2] !== live[i][2]), "both orbit layers move");
  await page.locator(".orbit-hero").hover();
  await click(".orbit-motion");
  await page.waitForSelector(".orbit-desk[data-still]");
  assert.equal(await page.locator(".orbit-motion").getAttribute("aria-pressed"), "false");
  assert((await pose()).every(a => a[1] === "paused"));
  await click(".orbit-motion");
  await page.waitForSelector(".orbit-desk:not([data-still])");
  await click(".atlas-find");
  await page.waitForSelector(".orbit-desk[data-still]");
  await page.keyboard.press("Escape");
  await page.waitForSelector(".orbit-desk:not([data-still])");
  await updateVisibility(true);
  await page.waitForSelector(".orbit-desk[data-still]");
  // Let the compositor finish its pending CSS pause on the next frame.
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const paused = await pose();
  assert(paused.every(a => a[1] === "paused"));
  await page.waitForTimeout(140);
  assert.deepEqual((await pose()).map(a => a[2]), paused.map(a => a[2]));
  await updateVisibility(false);
  await page.emulateMedia({reducedMotion:"reduce"});
  await page.waitForFunction(() => getComputedStyle(document.querySelector(".orbit-weave"),"::before").animationName === "none");
  assert((await pose()).every(a => a[0] === "none"));
  await page.emulateMedia({reducedMotion:"no-preference"});
  await page.waitForFunction(() => getComputedStyle(document.querySelector(".orbit-weave"),"::after").animationName === "orbital-east");
  console.log("PASS motion, hidden, reduced, chart and hover", engine, JSON.stringify(timing));
  if (out) await writeFile(join(out, "cadence.json"), JSON.stringify({engine, ...timing}, null, 2));

  await page.clock.setFixedTime(new Date(start + 6000));
  await waitText(".orbit-down strong","—");
  assert.equal(await path(), "");
  await data(2);
  assert.equal((await path()).split("M").length, 3, "the trace must break across a missing interval");
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("serylane-fixture-traffic", {detail:{enabled:false}})));
  await waitText(".orbit-down strong","—");
  await data(2);
  assert.equal((await path()).split("M").length, 2, "turning off the monitor clears old data");
  console.log("PASS expired readings, gap segmentation and off/on reset");

  await click(".orbit-core");
  await page.locator("#global-domain-route").waitFor();
  await take("toolbar");
  await page.keyboard.press("Escape");
  assert.equal(await page.locator(".orbit-core").getAttribute("aria-expanded"), "false");
  // A real pointer can miss the second click if the inactive headline shrinks
  // or if the primary button's padding is conditional on its enabled state.
  const power = page.locator("#orbit-power");
  const bounds = await power.boundingBox();
  assert(bounds);
  async function checkAnchor(phase) {
    const next = await power.boundingBox();
    assert(next);
    for (const key of ["x", "y", "width", "height"]) {
      assert(Math.abs(bounds[key] - next[key]) < 1, phase + " moved the control: " +
        JSON.stringify({bounds, next}));
    }
  }
  await power.evaluate(button => { button.click(); button.click(); });
  await phase("link");
  assert(await page.locator("#orbit-power").isDisabled());
  assert.equal(await page.locator("#orbit-power").getAttribute("aria-busy"), "true");
  assert(await page.locator("#orbit-choose").isDisabled());
  await checkAnchor("pending");
  await phase("idle");
  await page.waitForSelector("#orbit-power:not(:disabled)");
  await checkCount(1);
  assert.equal(await page.locator("#orbit-power").getAttribute("aria-busy"), "false");
  assert((await pose()).every(a => a[1] === "paused"));
  assert(await page.locator(".orbit-motion").isHidden());
  await checkAnchor("off");
  await take("disconnected");
  await page.mouse.click(bounds.x + bounds.width * .76, bounds.y + bounds.height * .8);
  await phase("link");
  await phase("live");
  await checkAnchor("on");
  await checkCount(2);
  await waitText(".orbit-status time", "00:00:00");
  await click('label[for="home-tun"]');
  await phase("link");
  await phase("live");
  await checkCount(3);
  assert(await page.locator("#home-tun").isChecked());
  assert(!(await page.locator("#home-system-proxy").isChecked()));
  await click('label[for="home-system-proxy"]');
  await phase("link");
  await phase("live");
  await checkCount(4);
  assert(await page.locator("#home-system-proxy").isChecked());
  console.log("PASS toolbar, no duplicate dispatch, disconnect, connect, TUN and system proxy");
  await click("#orbit-choose");
  await page.waitForSelector('html[data-view="manual"] .orbit-desk[data-still]', {state:"attached"});
  const node = page.locator('[data-node-group="演示节点选择"][data-node-choice*="新加坡"]:visible').first();
  await node.click();
  const confirm = page.getByRole("button", {name:"应用节点", exact:true});
  await confirm.waitFor();
  assert.equal(await page.locator("html").getAttribute("data-fixture-node-calls"), null);
  await page.getByRole("button", {name:"取消", exact:true}).click();
  assert.equal(await page.locator("html").getAttribute("data-fixture-node-calls"), null);
  await node.click();
  await confirm.click();
  await page.waitForSelector('[data-node-group="演示节点选择"][data-node-choice*="新加坡"][aria-pressed=true]');
  const calls = JSON.parse(await page.locator("html").getAttribute("data-fixture-node-calls"));
  assert.equal(calls.length, 1);
  assert.equal(calls[0].proxy, "演示新加坡 02（虚构）");
  await move("overview");
  await waitText("#orbit-node", "演示新加坡 02（虚构）");
  await checkCount(4);
  await page.waitForSelector(".orbit-desk:not([data-still])");
  await take("new-node");
  await open("light");
  await data();
  await take("light");
  const lifecycle = (generation, phase) => page.evaluate(detail => window.dispatchEvent(
    new CustomEvent("serylane-fixture-lifecycle", {detail})), {generation, phase});
  await lifecycle(10, "preparing");
  await page.waitForSelector(".orbit-desk[data-still]");
  await lifecycle(9, "open");
  assert.equal(await page.locator(".orbit-desk").getAttribute("data-still"), "");
  await lifecycle(11, "open");
  await page.waitForSelector(".orbit-desk:not([data-still])");
  if (process.env.ATLAS_CHECK_ANCHORS === "1") await checkLocalizedAnchors();
  assert.deepEqual(errors, []);
  console.log("PASS node change verified on return, day appearance, no external requests");
} catch (error) {
  console.error("state", await page.evaluate(() => [document.documentElement.dataset.view, document.querySelector(".orbit-desk")?.innerText.replace(/\s+/g," ").slice(0,200), document.documentElement.dataset.fixtureOrbitActions]), errors);
  await take("failure").catch(() => {});
  throw error;
} finally {
  await browser.close();
}
