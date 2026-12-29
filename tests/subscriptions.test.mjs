import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import ts from "typescript";

const read = (name) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");
const { synchronizedProfiles, newestSubscriptionStatus, subscriptionBytes, subscriptionDate, describeSubscriptionUsage, subscriptionRowMarkup, subscriptionTableMarkup, subscriptionUpdatedLabel, subscriptionRecommendationRanks } = await import(`data:text/javascript;base64,${Buffer.from(ts.transpileModule(read("subscription-cards.ts"), { compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.ESNext } }).outputText).toString("base64")}`);
const { subscriptionImportMarkup, describeSubscriptionImport } = await import(`data:text/javascript;base64,${Buffer.from(ts.transpileModule(read("subscription-import.ts"), { compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.ESNext } }).outputText).toString("base64")}`);
const now = Date.parse("2026-09-07T00:00:00Z");
const GiB = 1024 ** 3;
const sample = (changes = {}) => ({ uploadBytes: 2 * GiB, downloadBytes: 28 * GiB, totalBytes: 100 * GiB, expiresAt: Date.parse("2026-10-07T00:00:00Z") / 1000, ...changes });
const subscription = () => ({ profile: { id: "fixture-only", displayName: "测试订阅", source: { type: "remote_subscription", host: "example.test" }, routingMode: "rule", openaiPolicy: { enabled: false, selectedNodes: [], autoMaintain: false } }, summary: { nodeCount: 12, proxyProviderCount: 2 }, revisionCount: 3, latestFetchedAt: "2026-09-05T00:00:00Z", latestMetadata: { bytes: 4096 }, latestValidation: { valid: true }, active: true, status: { checkedAt: "2026-09-07T00:00:00Z", lastError: null, usage: sample(), usageUpdatedAt: "2026-09-07T00:00:00Z" } });

test("subscription AI ranks use comparable quality and a near-tie backup, independent of activation", () => {
  const record = (id, qualityScore, independentBackup, score) => {
    const entry = subscription();
    entry.profile.id = id;
    entry.profile.openaiPolicy = { enabled: true, benchmarkVersion: 2, selectedNodes: [{ qualityScore, score }], independentBackup };
    return entry;
  };
  const primary = record("primary", 96, false, 100);
  const backup = { ...record("backup", 94, true, 78), active: false };
  const weaker = record("weaker", 91, true, 99);
  const expired = record("expired", 100, true, 100);
  expired.status.usage.expiresAt = now / 1000;
  const legacy = record("legacy", 100, true, 100);
  legacy.profile.openaiPolicy.benchmarkVersion = 1;
  assert.deepEqual([...subscriptionRecommendationRanks([primary, weaker, backup, expired, legacy], now)], [["backup", 1], ["primary", 2], ["weaker", 3]]);
  const html = subscriptionRowMarkup(backup, null, now, false, 1);
  assert.match(html, /AI 推荐第 1 名"[^>]*>1\.<\/span><span class="subscription-name"[^>]*>测试订阅/);
  assert.match(html, /上次筛选 AI 推荐第 1 名/);
  assert.match(html, /data-subscription-action="activate"[^>]*>选用/);
  assert.doesNotMatch(html, /aria-current/);
});

test("provider upload plus download produce quota and remaining, not response bytes", () => {
  const result = describeSubscriptionUsage(sample(), now);
  assert.equal(result.used, 30 * GiB); assert.equal(result.remaining, 70 * GiB);
  assert.equal(result.progress, 30); assert.equal(result.expired, false);
  const card = subscriptionRowMarkup(subscription(), null, now);
  assert.match(card, /30 GiB/); assert.match(card, /100 GiB/); assert.match(card, /4 KiB · 3 个版本/);
});
test("zero is a real usage value while missing, negative and unsafe numbers stay unknown", () => {
  assert.equal(subscriptionBytes(0), "0 B"); assert.equal(subscriptionBytes(undefined), "—");
  for (const value of [null, -1, NaN, Infinity, "1024", Number.MAX_SAFE_INTEGER + 1]) assert.equal(subscriptionBytes(value), "—");
  assert.equal(describeSubscriptionUsage(sample({ uploadBytes: 0, downloadBytes: 0 }), now).progress, 0);
  assert.equal(describeSubscriptionUsage(sample({ downloadBytes: null }), now).used, null);
});
test("used / total quota is compact and periodic observations cannot apply or switch configuration", () => {
  const card = subscriptionRowMarkup(subscription(), null, now);
  assert.match(card, /剩余 70 GiB/);
  assert.match(card, /已用 <strong>30 GiB<\/strong> \/ 100 GiB/);
  assert.match(card, /每 5 分钟直接检查订阅用量/);
  const poller = readFileSync(new URL('../src-tauri/src/subscription_quota.rs', import.meta.url), 'utf8');
  assert.match(poller, /POLL_SECONDS: i64 = 300/);
  assert.match(poller, /fetch_usage/);
  assert.doesNotMatch(poller, /activate_profile|refresh_profile|start_runtime|save_revision|apply_configuration/);
});
test("unknown or zero allowance never claims unlimited nor draws a made-up percentage", () => {
  for (const totalBytes of [null, 0]) {
    const record = subscription(); record.status.usage.totalBytes = totalBytes;
    const result = describeSubscriptionUsage(record.status.usage, now);
    assert.equal(result.percent, null); assert.equal(result.remaining, null);
    const card = subscriptionRowMarkup(record, null, now);
    assert.doesNotMatch(card, /role="progressbar"|不限量|无限/); assert.match(card, /额度未提供/);
  }
});
test("over-quota usage remains truthful but graphical progress and remaining are bounded", () => {
  const result = describeSubscriptionUsage(sample({ downloadBytes: 120 * GiB }), now);
  assert.equal(result.percent, 122); assert.equal(result.progress, 100); assert.equal(result.remaining, 0); assert.equal(result.exhausted, true);
});
test("expiry uses Unix seconds, zero is unknown, and exact expiration is expired", () => {
  assert.equal(describeSubscriptionUsage(sample({ expiresAt: now / 1000 }), now).expired, true);
  for (const expiresAt of [null, 0, -1, Number.MAX_SAFE_INTEGER]) assert.equal(describeSubscriptionUsage(sample({ expiresAt }), now).expires, "服务商未提供有效时间");
  assert.equal(subscriptionDate("invalid"), "尚未记录");
});
test("checked-at and usage sample time remain distinct after a metadata-less refresh", () => {
  const record = subscription(); record.status.usageUpdatedAt = "2026-09-01T00:00:00Z";
  const card = subscriptionRowMarkup(record, null, now);
  assert.match(card, /本次检查未获取新用量，保留上次采样/);
  assert.match(card, /最近用量检查/); assert.match(card, /用量采样/);
});
test("a newer configuration observation does not make an unchanged quota sample appear stale", () => {
  const record = subscription();
  record.status.checkedAt = "2026-09-08T00:00:00Z";
  record.status.config = { checkedAt: record.status.checkedAt, lastError: null };
  record.status.quota = { checkedAt: record.status.usageUpdatedAt, lastError: null };
  const card = subscriptionRowMarkup(record, null, now);
  assert.doesNotMatch(card, /用量沿用上次采样|本次检查未获取新用量/);
  record.status.quota.checkedAt = record.status.checkedAt;
  assert.match(subscriptionRowMarkup(record, null, now), /用量沿用上次采样/);
});
test("historical profiles without usage stay unknown rather than borrowing response bytes", () => {
  const record = subscription(); delete record.status;
  const card = subscriptionRowMarkup(record, null, now);
  assert.match(card, /流量信息未提供/); assert.doesNotMatch(card, /role="progressbar"/);
  assert.match(card, /刷新订阅以获取用量/);
});
test("current configuration nodes and provider counts are not advertised as usable nodes", () => {
  const card = subscriptionRowMarkup(subscription(), null, now);
  assert.match(card, /12 节点 · 2 提供器/); assert.doesNotMatch(card, /14 个可用|连接成功|健康|无限/);
  assert.match(card, /已选用/); assert.match(card, /配置校验通过/);
});
test("host/name/id and error content are escaped; no remote thumbnails or fake subscription URL", () => {
  const record = subscription(); record.profile.displayName = '<img src=x onerror="alert(1)">'; record.profile.id = '" onclick="bad';
  record.profile.source.host = '<script>bad</script>'; record.status.lastError = '<b>HTTP 403</b>';
  const card = subscriptionRowMarkup(record, null, now);
  assert.doesNotMatch(card, /<img|<script| onclick="|https:\/\/|token=/);
  assert.match(card, /&lt;img/); assert.match(card, /上次订阅检查未完成 · &lt;b&gt;HTTP 403/);
});
test("all real subscription actions remain available and selecting an active profile is disabled", () => {
  const card = subscriptionRowMarkup(subscription(), null, now);
  for (const action of ["refresh", "activate", "versions", "delete", "openai-generate"]) assert.match(card, new RegExp(`data-subscription-action="${action}"`));
  assert.match(card, /data-subscription-action="activate"[^>]*disabled/);
  assert.match(card, /aria-expanded="false" aria-controls="sub-details-fixture-only"/);
  const main = read("main.ts"); assert.match(main, /停止并删除当前配置/); assert.doesNotMatch(main, /请先激活其他订阅后再删除/); assert.match(main, /deleteProfileConfirmed/);
});
test("running disaster recovery generation keeps cancel action and blocks competing generation", () => {
  const task = { profileId: "fixture-only", running: true, completed: 1, total: 3 };
  assert.match(subscriptionRowMarkup(subscription(), task, now), /data-subscription-action="openai-cancel"/);
  assert.match(subscriptionRowMarkup(subscription(), { ...task, profileId: "other" }, now), /data-subscription-action="openai-generate"[^>]*disabled/);
});
test("native table uses glass tokens, readable type and responsive columns without tiny labels", () => {
  const css = read("subscription-cards.css");
  assert.match(css, /\.subscription-table[^}]+table-layout: fixed/); assert.doesNotMatch(css, /\.subscription-manager-list\s*\{[^}]*repeat\(2/); assert.match(css, /@container subscriptions/);
  assert.match(css, /prefers-reduced-transparency/); assert.match(css, /forced-colors/);
  assert.doesNotMatch(css, /font-size:\s*(?:[0-9]|1[012])px/);
});

test("one remote subscription form and one add entry; overview only navigates and local YAML stays", () => {
  const main = read("main.ts");
  assert.doesNotMatch(main, /quick-subscription|quick-url|id="subscription-form"|id="subscription-url"|新增远程订阅/);
  assert.equal((subscriptionImportMarkup.match(/<form\b/g) ?? []).length, 1);
  assert.equal((main.match(/id="subscriptions-add"/g) ?? []).length, 1);
  assert.match(main, /#overview-go-subscriptions.*navigate\("subscriptions"\)/);
  assert.match(main, /id="yaml-file"/); assert.match(main, /id="create-inline"/);
  assert.match(subscriptionImportMarkup, /<dialog[^>]*id="managed-subscription-panel"[^>]*aria-labelledby="managed-subscription-title"/);
  assert.match(subscriptionImportMarkup, /<details class="subscription-import-advanced"><summary>(?:<!--i18n:[a-z0-9-]+-->)?高级选项/);
  assert.match(subscriptionImportMarkup, /id="managed-subscription-activate" type="checkbox" \/>/);
  assert.match(read("api.ts"), /activateAfterImport = false/);
  assert.match(read("subscription-cards.css"), /#managed-subscription-panel:not\(\[open\]\)[^{]+\{ display: none; \}/);
});

const importResult = (changes = {}) => ({ profile: { id: "new-fixture" }, updated: true, created: true, activated: false, openAiGeneration: "not_requested", openAiError: null, observationError: null, ...changes });
test("import messages distinguish saving, explicit selection, duplicates and independent generation failures", () => {
  assert.match(describeSubscriptionImport(importResult()).text, /未切换当前配置/);
  assert.match(describeSubscriptionImport(importResult({ activated: true })).text, /添加并选用/);
  assert.match(describeSubscriptionImport(importResult({ created: false })).text, /未重复添加，也未更改/);
  assert.match(describeSubscriptionImport(importResult({ created: false, activated: true })).text, /未重新获取/);
  assert.match(describeSubscriptionImport(importResult({ openAiGeneration: "started" })).text, /任务已提交/);
  const failed = describeSubscriptionImport(importResult({ openAiGeneration: "failed", openAiError: "busy" }));
  assert.equal(failed.warning, true); assert.match(failed.text, /订阅已添加.*未能开始：busy/);
  assert.doesNotMatch(failed.text, /订阅添加失败|连接成功|正在筛选/);
  for (const openAiGeneration of ["not_requested", "started", "failed"]) {
    const observation = describeSubscriptionImport(importResult({ observationError: "检查记录未保存，请刷新列表后重试检查。", openAiGeneration }));
    assert.equal(observation.warning, true);
    assert.match(observation.text, /订阅已添加.*检查记录未保存/);
    assert.doesNotMatch(observation.text, /订阅添加失败/);
  }
});

const apiSource = ts.createSourceFile("api.ts", read("api.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
const errorDeclaration = apiSource.statements.find(n => ts.isFunctionDeclaration(n) && n.name?.text === "errorMessage");
const localeFixture = {
  setLocalizedText: (node, text) => { node.textContent = text ?? ""; },
  setPlainText: (node, text, fallback) => { node.textContent = text ?? fallback; },
  sourceText: node => node.textContent ?? "",
};
const errorContext = vm.createContext({});
vm.runInContext(ts.transpileModule(errorDeclaration.getText(apiSource).replace("export ", ""), { compilerOptions: {target: ts.ScriptTarget.ES2020} }).outputText, errorContext);
const realErrorMessage = errorContext.errorMessage;

function importControllerFixture(options = {}) {
  const source = ts.createSourceFile("main.ts", read("main.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const declaration = source.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "createSubscription");
  assert.ok(declaration);
  const elements = new Map();
  const element = id => {
    if (!elements.has(id)) elements.set(id, { textContent: "", value: "draft", hidden: false, disabled: false, className: "", setAttribute() {} });
    return elements.get(id);
  };
  const calls = [], notices = [];
  element("#managed-subscription-form").reset = () => { element("#managed-subscription-url").value = ""; calls.push("reset"); };
  const card = { dataset: { subscriptionId: "new-fixture" }, focus() { calls.push("focus"); }, scrollIntoView() { calls.push("scroll"); } };
  class FixtureElement {}
  const listeners = new Map();
  element("#managed-subscription-form").querySelector = () => null;
  element("#managed-subscription-panel").open = options.view !== "overview";
  const context = vm.createContext({ ...localeFixture,
    $, console, Array, Error, HTMLElement: FixtureElement, viewNavigationRevision: 0,
    subscriptionImporting: false, subscriptionDraftInitialized: true, subscriptionImportRevision: 0, subscriptionDialogRevision: 1,
    renderSubscriptionImportVisibility() {},
    subscriptionWindow: options.paged ? { reveal: index => calls.push(["reveal", index]) } : null,
    highlightedSubscriptionId: null, store: { view: options.view ?? "subscriptions",
      subscriptions: options.paged ? Array.from({length: 53}, (_,i) => ({profile: {id: i === 52 ? "new-fixture" : "row-" + i}})) : [] },
    describeSubscriptionImport, errorMessage: realErrorMessage,
    runSubscriptionTask: (_operation, invoke) => invoke("fixture-task", { path: "follow_core" }),
    api: { createSubscriptionProfile: async (...args) => { calls.push(args); if (options.wait) await options.wait; if (options.failure) throw typeof options.failure === "string" ? new Error(options.failure) : options.failure; return options.result ?? importResult(); } },
    refreshBase: async () => { calls.push("refresh"); if (options.refreshWait) await options.refreshWait; if (options.refreshFailure) throw new Error("refresh failed"); return options.refreshApplied !== false; },
    closeSubscriptionForm: () => {
      if (!element("#managed-subscription-panel").open) return;
      element("#managed-subscription-panel").open = false; context.subscriptionDialogRevision++; calls.push("close");
    },
    toast: (text, tone) => notices.push({ text, tone }),
    document: { querySelectorAll: () => options.missingCard ? [] : [card], addEventListener: (key, listener) => listeners.set(key, listener), removeEventListener: key => listeners.delete(key) },
  });
  function $(id) { return element(id); }
  vm.runInContext(ts.transpileModule(declaration.getText(source), { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText, context);
  return { context, element, calls, notices, moveFocus: () => listeners.get("focusin")?.({ target: new FixtureElement() }), submit: (activate = false) => context.createSubscription("fixture", "https://new.example.invalid/subscription", "clash.meta", true, activate) };
}
test("actual import controller transmits explicit false/true, resets only on success and focuses its card", async () => {
  for (const activate of [false, true]) {
    const f = importControllerFixture({ result: importResult({ activated: activate }) });
    await f.submit(activate);
    assert.equal(f.calls[0][4], activate);
    assert.equal(f.element("#managed-subscription-url").value, "");
    assert.ok(f.calls.includes("close")); assert.ok(f.calls.includes("focus"));
    assert.equal(f.context.subscriptionImporting, false);
    assert.equal(f.element("#managed-subscription-fields").disabled, false);
  }
});
test("a successful paged import reveals the exact item, but never steals focus after a user action", async () => {
  const f = importControllerFixture({paged: true});
  await f.submit();
  assert.ok(f.calls.some(c => c[0] === "reveal" && c[1] === 52));
  assert.ok(f.calls.includes("focus"));
  let finish;
  const g = importControllerFixture({paged: true, missingCard: true, refreshWait: new Promise(r=>{finish=r;})});
  const result = g.submit();
  await new Promise(resolve => setImmediate(resolve));
  g.moveFocus(); finish(); await result;
  assert.ok(!g.calls.includes("focus") && !g.calls.some(c => c[0] === "reveal"));
  assert.doesNotMatch(g.element("#subscriptions-feedback").textContent, /列表状态未能刷新/);
});
test("HTTP 403 keeps the draft, displays the actual error and permits retry", async () => {
  const f = importControllerFixture({ failure: "SUBSCRIPTION_ERROR: HTTP 403" });
  await f.submit();
  assert.equal(f.element("#managed-subscription-url").value, "draft");
  assert.equal(f.context.subscriptionDraftInitialized, true);
  assert.match(f.element("#managed-subscription-import-status").textContent, /HTTP 403/);
  assert.equal(f.calls.includes("close"), false); assert.equal(f.context.subscriptionImporting, false);
  assert.equal(f.element("#managed-subscription-fields").disabled, false);
});
test("double submission is ignored while fields are locked; selection input cannot change midflight", async () => {
  let complete; const wait = new Promise(resolve => { complete = resolve; });
  const f = importControllerFixture({ wait });
  const pending = f.submit(false);
  assert.equal(f.element("#managed-subscription-fields").disabled, true);
  assert.equal(f.element("#subscriptions-add").disabled, false);
  f.context.closeSubscriptionForm();
  assert.equal(f.element("#managed-subscription-url").value, "draft");
  await f.submit(true);
  assert.equal(f.calls.filter(Array.isArray).length, 1);
  complete(); await pending;
  assert.equal(f.calls[0][4], false);
});
test("post-save refresh failures never call the completed import a failure or retain a resubmittable URL", async () => {
  for (const options of [{ refreshFailure: true }, { missingCard: true }, { refreshApplied: false }, { refreshApplied: false, result: importResult({ created: false }) }]) {
    const f = importControllerFixture(options); await f.submit();
    assert.equal(f.element("#managed-subscription-url").value, "");
    assert.match(f.element("#subscriptions-feedback").textContent, /(?:订阅已添加|该订阅已存在).*无需重复添加/);
    assert.equal(f.notices.some(notice => notice.tone === "error"), false);
  }
});
test("closing or navigating during import never steals focus when it completes", async () => {
  for (const dismiss of [f => { f.context.viewNavigationRevision += 2; }, f => f.context.closeSubscriptionForm()]) {
    let complete; const wait = new Promise(resolve => { complete = resolve; });
    const f = importControllerFixture({ wait }); const pending = f.submit();
    dismiss(f); complete(); await pending;
    assert.equal(f.calls.includes("focus"), false);
    assert.equal(f.element("#managed-subscription-url").value, "");
  }
});

test("a new dialog opened while the old saved import refreshes is not closed or focused over", async () => {
  let finish; const refreshWait = new Promise(resolve => { finish = resolve; });
  const f = importControllerFixture({ refreshWait }); const pending = f.submit();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.context.subscriptionImporting, false);
  assert.equal(f.element("#managed-subscription-url").value, "");
  f.context.subscriptionDialogRevision++;
  f.element("#managed-subscription-panel").open = true;
  f.element("#managed-subscription-url").value = "new draft";
  f.moveFocus(); finish(); await pending;
  assert.equal(f.element("#managed-subscription-panel").open, true);
  assert.equal(f.element("#managed-subscription-url").value, "new draft");
  assert.equal(f.calls.includes("focus"), false);
});

test("default selection requires an authoritative empty active profile; reopening never overwrites a draft", () => {
  const source = ts.createSourceFile("main.ts", read("main.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const declarations = source.statements.filter(node => ts.isFunctionDeclaration(node) && ["openSubscriptionForm", "closeSubscriptionForm"].includes(node.name?.text));
  for (const [appInfo, activeProfile, expected] of [[null, null, false], [{}, null, true], [{}, { profile: {} }, false]]) {
    const checkbox = { checked: false };
    const panel = { open: false, showModal() { this.open = true; }, close() { this.open = false; } };
    const inputs = { "#managed-subscription-activate": checkbox, "#managed-subscription-panel": panel, "#subscription-download-path": { selectedOptions: [] } };
    const focused = [];
    const context = vm.createContext({ ...localeFixture, Boolean, subscriptionImporting: false, subscriptionDraftInitialized: false, subscriptionDialogRevision: 0,
      subscriptionActivationExplicit: false, subscriptionActivationReconciled: false,
      store: { appInfo, activeProfile, view: "subscriptions" }, renderSubscriptionActivationHint() {},
      syncModalScrollLock() {}, renderSubscriptionImportVisibility() {},
      $: id => inputs[id] ?? { focus() { focused.push(id); } } });
    vm.runInContext(ts.transpileModule(declarations.map(d => d.getText(source)).join("\n"), { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText, context);
    context.openSubscriptionForm();
    assert.equal(checkbox.checked, expected); assert.equal(panel.open, true);
    assert.equal(focused.at(-1), "#managed-subscription-url");
    checkbox.checked = !expected;
    context.closeSubscriptionForm();
    assert.equal(panel.open, false); assert.equal(focused.at(-1), "#subscriptions-add");
    context.subscriptionImporting = true;
    context.openSubscriptionForm();
    assert.equal(panel.open, true); assert.equal(checkbox.checked, !expected);
    assert.equal(focused.at(-1), "#managed-subscription-cancel");
  }
});
test("a stale auto-activation default does not replace a newly active profile; explicit choice survives", () => {
  const source = ts.createSourceFile("main.ts", read("main.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const declaration = source.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "renderSubscriptionActivationHint");
  const checkbox = { checked: true }, hint = { textContent: "" };
  const context = vm.createContext({ ...localeFixture,
    subscriptionImporting: false, subscriptionActivationExplicit: false, subscriptionActivationReconciled: false,
    store: { activeProfile: { profile: { id: "new-current" } }, runtime: { phase: "running" } },
    $: selector => selector === "#managed-subscription-activate" ? checkbox : hint,
  });
  vm.runInContext(ts.transpileModule(declaration.getText(source), { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText, context);
  context.renderSubscriptionActivationHint();
  assert.equal(checkbox.checked, false);
  assert.match(hint.textContent, /未自动选用/);
  checkbox.checked = true;
  context.subscriptionActivationExplicit = true;
  context.renderSubscriptionActivationHint();
  assert.equal(checkbox.checked, true);
  assert.match(hint.textContent, /切换运行中的配置/);
});

test("a late cancel outcome cannot change a newer task's shared modal button", async () => {
  const source = ts.createSourceFile("main.ts", read("main.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const declaration = source.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "cancelSubscriptionTask");
  for (const rejection of [false, true]) {
    let deliver;
    const notices = [], calls = [];
    const context = vm.createContext({ ...localeFixture,
      subscriptionCancellationPending: new Set(), subscriptionImportTaskId: "old",
      subscriptionTasks: new Map([["old", { canCancel: true }], ["new", { canCancel: false }]]),
      toast: (...args) => notices.push(args),
      api: { cancelSubscriptionTask: id => { calls.push(id); return new Promise((ok, bad) => { deliver = () => rejection ? bad(new Error("fixture")) : ok(true); }); } },
    });
    vm.runInContext(ts.transpileModule(declaration.getText(source), { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText, context);
    const button = { id: "managed-subscription-abort", disabled: false, textContent: "取消添加" };
    const pending = context.cancelSubscriptionTask("old", button);
    await context.cancelSubscriptionTask("old", button);
    assert.deepEqual(calls, ["old"]);
    context.subscriptionImportTaskId = "new";
    button.textContent = "正在完成…";
    deliver(); await pending;
    assert.equal(button.disabled, true);
    assert.equal(button.textContent, "正在完成…");
    assert.deepEqual(notices, []);
  }
});

test("generation failure stays a saved-subscription warning and does not steal focus after navigation", async () => {
  const f = importControllerFixture({ view: "overview", result: importResult({ openAiGeneration: "failed", openAiError: "task busy" }) });
  await f.submit();
  assert.equal(f.calls.includes("focus"), false);
  assert.match(f.element("#subscriptions-feedback").textContent, /订阅已添加.*task busy/);
  assert.equal(f.element("#subscriptions-feedback").className, "subscription-feedback is-warning");
  assert.equal(f.notices[0].tone, "info");
});

test("a late full list read never overwrites a newer quota observation", () => {
  const old = {checkedAt: "2026-09-20T00:00:00Z", usage: sample()};
  const fresh = {checkedAt: "2026-09-20T00:05:00Z", usage: sample({downloadBytes: 35 * GiB})};
  assert.equal(newestSubscriptionStatus(fresh, old), fresh);
  assert.equal(newestSubscriptionStatus(old, fresh), fresh);
  assert.equal(newestSubscriptionStatus(fresh, null), fresh);
  assert.equal(newestSubscriptionStatus(null, fresh), fresh);
});

test("real subscription DTO preserves the friendly cause through the import controller", async () => {
  for (const [title, description] of [["获取订阅超时", "服务商未在等待时间内完成响应。"], ["订阅服务拒绝了请求", "请核对客户端标识后重试。"]]) {
    const f = importControllerFixture({failure: {code: "SUBSCRIPTION_ERROR", stage: "subscription", message: "private technical detail", retryable: true, userMessage: {title, description, action: "subscriptions", details: ""}}});
    await f.submit();
    assert.match(f.element("#managed-subscription-import-status").textContent, new RegExp(title));
    assert.equal(f.element("#managed-subscription-url").value, "draft");
    assert.doesNotMatch(f.element("#managed-subscription-import-status").textContent, /private technical detail/);
  }
});
test("compact row folds secondary facts but retains visible failure and expiry", () => {
  const card = subscriptionRowMarkup(subscription(), null, now);
  const [compact, more] = card.split('<div class="subscription-more-body">');
  assert.doesNotMatch(compact, /每 5 分钟|上传|下载|配置校验通过|最近用量检查/);
  assert.match(more, /每 5 分钟|上传|配置校验通过/);
  assert.match(compact, /class="sub-expiry-col">[^<]+<\/td><td class="sub-updated-col">[^<]+<\/td>/);
  const record = subscription(); record.status.lastError = "连接失败";
  const [failureSummary, failureDetails] = subscriptionRowMarkup(record, null, now).split('<div class="subscription-more-body">');
  assert.match(failureSummary, /上次订阅检查未完成/);
  assert.doesNotMatch(failureSummary, /连接失败/);
  assert.match(failureDetails, /连接失败/);
});
test("expanded state survives a refresh with the same keyed row and disclosure", () => {
  assert.match(subscriptionRowMarkup(subscription(), null, now, false, undefined, true), /aria-expanded="true" aria-controls="sub-details-fixture-only"/);
  assert.match(subscriptionRowMarkup(subscription(), null, now), /tabindex="0"/);
  const main = read("main.ts");
  assert.match(main, /expanded\.has\(subscription\.profile\.id\)/);
  assert.doesNotMatch(main, /details\.open = expanded\.has/);
});

test("configuration remote records follow subscriptions while local YAML remains separate", () => {
  const remote = {id:"remote", displayName:"new", source:{type:"remote_subscription"}};
  const local = {id:"local", source:{type:"inline"}};
  assert.deepEqual(synchronizedProfiles([{...remote, displayName:"stale"}, {id:"deleted",source:{type:"remote_subscription"}}, local], [{profile:remote}]), [remote,local]);
  assert.deepEqual(synchronizedProfiles([remote,local], []), [local]);
});
test('only actual selected row is current, independent of order or import focus',()=>{
 const rows=[0,1,2].map(i=>({...subscription(),profile:{...subscription().profile,id:`p${i}`},active:i===1}));
 for(const order of [rows,[...rows].reverse()]){
  const cards=order.map(s=>subscriptionRowMarkup(s,null,now));
  assert.equal(cards.filter(c=>c.includes('aria-current="true"')).length,1);
  assert.match(cards[order.findIndex(s=>s.profile.id==='p1')],/is-active/);
  for(const [index,card] of cards.entries())if(order[index].profile.id!=='p1')assert.doesNotMatch(card,/is-active|aria-current="true"/);
 }
 assert.doesNotMatch(subscriptionRowMarkup({...subscription(),active:false},null,now),/is-active/);
 assert.doesNotMatch(read('main.ts'),/highlightedSubscriptionId|is-imported/);
 assert.match(read('main.ts'),/active: subscription.profile.id === store.activeProfile\?\.profile.id/);
 assert.match(read('subscription-cards.css'),/\.subscription-row\.is-active/);
});


test("configuration failure survives later quota success and stale full-list snapshots", () => {
  const record=subscription();
  record.status={...record.status,config:{requestStartedAt:"2026-10-26T01:00:00Z",checkedAt:"2026-10-26T01:00:15Z",lastError:"订阅请求超时",path:"serylane",attempts:2,elapsedMs:14662},quota:{checkedAt:"2026-10-26T01:05:00Z",lastError:null}};
  const html=subscriptionRowMarkup(record,null,now);
  assert.match(html,/订阅配置更新未完成/);assert.match(html,/经 Serylane 当前核心/);assert.match(html,/已请求 2 次/);assert.match(html,/14.7 秒/);assert.doesNotMatch(html,/用量信息暂未更新/);
  const merged=newestSubscriptionStatus(record.status,{...record.status,config:{checkedAt:"2026-10-26T00:00:00Z",lastError:null},quota:{checkedAt:"2026-10-26T01:06:00Z",lastError:"用量超时"}});
  assert.equal(merged.config.lastError,"订阅请求超时");assert.equal(merged.quota.lastError,"用量超时");
});
test("quota failure is not labelled a failed configuration refresh; both can be shown", () => {
  const record=subscription(); record.status.quota={checkedAt:"2026-10-26T01:00:00Z",lastError:"超时"};
  let html=subscriptionRowMarkup(record,null,now);assert.match(html,/用量信息暂未更新/);assert.doesNotMatch(html,/订阅配置更新未完成|刷新失败/);
  record.status.config={checkedAt:"2026-10-26T01:00:00Z",lastError:"配置更新超时"};html=subscriptionRowMarkup(record,null,now);assert.match(html,/用量信息暂未更新/);assert.match(html,/订阅配置更新未完成/);
});

test("legacy unclassified failure survives a quota success until a new config check",()=>{
 const record=subscription();record.status.legacyLastError="旧记录超时";record.status.quota={checkedAt:"2026-10-26T00:00:00Z",lastError:null};
 assert.match(subscriptionRowMarkup(record,null,now),/旧记录超时/);
 record.status.config={checkedAt:"2026-10-26T00:01:00Z",lastError:null};assert.doesNotMatch(subscriptionRowMarkup(record,null,now),/旧记录超时/);
});

test("subscriptions render one six-column table with accessible controls and stable ownership", () => {
  const row = subscriptionRowMarkup(subscription(), null, now);
  const html = subscriptionTableMarkup(row);
  assert.equal((html.match(/<th scope="col"/g) ?? []).length, 6);
  assert.equal((html.match(/<th scope="row"/g) ?? []).length, 1);
  assert.match(html, /<tbody data-render-key="sub:fixture-only" data-subscription-group="fixture-only">/);
  assert.match(row, /aria-controls="sub-details-fixture-only"/);
  assert.match(row, /class="sub-details-row" id="sub-details-fixture-only" hidden/);
  assert.match(row, /data-subscription-action="refresh"[^>]*aria-label="[^"]+"/);
  assert.match(row, /data-subscription-action="more"[^>]*aria-label="[^"]+"/);
  assert.match(row, />30 \/ 100 GiB</);
  assert.match(row, />30%<\/span>/);
  const open = subscriptionRowMarkup(subscription(), null, now, false, undefined, true);
  assert.match(open, /class="sub-details-row" id="sub-details-fixture-only">/);
  const busy = subscriptionRowMarkup(subscription(), null, now, true);
  assert.match(busy, /data-subscription-action="refresh"[^>]*aria-disabled="true"[^>]*aria-busy="true"/);
  const waiting = subscriptionRowMarkup({...subscription(),active:false}, null, now, false, undefined, false, "fixture-only");
  assert.match(waiting, /data-subscription-action="activate"[^>]*aria-busy="true"/);
});

test("unknown, zero, overage and maintenance keep their real meanings in the compact row", () => {
  const r = subscription(); r.summary = null; delete r.status; r.profile.openaiPolicy.autoMaintain = true;
  const compact = () => subscriptionRowMarkup(r, null, now).split('<tr class="sub-details-row"')[0];
  assert.match(compact(), /自动维护/); assert.match(compact(), /class="sub-nodes-col">—</);
  assert.match(compact(), /class="sub-allowance">未提供</); assert.doesNotMatch(compact(), /role="progressbar"|0%/);
  r.status = {usage:sample({uploadBytes:0,downloadBytes:0})};
  assert.match(compact(), /0 B \/ 100 GiB/); assert.match(compact(), />0%<\/span>/);
  r.status.usage = sample({downloadBytes:120*GiB});
  assert.match(compact(), />122%<\/span>/); assert.match(compact(), /aria-valuenow="100.00"/);
  assert.match(compact(), /额度已用尽/);
  assert.match(subscriptionUpdatedLabel("invalid",now), /尚未记录/);
  const ref = new Date(2026,11,2,12).getTime();
  assert.match(subscriptionUpdatedLabel(new Date(2026,11,2,9,42).toISOString(),ref), /今天 09:42/);
  assert.match(subscriptionUpdatedLabel(new Date(2026,11,1,21,18).toISOString(),ref), /昨天 21:18/);
});

test("selection is single-flight, never optimistic, and only confirmed by a fresh read of the same ID", async () => {
  const source = ts.createSourceFile("main.ts", read("main.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const fn = source.statements.find(s => ts.isFunctionDeclaration(s) && s.name?.text === "handleSubscriptionAction");
  const code = ts.transpileModule(fn.getText(source), { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText;
  for (const outcome of ["confirmed", "mismatch", "unread", "rejected"]) {
    let finish, calls = 0, reads = 0;
    const notices = [], profile = id => ({profile: {id}});
    const ctx = vm.createContext({ ...localeFixture, subscriptionActivating: null, subscriptionRefreshing: new Set(),
      runtimeMutationRevision: 10, store: { activeProfile: profile("old") }, renderSubscriptions() {},
      action: async (_message, f) => f(), api: { activateProfile: () => { calls++; return new Promise(r => {finish = r;}); } },
      refreshBase: async () => { reads++; if (outcome === "confirmed") ctx.store.activeProfile = profile("new"); return outcome !== "unread"; },
      toast: (...v) => notices.push(v), message: () => undefined,
    });
    vm.runInContext(code, ctx);
    const click = id => ctx.handleSubscriptionAction({dataset: {profileId:id, subscriptionAction:"activate"}});
    await click("old");
    const work = click("new");
    await Promise.all([click("new"),click("other")]);
    assert.equal(calls,1); assert.equal(ctx.store.activeProfile.profile.id,"old"); assert.equal(notices.length,0);
    finish(outcome === "rejected" ? null : profile("new")); await work;
    assert.equal(reads,outcome === "rejected" ? 0 : 1);
    assert.equal(ctx.runtimeMutationRevision,outcome === "rejected" ? 10 : 11);
    assert.equal(ctx.subscriptionActivating,null);
    assert.equal(notices.at(-1)?.[1],outcome === "confirmed" ? "success" : outcome === "rejected" ? undefined : "info");
  }
});

test("the browser fixture includes the production first-run language shell before loading the app", () => {
  const file = p => readFileSync(new URL(p, import.meta.url), "utf8");
  const shell = html => html.match(/<main id="language-setup"[\s\S]*?<\/main>/)?.[0];
  const required = shell(file("../index.html"));
  assert.ok(required?.includes('id="language-setup-form"'));
  assert.equal(shell(file("./fixtures/theme-preview.html")),required);
});
