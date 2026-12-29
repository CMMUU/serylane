// Synthetic manager benchmark, never invoke a live Tauri host. Run from a checkout
// of Atlas or 1e83366 with dependencies installed; see src-gpui/ATLAS.md.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build, preview } from "vite";

const playwright = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const engine = process.env.PLAYWRIGHT_ENGINE || "chromium";
assert.ok(["chromium", "webkit"].includes(engine));
assert.ok(engine === "chromium" || !process.argv.includes("--navigation"),
  "--navigation uses Chromium's performance counters");
const root = process.cwd();
const report = process.argv[2];
assert.ok(report, "Pass a new JSON file path for the report");
const outDir = await mkdtemp(join(tmpdir(), "serylane-ui-test-"));
// Older fixture has five rows. Inject the same in-memory data at build time
// without writing into that checkout or changing the old application code.
const stress = {
  name: "fixture-rows",
  enforce: "pre",
  transform(source, id) {
    if (!id.replaceAll("\\", "/").endsWith("/tests/fixtures/theme-preview.ts")) return;
    if (source.includes('previewQuery.get("atlasRows")')) return;
    const anchor = "activeProfileId = profiles[1].id;";
    assert.equal(source.split(anchor).length, 2);
    return source.replace(anchor, anchor + `
      const count = Math.min(1000, Math.trunc(Number(previewQuery.get("atlasRows"))));
      for (let i = 5; i < count; i++) {
        const row = profiles[i % 5];
        const copy = { ...row, id: "fixture-table-" + i, displayName: row.displayName + " · " + i };
        profiles.push(copy);
        subscriptionSamples.set(copy.id, subscriptionSamples.get(row.id)!);
      }`);
  },
};
const vite = {
  root, logLevel: "error",
  build: { outDir, emptyOutDir: true, rollupOptions: { input: join(root, "tests/fixtures/theme-preview.html") } },
};
function stats(samples) {
  const values = [...samples].sort((a, b) => a - b);
  return [0.5, 0.95, 1].map(q => Number(values[Math.ceil(values.length * q) - 1].toFixed(2)));
}
const errors = [], outside = [];
async function coldStart(browser, base, n) {
  const page = await browser.newPage({ viewport: { width: 1250, height: 800 }, locale: "zh-CN" });
  page.setDefaultTimeout(13000);
  await page.route("**/*", route => {
    const origin = new URL(route.request().url()).origin;
    if (origin === base) return route.continue();
    outside.push(origin);
    return route.abort();
  });
  page.on("pageerror", e => errors.push(e.message));
  await page.addInitScript(() => {
    localStorage.setItem("routedeck:test-fixture:theme-preview:v1", JSON.stringify({ theme: "light", systemDark: false }));
    new MutationObserver((_, observer) => {
      if (!document.querySelector(".nav-item") || !document.querySelector("#app:not([hidden])")) return;
      observer.disconnect();
      requestAnimationFrame(() => { window.atlasReady = performance.now(); });
    }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["hidden"] });
  });
  await page.goto(base + "/tests/fixtures/theme-preview.html?presentation=1&platform=macos&subscriptionScenario=table&localYaml=1&atlasRows=" + n);
  await page.waitForFunction(() => window.atlasReady && document.querySelector("#overview-profile")?.textContent?.includes("日常主线"));
  return page;
}
// Cycle visible navigation in the same isolated Chromium process. One animation
// frame is a scheduling landmark, not a measurement of compositor presentation.
async function navigation(page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  async function memory() {
    await cdp.send("HeapProfiler.collectGarbage");
    const { metrics } = await cdp.send("Performance.getMetrics");
    const values = Object.fromEntries(metrics.map(m => [m.name, m.value]));
    return { heap: values.JSHeapUsedSize, nodes: values.Nodes, listeners: values.JSEventListeners };
  }
  async function batch(rounds) {
    return page.evaluate(async loops => {
      const nav = [...document.querySelectorAll(".nav-item[data-view]")].filter(el => el.offsetWidth > 0);
      if (nav.length !== 11) throw Error("expected 11 manager views");
      const samples = [], longTasks = [];
      const observer = new PerformanceObserver(entries => {
        for (const task of entries.getEntries()) longTasks.push(task.duration);
      });
      observer.observe({ type: "longtask" });
      const draw = () => new Promise(resolve => requestAnimationFrame(resolve));
      try {
        for (let i = 0; i < loops; i++) {
          for (const button of nav) {
            const view = button.dataset.view;
            const t = performance.now();
            button.click();
            const dispatch = performance.now() - t;
            if (document.documentElement.dataset.view !== view || button.getAttribute("aria-current") !== "page") {
              throw Error("wrong current page: " + view);
            }
            await draw();
            const untilFrame = performance.now() - t;
            if (document.documentElement.dataset.view !== view || !document.getElementById(view + "-view")?.offsetWidth) {
              throw Error("page not visible: " + view);
            }
            samples.push({ view, dispatch, untilFrame });
          }
        }
        await draw();
        await draw();
      } finally {
        observer.disconnect();
      }
      return { samples, longTasks };
    }, rounds);
  }
  await batch(2);
  const initial = await memory();
  const first = await batch(10);
  const mid = await memory();
  const last = await batch(10);
  const end = await memory();
  const samples = [...first.samples, ...last.samples];
  const summary = Object.fromEntries(Array.from(new Set(samples.map(r => r.view)), view => {
    const rows = samples.filter(r => r.view === view);
    return [view, { dispatch: stats(rows.map(r => r.dispatch)), untilFrame: stats(rows.map(r => r.untilFrame)) }];
  }));
  assert.equal(samples.length, 220);
  assert.equal(await page.locator("#fixture-runtime-error-count").textContent(), "0");
  assert.equal(await page.locator("#fixture-network-mutation-count").textContent(), "0");
  return { initial, mid, end, samples, summary, longTasks: [...first.longTasks, ...last.longTasks] };
}

async function run(browser, base) {
  const startups = [], scenes = [];
  let js;
  for (let i = 0; i < 11; i++) {
    const page = await coldStart(browser, base, 5);
    const [ready, files] = await page.evaluate(() => [
      window.atlasReady, performance.getEntriesByType("resource")
        .filter(e => e.name.includes(".js")).map(e => [e.name.split("/").pop(), e.decodedBodySize]),
    ]);
    if (i > 0) startups.push(ready);
    js = files;
    await page.close();
  }
  console.log("initial-js", js.reduce((s, [, size]) => s + size, 0), "boot", stats(startups));
  for (const n of [5, 100, 1000]) {
    const page = await coldStart(browser, base, n);
    const times = await page.evaluate(async n => {
      const result = [];
      const draw = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      async function measure(view) {
        const button = document.querySelector('.nav-item[data-view="' + view + '"]');
        const t = performance.now();
        button.click();
        const dispatch = performance.now() - t;
        if (document.documentElement.dataset.view !== view) throw Error("wrong view after navigation");
        if (view === "subscriptions") {
          const rows = document.querySelectorAll(".subscription-row").length;
          const paged = document.querySelector(".atlas-pages:not([hidden])");
          if (paged ? Number(paged.dataset.total) !== n || rows !== Math.min(n, 25) : rows !== n) {
            throw Error("wrong rows " + rows + " of " + n);
          }
        }
        await draw();
        return [dispatch, performance.now() - t];
      }
      for (let i = 0; i < 12; i++) {
        result.push({ to: await measure("subscriptions"), from: await measure("overview") });
      }
      return result;
    }, n);
    const summary = Object.fromEntries(["to", "from"].map(k =>
      [k, [0, 1].map(column => stats(times.slice(2).map(row => row[k][column])))]));
    assert.equal(await page.locator("#fixture-network-mutation-count").textContent(), "0");
    console.log(n, "first", times[0].to.map(Math.round), JSON.stringify(summary));
    scenes.push({ n, times, stats: summary });
    await page.close();
  }
  const cycles = {};
  if (process.argv.includes("--navigation")) {
    for (const n of [5, 1000]) {
      const page = await coldStart(browser, base, n);
      const data = cycles[n] = await navigation(page);
      console.log(n, "navigation", data.summary.profiles, "long tasks", data.longTasks.length, "nodes", data.end.nodes);
      await page.close();
    }
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(outside, []);
  await writeFile(report, JSON.stringify({ engine, js, startups, scenes, cycles, errors, outside }, null, 2), { flag: "wx" });
}
let server, browser;
try {
  await build({ ...vite, plugins: [stress] });
  server = await preview({ ...vite, preview: { host: "127.0.0.1", port: 15713, strictPort: false, open: false } });
  browser = await playwright[engine].launch({
    executablePath: process.env.PLAYWRIGHT_EXECUTABLE || undefined, headless: true,
    args: engine === "chromium" ? ["--disable-background-networking", "--disable-sync", "--disable-component-update"] : [],
  });
  await run(browser, "http://127.0.0.1:" + server.httpServer.address().port);
} finally {
  await browser?.close();
  await server?.close();
  await rm(outDir, { recursive: true, force: true });
}
