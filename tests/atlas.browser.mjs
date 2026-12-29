// Loopback Vite with SERYLANE_PREVIEW_EDITION=atlas; real manager and a synthetic IPC bridge.
// Usage: node tests/atlas.browser.mjs <port> [empty-screenshot-directory]
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const port = Number(process.argv[2]);
assert.ok(Number.isInteger(port) && port > 1023 && port < 65536);
const base = "http://127.0.0.1:" + port, out = process.argv[3];
if (out) await mkdir(out, { recursive: true });
const languages = JSON.parse(await readFile(new URL("../locales/manifest.json", import.meta.url)));
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const browser = await chromium.launch({ headless: true, executablePath: process.env.PLAYWRIGHT_EXECUTABLE || undefined });
const page = await browser.newPage({ viewport: { width: 1260, height: 812 }, locale: "zh-CN" });
page.setDefaultTimeout(11000);
const errors = [], external = [], layouts = [];
page.on("pageerror", e => errors.push(e.message));
await page.route("**/*", route => {
  const request = new URL(route.request().url());
  if (request.origin === base) return route.continue();
  external.push(request.origin);
  return route.abort();
});
const nav = view => page.locator('.nav-item[data-view="' + view + '"]');
const go = async view => {
  await nav(view).click();
  await page.locator("#" + view + "-view").waitFor({ state: "visible" });
  assert.equal(await page.locator(".nav-item[aria-current=page]").getAttribute("data-view"), view);
};
await page.addInitScript(() => {
  const theme = new URL(location.href).searchParams.get("atlasTheme");
  if (theme) localStorage.setItem("routedeck:test-fixture:theme-preview:v1", JSON.stringify({ theme, systemDark: theme === "dark" }));
});
const open = async (rows = 5, theme = "light") => {
  await page.goto(base + "/tests/fixtures/theme-preview.html?presentation=1&platform=macos&subscriptionScenario=table&localYaml=1&atlasRows=" + rows + "&atlasTheme=" + theme);
  assert.equal(await page.locator("html").getAttribute("data-edition"), "atlas");
  await page.locator(".atlas-find").waitFor();
  await page.waitForFunction(() => document.getElementById("overview-profile")?.textContent?.includes("日常主线"));
  await page.evaluate(() => document.fonts.ready);
  assert.equal(await page.locator("html").getAttribute("data-theme"), theme);
  const scene = await page.locator(".connection-card").first().evaluate(el => getComputedStyle(el, "::before").backgroundImage);
  assert.match(scene, theme === "light" ? /pass.*svg/ : /192843/i);
};
const shot = async name => {
  if (out) await page.locator("#app").screenshot({ path: join(out, name + ".png"), animations: "disabled" });
};
const check = async (view, tag) => {
  await go(view);
  const state = await page.evaluate(() => {
    const rect = e => e.getBoundingClientRect();
    const spill = e => e.scrollWidth - e.clientWidth;
    const scroller = document.getElementById("page-scroll");
    const outer = rect(scroller);
    return {
      width: innerWidth, height: innerHeight, view: document.documentElement.dataset.view,
      lang: document.documentElement.lang, theme: document.documentElement.dataset.theme,
      shell: spill(document.querySelector(".main-content")), scroll: spill(scroller),
      rail: spill(document.querySelector(".nav-list")),
      clipped: [...document.querySelectorAll(".topbar button, .nav-item, #page-scroll button, .subscription-row td")]
        .filter(e => rect(e).width && rect(e).height &&
          (rect(e).right > innerWidth + 3 || rect(e).left < -3 ||
            (scroller.contains(e) && (rect(e).right > outer.right + 2 || rect(e).left < outer.left - 2))))
        .map(e => e.id || e.className).slice(0, 3),
    };
  });
  layouts.push(state);
  if (tag) await shot(tag + "-" + view);
};
const clean = async () => {
  assert.equal(await page.locator("#fixture-network-mutation-count").textContent(), "0");
  assert.equal(await page.locator("#fixture-runtime-error-count").textContent(), "0");
};
try {
  await open();
  const views = await page.locator(".nav-item").evaluateAll(items => items.map(e => e.dataset.view));
  assert.equal(views.length, 11);
  const palette = page.locator("#atlas-jump"), query = page.locator("#atlas-query");
  await page.keyboard.press("Control+k");
  await query.waitFor();
  assert.equal(await page.locator("#atlas-options [role=option]").count(), 11);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.locator("#profiles-view").waitFor({ state: "visible" });
  assert.equal(await palette.isVisible(), false);
  await page.locator(".atlas-find").click();
  await query.fill("订阅");
  assert.equal(await page.locator("#atlas-options [role=option]").count(), 1);
  await query.evaluate(e => e.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true })));
  assert.equal(await palette.isVisible(), true);
  await query.press("Enter");
  await page.locator(".subscription-row").first().waitFor();
  assert.ok(await page.locator(".atlas-pages").isHidden());
  await page.locator("#subscriptions-add").click();
  await page.keyboard.press("Control+k");
  assert.ok(await palette.isHidden());
  assert.ok(await page.locator("dialog#managed-subscription-panel").isVisible());
  await page.keyboard.press("Escape");
  await page.locator(".atlas-find").click();
  await query.fill("nonexistent");
  assert.equal(await page.locator("#atlas-options [role=option]").count(), 0);
  await page.keyboard.press("Enter");
  assert.equal(await palette.isVisible(), true);
  await query.fill("");
  if (out) await page.screenshot({path:join(out,"palette.png")});
  await page.mouse.click(15, 20);
  assert.ok(await palette.isHidden());
  await page.keyboard.press("Control+k");
  await page.keyboard.press("Escape");
  assert.equal(await palette.isVisible(), false);
  console.log("OK search, keyboard activation, IME, empty search, outside click, Esc, modal exclusivity");
  for (const v of views) await check(v, "light");
  await clean();
  await open(1000);
  await go("subscriptions");
  const rows = page.locator(".subscription-row");
  const toolbar = page.locator(".atlas-pages");
  const search = toolbar.locator("input");
  const select = toolbar.locator("select");
  assert.equal(await rows.count(), 25);
  assert.equal(await select.locator("option").count(), 40);
  assert.equal(await page.locator(".subscription-more-body").count(), 0);
  await toolbar.locator("[data-page=next]").click();
  assert.equal(await rows.first().getAttribute("data-subscription-id"), "fixture-table-25");
  await toolbar.locator("[data-page=prev]").click();
  assert.equal(await rows.first().getAttribute("data-subscription-id"), "fixture-table-0");
  const ids = await page.evaluate(() => {
    const picker = document.querySelector(".atlas-pages select"), all = [];
    for (let i = 0; i < picker.options.length; i++) {
      picker.value = String(i);
      picker.dispatchEvent(new Event("change"));
      all.push(...Array.from(document.querySelectorAll(".subscription-row"), row => row.dataset.subscriptionId));
    }
    return all;
  });
  assert.deepEqual(ids, Array.from({ length: 1000 }, (_, i) => "fixture-table-" + i));
  assert.ok(await toolbar.locator("[data-page=next]").isDisabled());
  await search.fill("９９９");
  assert.equal(await rows.count(), 1);
  assert.equal(await rows.first().getAttribute("data-subscription-id"), "fixture-table-999");
  await rows.first().locator(".sub-more").click();
  assert.equal(await page.locator(".subscription-more-body").count(), 1);
  await page.keyboard.press("Escape");
  assert.equal(await page.locator(".subscription-more-body").count(), 0);
  await search.fill("nonexistent");
  assert.equal(await rows.count(), 0);
  await toolbar.locator("[data-page=current]").click();
  assert.equal(await search.inputValue(), "");
  assert.equal(await page.locator(".subscription-row:focus").getAttribute("data-subscription-id"), "fixture-table-1");
  await shot("library-1000");
  await clean();
  console.log("OK all 1,000 subscriptions in order in 40 windows, NFKC, detail mount, active item jump, no writes");
  await page.setViewportSize({ width: 900, height: 640 });
  await open(5, "dark");
  for (const v of views) await check(v, "small-dark");
  await clean();
  for (const { id } of languages) {
    await go("settings");
    const language = page.locator("#settings-language");
    await language.selectOption(id);
    await page.waitForFunction(id => document.documentElement.lang === id
      && !document.getElementById("settings-language").disabled, id);
    assert.equal(await language.inputValue(), id);
    for (const view of views) await check(view, null);
    await page.locator(".atlas-find").click();
    assert.equal(await page.locator("#atlas-options [role=option]").count(), 11);
    await page.keyboard.press("Escape");
    assert.ok(await palette.isHidden());
    await clean();
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(5, "purple");
  for (const v of views) await check(v, v === "overview" ? "iris" : null);
  const failures = layouts.filter(s => s.shell > 2 || s.scroll > 2 || s.rail > 2 || s.clipped.length);
  if (failures.length) console.log("overflow", JSON.stringify(failures.slice(0, 4)));
  console.log("layout checks", layouts.length, "overflows", failures.length);
  assert.equal(failures.length, 0);
  assert.deepEqual(errors, []);
  assert.deepEqual(external, []);
  await clean();
} finally {
  if (out) await writeFile(join(out, "checks.json"), JSON.stringify({ layouts, errors, external }, null, 2));
  await browser.close();
}
