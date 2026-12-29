import type { GlobalTrafficSnapshot } from "./types";
import { orbitCopy } from "./atlas-strings";
import { message } from "./i18n";

export type Rate = { time: number; down: number; up: number };
const SPAN = 60_000;
const LIMIT = 121; // 60 seconds at twice the normal sampler frequency, plus the endpoint.
const good = (value: number) => Number.isFinite(value) && value >= 0;

/** Only counters; no device names or packet data leave the existing monitor. */
export class TimeSeries {
  readonly samples: Rate[] = [];
  enabled = false;
  get latest() { return this.samples[this.samples.length - 1]; }
  update(snapshot: GlobalTrafficSnapshot | null, enabled: boolean) {
    const active = enabled && snapshot?.enabled !== false;
    const was = this.enabled;
    this.enabled = active;
    if (!active) {
      this.samples.length = 0;
      return was;
    }
    const time = Date.parse(snapshot?.sampledAt ?? "");
    if (!snapshot || !Number.isFinite(time) || !snapshot.interfaces?.length ||
        !good(snapshot.downloadBytesPerSecond) || !good(snapshot.uploadBytesPerSecond)) return !was;
    if (this.latest && time <= this.latest.time) return false;
    this.samples.push({ time, down: snapshot.downloadBytesPerSecond, up: snapshot.uploadBytesPerSecond });
    while (this.samples.length > LIMIT || time - this.samples[0].time > SPAN) this.samples.shift();
    return true;
  }
}

// The horizontal axis reflects elapsed time, not the number of callbacks. Do not
// connect samples across sleep, lost ticks, or an interruption of the monitor.
export function paths(samples: Rate[]) {
  const peak = samples.reduce((m, s) => Math.max(m, s.up, s.down), 1);
  const end = samples[samples.length - 1]?.time ?? 0;
  const x = (t: number) => ((1 - (end - t) / SPAN) * 512).toFixed(2);
  return (key: "up" | "down") => {
    let line = "", area = "", left = "";
    samples.forEach((s, i) => {
      const first = i === 0 || s.time - samples[i - 1].time > 2100;
      const last = i === samples.length - 1 || samples[i + 1].time - s.time > 2100;
      const at = x(s.time);
      const cmd = (first ? "M" : "L") + at + "," + (94 - (s[key] / peak) * 85).toFixed(2);
      if (first) left = at;
      line += cmd;
      area += cmd;
      if (last) area += "L" + at + ",96L" + left + ",96Z";
    });
    return { line, area };
  };
}

export function bytes(value: number, rate = false): [string, string] {
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  if (!good(value)) return ["—", ""];
  let i = 0;
  while (value >= 1024 && i < units.length - 1) { value /= 1024; i++; }
  return [rate ? value.toFixed(!i || value >= 100 ? 0 : 2) : String(Number(value.toFixed(2))), units[i] + (rate ? "/s" : "")];
}

const stream = (channel: "up" | "down") => `
  <div class="orbit-meter orbit-${channel}" dir="ltr">
    <span><b aria-hidden="true">${channel === "up" ? "↑" : "↓"}</b> <span></span></span>
    <div><strong>—</strong><small></small></div>
  </div>`;
const ink = (key: "up" | "down") => `
  <linearGradient id="ink-${key}" x1="0%" y1="0%" x2="0%" y2="100%">
    <stop stop-color="var(--trace-${key})" stop-opacity=".28"/>
    <stop offset="1" stop-color="var(--trace-${key})" stop-opacity=".015"/>
  </linearGradient>`;

export const trafficMarkup = `
  <section class="orbit-chart" aria-labelledby="orbit-traffic">
    <div class="orbit-section-title"><h2 id="orbit-traffic"></h2><span class="orbit-live" dir="ltr"></span></div>
    <div class="orbit-meters">${stream("down")}${stream("up")}</div>
    <div class="orbit-plot" dir="ltr">
      <svg viewBox="0 0 512 96" preserveAspectRatio="none" aria-hidden="true">
        <defs>${ink("down")}${ink("up")}</defs>
        <path class="orbit-grid" d="M0 1H512M0 32H512M0 64H512M0 95H512"/>
        <path class="orbit-area-down" fill="url(#ink-down)"/><path class="orbit-area-up" fill="url(#ink-up)"/>
        <path class="orbit-line-down" stroke="var(--trace-down)"/><path class="orbit-line-up" stroke="var(--trace-up)"/>
      </svg>
      <span class="orbit-empty"></span>
      <div class="orbit-cursor" hidden><span></span></div>
    </div>
    <div class="orbit-axis" dir="ltr"><span></span><span></span><span></span></div>
  </section>`;

export function mountChart(parent: HTMLElement) {
  const chart = parent.querySelector<HTMLElement>(".orbit-chart")!;
  const plot = chart.querySelector<HTMLElement>(".orbit-plot")!;
  const cursor = chart.querySelector<HTMLElement>(".orbit-cursor")!;
  const empty = chart.querySelector<HTMLElement>(".orbit-empty")!;
  const series = new TimeSeries();
  const channels = (["down", "up"] as const).map(key => ({
    key, label: chart.querySelector(".orbit-" + key + " span span")!,
    number: chart.querySelector(".orbit-" + key + " strong")!, unit: chart.querySelector(".orbit-" + key + " small")!,
    path: chart.querySelector(".orbit-line-" + key)!, area: chart.querySelector(".orbit-area-" + key)!
  }));
  const live = chart.querySelector(".orbit-live")!;
  let stale = false, dirty = true, cursorAt: number | null = null;
  const put = (node: Element, value: string) => { if (node.textContent !== value) node.textContent = value; };
  function hover() {
    cursor.hidden = true;
    if (cursorAt === null || stale || !series.samples.length) return;
    const time = series.latest.time - (1 - cursorAt) * SPAN;
    const target = series.samples.reduce((a,b) => Math.abs(a.time - time) < Math.abs(b.time - time) ? a : b);
    if (Math.abs(target.time - time) > 1050) return;
    const percent = 100 - (series.latest.time - target.time) / SPAN * 100;
    cursor.style.left = percent + "%";
    cursor.classList.toggle("after", percent > 50);
    const stamp = new Date(target.time).toTimeString().slice(0, 8);
    put(cursor.firstElementChild!, stamp + "  ↓ " + bytes(target.down,true).join(" ") + "  ↑ " + bytes(target.up,true).join(" "));
    cursor.hidden = false;
  }
  plot.addEventListener("pointermove", e => {
    const rect = plot.getBoundingClientRect();
    cursorAt = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    hover();
  });
  plot.addEventListener("pointerleave", () => { cursorAt = null; cursor.hidden = true; });
  function relabel() {
    const copy = orbitCopy();
    chart.title = copy.total;
    put(chart.querySelector("h2")!, copy.traffic);
    put(channels[0].label, message("ui-4673a230616561") ?? "下载");
    put(channels[1].label, message("ui-9e07e3c0532d49") ?? "上传");
    chart.querySelectorAll(".orbit-axis span").forEach((el,i) => {
      put(el, i === 2 ? copy.now : copy.ago.replace("{s}", String(60 - i * 30)));
    });
    dirty = true;
  }
  function paint(now: number) {
    const nextStale = !series.latest || Math.abs(now - series.latest.time) > 4000;
    if (nextStale === stale && !dirty) return;
    stale = nextStale;
    dirty = false;
    const trace = paths(stale ? [] : series.samples);
    const current = !stale && series.latest;
    for (const s of channels) {
      const [number,unit] = current ? bytes(current[s.key],true) : ["—",""];
      put(s.number, number);
      put(s.unit, unit);
      const {line,area} = trace(s.key);
      s.path.setAttribute("d", line);
      s.area.setAttribute("d", area);
    }
    const ready = current && series.samples.some((s, i, a) => i > 0 && s.time - a[i-1].time <= 2100);
    put(live, ready ? "LIVE / 60 SEC" : "60 SEC");
    put(empty, ready ? "" : series.enabled ? orbitCopy().waiting : orbitCopy().paused);
    empty.hidden = Boolean(ready);
    hover();
  }
  return {
    relabel, paint,
    sample(snapshot: GlobalTrafficSnapshot | null, enabled: boolean) {
      if (series.update(snapshot, enabled)) dirty = true;
    },
    fresh() { return Boolean(series.enabled && series.latest && !stale); }
  };
}
