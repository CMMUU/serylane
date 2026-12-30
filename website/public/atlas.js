"use strict";

// An in-memory demonstration. No network, persistence, real settings or timers.
(() => {
  const demo = document.querySelector("[data-atlas]");
  if (!demo) return;
  const find = selector => demo.querySelector(selector);
  const label = find(".atlas-place");
  const engine = find(".atlas-engine");
  const power = find("[data-power]");
  const node = find("[data-node]");
  const scenes = [...demo.querySelectorAll("[data-scene]")];
  const modes = [...demo.querySelectorAll("[data-proxy]")];
  const speeds = [...demo.querySelectorAll("[data-speed]")];
  const original = speeds.map(speed => speed.textContent);
  const connected = scenes[0].textContent;
  const disconnected = scenes[2].textContent;
  let activeNode = "connected";
  function show(state) {
    const off = state === "disconnected";
    if (!off) activeNode = state;
    const swapped = activeNode === "switched";
    demo.dataset.state = state;
    engine.textContent = off ? engine.dataset.stopped : engine.dataset.running;
    find(".atlas-status span").textContent = off ? disconnected : connected;
    find(".atlas-status time").textContent = off ? "00:00:00" : swapped ? "00:00:08" : "02:36:18";
    label.textContent = swapped ? label.dataset.alternate : label.dataset.original;
    find(".atlas-mode b").textContent = off ? "—" : swapped ? "46 ms" : "32 ms";
    find("[data-power] span").textContent = off ? power.dataset.on : power.dataset.off;
    const readings = off ? ["0.00", "0.00"] : swapped ? ["12.76", "0.83"] : original;
    speeds.forEach((speed, index) => { speed.textContent = readings[index]; });
    for (const button of scenes) button.setAttribute("aria-pressed", String(button.dataset.scene === state));
    for (const mode of modes) mode.setAttribute("aria-checked", String(!off && demo.dataset.mode === mode.dataset.proxy));
  }
  for (const button of scenes) button.addEventListener("click", () => show(button.dataset.scene));
  for (const mode of modes) mode.addEventListener("click", () => {
    const on = mode.getAttribute("aria-checked") === "true";
    demo.dataset.mode = mode.dataset.proxy;
    show(on ? "disconnected" : activeNode);
  });
  node.addEventListener("click", () => show(activeNode === "connected" ? "switched" : "connected"));
  power.addEventListener("click", () => show(demo.dataset.state === "disconnected" ? activeNode : "disconnected"));
  for (const button of [node, power, ...modes]) button.disabled = false;
  find(".atlas-caption [role=group]").hidden = false;

  // Move the existing figure rather than cloning it (unique SVG IDs, focus and state).
  const dialog = document.querySelector(".atlas-dialog");
  const zoom = find("[data-zoom]");
  if (!dialog?.showModal) return;
  zoom.hidden = false;
  zoom.addEventListener("click", () => {
    if (dialog.open) { dialog.close(); return; }
    dialog.append(demo);
    zoom.setAttribute("aria-label", zoom.dataset.close);
    dialog.showModal();
    zoom.focus({ preventScroll: true });
  });
  dialog.addEventListener("click", event => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("close", () => {
    dialog.before(demo);
    zoom.setAttribute("aria-label", zoom.dataset.expand);
    zoom.focus({ preventScroll: true });
  });
})();
