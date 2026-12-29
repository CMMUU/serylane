/** Orbit is a projection of the verified manager, not a second proxy controller. */
import type { OverviewExtension } from "./preview-overview";
import type { ProxyPresentation } from "./proxy-state";
import type { RuntimeStatus, SubscriptionUsage } from "./types";
import { canSelectNode, generalGroups, resolvedNode } from "./node-selection";
import { localizeText } from "./i18n";
import { appLifecycle } from "./app-lifecycle";
import { orbitCopy } from "./atlas-strings";
import { bytes, mountChart, trafficMarkup } from "./atlas-traffic";

function element<T extends HTMLElement = HTMLElement>(query: string, root: ParentNode = document) {
  return root.querySelector<T>(query)!;
}
function put(el: Element, value: string) { if (el.textContent !== value) el.textContent = value; }
const svg = (data: string) => `<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor"
  stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${data}</svg>`;
const rail: Record<string, string> = {
  overview: '<path d="M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z"/>',
  profiles: '<path d="M5 3h10l4 4v14H5zM8.5 11h7M8.5 15h5"/>',
  subscriptions: '<path d="M3 4v6h6M3 10a8.6 8.6 0 1 1 1.6 7.2"/>',
  proxies: '<path d="M2 12 12 2l10 10-10 10zM8 12h8m-4-4v8"/>',
  manual: '<path d="M4 6h16M4 12h16M4 18h10"/>',
  routing: '<path d="M3 8h17l-4-4M21 16H4l4 4"/>',
  rules: '<path d="M4 5h4m4 0h8M4 12h9m4 0h3M4 19h2m4 0h10"/><circle cx="10" cy="5" r="2"/><circle cx="15" cy="12" r="2"/><circle cx="8" cy="19" r="2"/>',
  connections: '<path d="M9 8V3m6 5V3M5 8h14v4a7 7 0 0 1-14 0zM12 19v3"/>',
  logs: '<path d="M3 4h18v16H3zM7 9l3 3-3 3m6 0h4"/>',
  diagnostics: '<path d="M2 12h5l3-7 4 14 3-7h5"/>',
  settings: '<path d="M3 6h4m4 0h10M3 17h10m4 0h4M7 4h4v4H7zM13 15h4v4h-4z"/>'
};
const power = svg('<path d="M12 2v10M6.5 5.2a9 9 0 1 0 11 0"/>');
const markup = `
  <section class="orbit-hero" aria-labelledby="orbit-node">
    <div class="orbit-art" aria-hidden="true">
      <div class="orbit-weave"></div>
      <div class="orbit-pilot"></div>
    </div>
    <button class="orbit-motion" type="button" aria-pressed="true">
      ${svg('<path d="M8 5v14M16 5v14"/>')}
      ${svg('<path d="M7 4l12 8L7 20z"/>')}
    </button>
    <div class="orbit-primary">
      <div class="orbit-status"><strong role="status"></strong><span aria-hidden="true">/</span><time dir="ltr"></time></div>
      <h2 id="orbit-node" dir="auto"></h2>
      <div class="orbit-route"><strong dir="ltr"></strong><span></span><span></span></div>
      <div class="orbit-actions">
        <button id="orbit-choose" type="button"><span></span>${svg(rail.routing)}</button>
        <button id="orbit-power" type="button">${power}<span></span></button>
      </div>
    </div>
  </section>
  <div class="orbit-lower">
    ${trafficMarkup}
    <section class="orbit-controls" aria-labelledby="orbit-control-title">
      <h2 id="orbit-control-title"></h2>
      <div class="orbit-quota">
        <div><strong dir="auto"></strong><span dir="ltr"></span></div>
        <div class="orbit-bar"><div></div></div>
        <p></p>
      </div>
    </section>
  </div>`;

function quota(panel: HTMLElement, name: string | undefined, usage?: SubscriptionUsage | null) {
  const copy = orbitCopy();
  const valid = (value: number | null | undefined): value is number =>
    typeof value === "number" && Number.isFinite(value) && value >= 0;
  const total = usage?.totalBytes;
  const used = valid(usage?.uploadBytes) && valid(usage?.downloadBytes) ? usage.uploadBytes + usage.downloadBytes : null;
  const known = valid(total) && total > 0;
  const remaining = known && valid(used) ? Math.max(0, total - used) : null;
  const format = (v: number | null) => valid(v) ? bytes(v).join(" ") : "—";
  const label = element("strong", panel);
  put(label, name || copy.usage);
  label.title = label.textContent ?? "";
  put(element("span", panel), known ? format(total) : "—");
  const bar = element(".orbit-bar", panel);
  bar.classList.toggle("unknown", remaining === null);
  element("div",bar).style.width = (known && remaining !== null ? 100 - remaining / total * 100 : 0) + "%";
  put(element("p", panel), copy.used + " " + format(used) + "   /   " + copy.left + " " + format(remaining));
}

/** The existing action toolbar stays reachable from the kernel status, in every view. */
function mountToolbar() {
  const toolbar = element(".topbar");
  const buttons = element(".topbar-actions");
  const badge = document.createElement("button");
  const name = document.createElement("span");
  badge.type = "button";
  badge.className = "orbit-core";
  badge.append(name);
  buttons.id = "orbit-toolbar";
  badge.setAttribute("aria-controls", buttons.id);
  buttons.before(badge);
  const title = document.createElement("span");
  title.className = "orbit-brand";
  title.textContent = "Serylane";
  const heading = element(".page-heading");
  heading.before(title);
  const firstTitle = document.createElement("span");
  firstTitle.className = "orbit-first-title";
  heading.append(firstTitle);
  const setOpen = (open: boolean) => {
    badge.setAttribute("aria-expanded", String(open));
    buttons.hidden = !open;
    toolbar.classList.toggle("orbit-expanded", open);
  };
  setOpen(false);
  badge.addEventListener("click", () => {
    // WebKit does not focus buttons on a pointer click. Anchor Escape and Tab
    // inside this toolbar even when there was no previous keyboard focus.
    badge.focus({ preventScroll: true });
    setOpen(buttons.hidden);
  });
  document.addEventListener("pointerdown", event => {
    if (!buttons.hidden && !toolbar.contains(event.target as Node)) setOpen(false);
  });
  document.addEventListener("focusin", event => {
    if (!buttons.hidden && !toolbar.contains(event.target as Node)) setOpen(false);
  });
  toolbar.addEventListener("keydown", event => {
    if (event.key === "Escape" && !buttons.hidden) { event.preventDefault(); setOpen(false); badge.focus(); }
  });
  return { badge, name, firstTitle, collapse: () => setOpen(false) };
}

function mountRail() {
  const tooltip = document.createElement("span");
  tooltip.className = "orbit-tooltip";
  tooltip.hidden = true;
  tooltip.setAttribute("aria-hidden", "true");
  document.body.append(tooltip);
  for (const button of document.querySelectorAll<HTMLButtonElement>(".sidebar .nav-item")) {
    const glyph = rail[button.dataset.view!];
    if (glyph) element(".nav-icon",button).innerHTML = svg(glyph);
    const show = () => {
      if (!button.matches(":hover, :focus-visible")) return;
      const rect = button.getBoundingClientRect();
      tooltip.textContent = button.textContent?.trim() ?? "";
      tooltip.style.top = rect.top + rect.height / 2 + "px";
      tooltip.style.insetInlineStart = rect.width + 26 + "px";
      tooltip.hidden = false;
    };
    button.addEventListener("mouseenter",show);
    button.addEventListener("focus",show);
    for (const event of ["mouseleave", "blur", "click"]) button.addEventListener(event,() => { tooltip.hidden = true; });
  }
  element(".nav-list").addEventListener("scroll", () => { tooltip.hidden = true; }, { passive: true });
  const updates = element("#sidebar-version-link");
  // Keep the installed version and update affordance on the brand mark.
  const brand = element(".sidebar .brand");
  updates.prepend(element(".brand-mark",brand));
  brand.prepend(updates);
}

export function mountOverview(): OverviewExtension {
  const root = document.documentElement;
  const statusBar = mountToolbar();
  mountRail();
  const home = element("#overview-view");
  const desk = document.createElement("div");
  desk.className = "orbit-desk";
  desk.innerHTML = markup;
  home.prepend(desk);
  const chart = mountChart(desk);
  const plan = element(".orbit-quota",desk);
  // Move, don't clone, the original inputs. Their platform gates, rollback and
  // pending states continue to have a single owner.
  for (const name of ["home-system-proxy", "home-tun"]) {
    const tile = element('label[for="' + name + '"]',home);
    plan.before(tile);
  }
  const uptime = element("time",desk);
  const stage = element(".orbit-status strong",desk);
  const title = element("#orbit-node",desk);
  const change = element<HTMLButtonElement>("#orbit-choose", desk);
  const powerButton = element<HTMLButtonElement>("#orbit-power", desk);
  const start = element<HTMLButtonElement>("#global-start");
  const stop = element<HTMLButtonElement>("#global-stop");
  const route = element<HTMLButtonElement>("#global-domain-route");
  const [latency, rules, ai] = desk.querySelectorAll<HTMLElement>(".orbit-route > *");
  let presentation: ProxyPresentation | undefined, runtime: RuntimeStatus | null = null;
  let group = "", busy = false, started: number | null = null;
  let timeout: ReturnType<typeof setTimeout> | null = null;
  const animation = element<HTMLButtonElement>(".orbit-motion", desk);
  const app = element("#app");
  const visible = () => !appLifecycle.paused && !document.hidden && root.dataset.view === "overview" && !app.hidden;
  function tick() {
    if (!visible()) return;
    const now = Date.now();
    const seconds = started == null ? -1 : Math.floor((now - started) / 1000);
    const digits = (n: number) => String(Math.floor(n)).padStart(2, "0");
    put(uptime, seconds < 0 ? "—" : [seconds / 3600, seconds / 60 % 60, seconds % 60].map(digits).join(":"));
    chart.paint(now);
    if (timeout === null && (started != null || chart.fresh())) {
      timeout = setTimeout(() => { timeout = null; tick(); }, 1000 - now % 1000);
    }
  }
  // Scroll, minimized windows and the manager's hidden views should be free.
  let onScreen = true, userPaused = false, covered = false;
  const motion = () => desk.toggleAttribute("data-still", !visible() || !onScreen || userPaused || covered);
  animation.addEventListener("click", () => {
    userPaused = !userPaused;
    animation.setAttribute("aria-pressed", String(!userPaused));
    motion();
  });
  // Only react to dialogs. Opening unrelated <details> must not interrupt motion.
  new MutationObserver(records => {
    if (!records.some(r => r.target instanceof HTMLDialogElement)) return;
    covered = Boolean(document.querySelector("dialog[open]"));
    motion();
  }).observe(document.body, {subtree:true, attributes:true, attributeFilter:["open"]});
  if (typeof IntersectionObserver !== "undefined") {
    new IntersectionObserver(([entry]) => { onScreen = entry.isIntersecting; motion(); })
      .observe(element(".orbit-hero",desk));
  }
  function refreshVisibility() {
    motion();
    if (timeout !== null) clearTimeout(timeout);
    timeout = null;
    statusBar.collapse();
    tick();
  }
  function showRoute() {
    // An enabled draft is not proof that the rules were installed.
    const active = route.dataset.verification === "verified" && route.matches(".is-active[aria-pressed=true]");
    put(ai, active ? orbitCopy().route : "");
  }
  function updatePower() {
    const disconnect = !stop.disabled || (start.disabled && (presentation?.active || runtime?.phase === "running"));
    const target = disconnect ? stop : start;
    powerButton.dataset.action = target.id;
    powerButton.disabled = target.disabled;
    const waiting = busy && presentation?.state === "checking";
    powerButton.setAttribute("aria-busy", String(waiting || target.getAttribute("aria-busy") === "true"));
    change.disabled = busy || !group;
    const label = element("span", powerButton);
    const copy = orbitCopy();
    const otherAction = disconnect ? copy.start : copy.disconnect;
    if (label.dataset.otherAction !== otherAction) label.dataset.otherAction = otherAction;
    put(label, disconnect ? copy.disconnect : copy.start);
  }
  powerButton.addEventListener("click", () => {
    const target = powerButton.dataset.action === stop.id ? stop : start;
    if (target.disabled) return;
    target.click();
    updatePower();
  });
  function updateStatus() {
    if (!presentation) return;
    const active = presentation.active;
    const healthy = runtime?.phase === "running" && presentation.state !== "error" &&
      presentation.state !== "checking" && presentation.state !== "unavailable";
    const copy = orbitCopy();
    const label = element("#application-runtime-state").textContent?.trim() || localizeText(presentation.label);
    put(statusBar.name, healthy ? copy.core : label);
    statusBar.badge.title = copy.more + " · " + label;
    statusBar.badge.classList.toggle("on", healthy);
    const phase = active ? "live" : presentation.state === "checking" ? "link" : "idle";
    if (desk.dataset.phase !== phase) desk.dataset.phase = phase;
    stage.classList.toggle("on", active);
    put(stage, active ? copy.active : label);
    stage.title = label;
    const timestamp = Date.parse(runtime?.startedAt ?? "");
    started = runtime?.phase === "running" && Number.isFinite(timestamp) ? timestamp : null;
    updatePower();
    showRoute();
    tick();
  }
  function relabel() {
    const copy = orbitCopy();
    put(statusBar.firstTitle, copy.overview);
    put(element("#orbit-control-title",desk), copy.controls);
    uptime.title = copy.since;
    latency.title = copy.latest;
    animation.setAttribute("aria-label", copy.motion);
    animation.title = copy.motion;
    chart.relabel();
    updateStatus();
  }
  change.addEventListener("click", () => {
    if (!group) return;
    const target = [...home.querySelectorAll<HTMLButtonElement>("[data-overview-node-group]")]
      .find(button => button.dataset.overviewNodeGroup === group);
    if (target && !target.disabled) target.click();
  });
  new MutationObserver(updatePower).observe(element(".topbar-actions"), {
    attributes: true, subtree: true, attributeFilter: ["disabled", "aria-busy"]
  });
  new MutationObserver(showRoute).observe(route, { attributes: true, attributeFilter: ["aria-pressed", "data-verification", "class"] });
  new MutationObserver(relabel).observe(root, { attributes: true, attributeFilter: ["lang"] });
  new MutationObserver(refreshVisibility).observe(root, { attributes: true, attributeFilter: ["data-view"] });
  new MutationObserver(refreshVisibility).observe(app, { attributes: true, attributeFilter: ["hidden"] });
  document.addEventListener("visibilitychange", refreshVisibility);
  window.addEventListener("pagehide", () => {
    desk.setAttribute("data-still","");
    if (timeout !== null) clearTimeout(timeout);
    timeout = null;
  });
  window.addEventListener("pageshow", refreshVisibility);
  motion();
  relabel();
  updatePower();
  return {
    visibility: refreshVisibility,
    header(state, process, pending) { presentation = state; runtime = process; busy = pending; updateStatus(); },
    traffic(sample, enabled) { chart.sample(sample,enabled); tick(); },
    usage(source, profile = source?.profile) {
      quota(plan, profile?.displayName, source?.status?.usage ?? source?.latestMetadata?.usage);
    },
    nodes(profile, map, preferred, details) {
      const copy = orbitCopy();
      const mode = profile?.routingMode;
      const groups = mode && map ? generalGroups(map, mode) : [];
      group = groups.includes(preferred) ? preferred : groups[0] ?? "";
      const resolved = map && group ? resolvedNode(map,group) : null;
      const name = resolved?.name;
      const detail = group && details[group];
      const verified = name && detail && detail.nodeName === name &&
        resolved.chain.join("\0") === detail.routeChain.join("\0") ? detail : null;
      const ms = verified?.lastDelayMs;
      put(title, name ?? (mode === "direct" ? localizeText("直连") : group || copy.noNode));
      title.title = [copy.current, group, title.textContent].filter(Boolean).join(" · ");
      title.classList.toggle("muted", !name && !group);
      title.classList.toggle("long", (title.textContent?.length ?? 0) > 15);
      title.classList.toggle("reject", Boolean(name?.startsWith("REJECT")));
      put(latency, ms && ms > 0 && verified?.alive !== false ? ms + " ms" : "");
      put(rules, mode === "rule" ? copy.rule : mode ? localizeText(mode === "global" ? "全局" : "直连") : "");
      const selectable = Boolean(group && map && canSelectNode(map[group]));
      put(element("span",change), group && !selectable ? localizeText("查看策略组") : copy.change);
      change.disabled = busy || !group;
      change.title = group || copy.noNode;
      showRoute();
    }
  };
}
