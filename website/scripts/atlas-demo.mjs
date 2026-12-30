import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

const copy = JSON.parse(await readFile(new URL('../content/home/atlas.json', import.meta.url), 'utf8'));

// The rail is illustrative. Only the controls below are interactive; none of them
// contact a proxy or use data from the visitor's device.
const rail = [
  'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  'M5 3h10l4 4v14H5zM15 3v5h4M9 12h6m-6 4h4',
  'M3 4v6h6m-6 0a9 9 0 1 1 1.1 7',
  'm12 2 10 10-10 10L2 12zM12 9v6m-3-3h6',
  'M4 5h16M4 12h16M4 19h8',
  'M3 8h18l-5-5m5 13H3l5 5',
  'M2 12h5l4-9 4.5 18 3-9H22',
  'M3 4h18v16H3zM7 9l3 3-3 3m6 0h4',
  'M4 7h3m5 0h8M7 5h5v4H7zM4 17h8m5 0h3m-8-2h5v4h-5z',
];

function chart() {
  const traces = [
    [11,14,9,16,13,20,17,19,15,14,25,24,36,39,42,37,29,25,17,13,14,11,15,9,12,16,14,13,16,10,12,13,20,22,18,16,11,12,7,9,6,9,6,10,14,14,24,37,39,44,55,59,52,45,43,36,37,29,34,32,28,30,34,35,41,38,25,17,13,10,8,7,4,11,8,7,10,14,12,18,22,19,27,34,32,39,38,32,30,21,24,15,16,12,15,11,14,13,18,23,26,31,44,55,57,68,79,85,82,72,65,56,47,45,36,33,26,21,15,16,19,14,20,17,19,26,21,23,22,27,33,39,36,31],
    [4,6,3,6,5,8,5,6,3,5,2,6,4,6,9,13,14,17,16,15,11,9,7,8,9,6,6,4,8,7,5,7,4,8,4,6,2,5,6,2,4,6,5,5,7,6,8,10,8,9,12,10,11,14,17,17,22,23,29,25,28,25,30,26,24,17,19,14,12,8,10,6,5,8,4,7,3,6,7,5,6,4,9,6,8,6,3,9,6,7,6,4,6,5,9,7,8,12,9,14,12,16,16,20,22,25,28,27,30,34,32,26,25,21,16,15,12,14,8,10,7,9,6,8,11,12,10,13,11,14,19,15,19,8],
  ];
  const width = (traces[0].length - 1) * 4;
  const lines = traces.map((trace, idx) => {
    const d = 'M' + trace.map((v, i) => i * 4 + ',' + (90 - v)).join(' ');
    return `<linearGradient id="trace-${idx}" x2="0" y2="1"><stop stop-color="currentColor" stop-opacity=".3"/><stop offset="1" stop-color="currentColor" stop-opacity="0"/></linearGradient>
      <path d="${d} V90H0Z" fill="url(#trace-${idx})"/><path d="${d}" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-width="2"/>`;
  });
  return `<svg class="atlas-chart" viewBox="0 0 ${width} 92" preserveAspectRatio="none" aria-hidden="true">
    <path d="M0 4H${width}M0 33H${width}M0 62H${width}M0 90H${width}" stroke="#3d3951" stroke-dasharray="3 4"/>
    <g class="down">${lines[0]}</g><g class="up">${lines[1]}</g>
  </svg>`;
}

export function atlasDemo(locale, logo, icon, esc) {
  const entries = copy[locale.id];
  assert.deepEqual(Object.keys(entries).sort(), Object.keys(copy.en).sort(), locale.id + ': incomplete demo copy');
  for (const value of Object.values(entries)) assert.ok(value.trim());
  const t = Object.fromEntries(Object.entries(entries).map(([k, v]) => [k, esc(v)]));
  const controls = [['connected', t.connected], ['switched', t.switchNode], ['disconnected', t.disconnected]];
  const modes = [['proxy', t.proxy], ['tun', t.tun]];
  return `<figure class="atlas" data-atlas data-state="connected" data-mode="proxy" aria-labelledby="sample-label">
    <div class="atlas-window">
      <div class="atlas-title"><i aria-hidden="true"></i>Serylane Atlas
        <button type="button" data-zoom aria-label="${t.expand}" data-expand="${t.expand}" data-close="${t.close}" aria-haspopup="dialog" hidden>
          ${icon('M14 3h7v7m0-7-8 8m-3 10H3v-7m0 7 8-8')}${icon('M4 4l16 16M20 4 4 20')}
        </button>
      </div>
      <div class="atlas-screen">
        <div class="atlas-rail" aria-hidden="true">
          <img width="42" height="42" loading="lazy" src="${logo}" alt="">${rail.map(icon).join('')}
        </div>
        <div class="atlas-body">
          <div class="atlas-breadcrumb"><b>Serylane</b><span>/</span>${t.overview}<span class="atlas-engine" data-running="${t.online}" data-stopped="${t.stopped}">${t.online}</span><kbd>⌘ K</kbd></div>
          <div class="atlas-summary">
            <div class="atlas-rings" aria-hidden="true"><div></div></div>
            <div class="atlas-node">
              <div class="atlas-status"><span>${t.connected}</span><time>02:36:18</time></div>
              <strong class="atlas-place" aria-live="polite" data-original="${t.tokyo}" data-alternate="${t.singapore}">${t.tokyo}</strong>
              <div class="atlas-mode"><b dir="ltr">32 ms</b>${t.mode}</div>
              <div class="atlas-actions">
                <button type="button" data-node disabled>${t.switchNode}${icon(rail[5])}</button>
                <button type="button" data-power disabled data-on="${t.connect}" data-off="${t.disconnect}">${icon('M12 2v10m-5-7a9 9 0 1 0 10 0')}<span>${t.disconnect}</span></button>
              </div>
            </div>
          </div>
          <div class="atlas-data">
            <div class="atlas-traffic">
              <div class="atlas-subhead">${t.traffic}<span dir="ltr">LIVE / 60 SEC</span></div>
              <div class="atlas-speeds">
                <div class="down">↓ ${t.download}<div dir="ltr"><b data-speed>18.42</b> MB/s</div></div>
                <div class="up">↑ ${t.upload}<div dir="ltr"><b data-speed>1.26</b> MB/s</div></div>
              </div>
              ${chart()}
              <div class="atlas-scale" dir="ltr"><bdi>${t.start}</bdi><bdi>${t.middle}</bdi><bdi>${t.now}</bdi></div>
            </div>
            <div class="atlas-panel">
              <div class="atlas-subhead">${t.controls}</div>
              ${modes.map(([mode, label]) => `<button type="button" data-proxy="${mode}" role="switch" aria-checked="${mode === 'proxy'}" disabled>${label}<span></span></button>`).join('')}
              <div class="atlas-quota"><b>S2 · ${t.monthly}</b><bdi>500 GB</bdi></div>
              <div class="atlas-limit"></div>
              <div class="atlas-usage">${t.used} <bdi>136 GB</bdi>　/　${t.left} <bdi>364 GB</bdi></div>
            </div>
          </div>
        </div>
      </div>
    </div>
    <figcaption class="atlas-caption"><span id="sample-label">${t.caption}</span>
      <div role="group" aria-label="${t.state}" hidden>
        ${controls.map(([state, label]) => `<button type="button" data-scene="${state}" aria-pressed="${state === 'connected'}">${label}</button>`).join('')}
      </div>
    </figcaption>
  </figure>
  <dialog class="atlas-dialog" aria-label="${t.caption}"></dialog>`;
}
