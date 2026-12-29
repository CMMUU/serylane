/** Preview-only jump palette. It invokes existing visible navigation buttons, never backend commands. */
import { icon } from "./ui";
import { message, setMessage } from "./i18n";
import mark from "../src-gpui/assets/atlas/atlas.png";

const magnifier = '<svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="10" cy="10" r="7"/><path d="M15.5 15.5 21 21"/></svg>';

function install(nav: HTMLElement) {
  const logo = document.querySelector<HTMLImageElement>(".brand-mark img");
  if (logo) logo.src = mark;
  for (const [selector, name] of [["proxy-icon", "desktop"], ["tun-icon", "network"], ["routing-icon", "arrows"]] as const) {
    const tile = document.querySelector(".control-icon." + selector);
    if (tile) tile.innerHTML = icon(name);
  }
  const trigger = document.createElement("button");
  trigger.className = "atlas-find";
  trigger.type = "button";
  trigger.setAttribute("aria-haspopup", "dialog");
  trigger.setAttribute("aria-controls", "atlas-jump");
  trigger.setAttribute("aria-keyshortcuts", "Meta+k Control+k");
  trigger.innerHTML = magnifier + "<span></span><kbd></kbd>";
  const shortcut = /Mac/i.test(navigator.platform) ? "⌘ K" : "Ctrl K";
  trigger.querySelector("kbd")!.textContent = shortcut;
  trigger.title = (message("ui-3003318e729a86") ?? "查找") + " · " + shortcut;
  document.querySelector(".topbar")!.append(trigger);
  setMessage(trigger.querySelector("span")!, "ui-3003318e729a86", "查找");

  const dialog = document.createElement("dialog");
  dialog.id = "atlas-jump";
  dialog.innerHTML = `
    <div class="atlas-query">${magnifier}
      <input id="atlas-query" type="search" role="combobox" aria-controls="atlas-options"
        aria-autocomplete="list" aria-expanded="true" autocomplete="off" spellcheck="false" autofocus />
      <kbd>Esc</kbd>
    </div>
    <div id="atlas-options" role="listbox"></div>
    <p role="status" hidden></p>`;
  document.body.append(dialog);
  const input = dialog.querySelector("input")!;
  const options = dialog.querySelector<HTMLElement>("#atlas-options")!;
  const empty = dialog.querySelector("p")!;
  let targets: HTMLButtonElement[] = [];
  let active = 0;

  function select(index: number) {
    if (!targets.length) return;
    active = (index + targets.length) % targets.length;
    Array.from(options.children).forEach((el, i) => el.setAttribute("aria-selected", String(i === active)));
    const chosen = options.children[active];
    input.setAttribute("aria-activedescendant", chosen.id);
    chosen.scrollIntoView({ block: "nearest" });
  }
  function choose(index: number) {
    const target = targets[index];
    if (!target?.isConnected || target.disabled || !target.getClientRects().length) return;
    dialog.close();
    target.click();
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: "nearest" });
  }
  function paint() {
    const query = input.value.trim().normalize("NFKC").toLocaleLowerCase();
    targets = [...nav.querySelectorAll<HTMLButtonElement>(".nav-item[data-view]")].filter(button =>
      !button.disabled && button.getClientRects().length > 0 &&
      (button.textContent + " " + button.dataset.view).normalize("NFKC").toLocaleLowerCase().includes(query)
    );
    input.removeAttribute("aria-activedescendant");
    empty.hidden = targets.length > 0;
    options.replaceChildren(...targets.map((button, index) => {
      const row = document.createElement("div");
      row.id = "atlas-item-" + index;
      row.setAttribute("role", "option");
      const glyph = button.querySelector("svg");
      if (glyph) row.append(glyph.cloneNode(true));
      row.append(button.textContent?.trim() ?? "");
      if (button.hasAttribute("aria-current")) row.setAttribute("aria-current", "page");
      row.addEventListener("mousedown", event => event.preventDefault());
      row.addEventListener("click", () => choose(index));
      return row;
    }));
    select(0);
  }
  function show() {
    if (!nav.getClientRects().length) return;
    if ([...document.querySelectorAll("dialog[open], [aria-modal=true]")].some(el => el.getClientRects().length)) return;
    const label = nav.getAttribute("aria-label") ?? "Serylane Atlas";
    dialog.setAttribute("aria-label", label);
    input.setAttribute("aria-label", label);
    options.setAttribute("aria-label", label);
    input.placeholder = (message("ui-3003318e729a86") ?? "查找") + " · " + label;
    empty.textContent = message("ui-12129b289261ad") ?? "未找到";
    input.value = "";
    dialog.showModal();
    input.focus();
    paint();
  }
  input.addEventListener("input", paint);
  input.addEventListener("keydown", event => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") select(active + (event.key === "ArrowUp" ? -1 : 1));
    else if (event.key === "Enter") choose(active);
    else if (event.key === "Escape") dialog.close();
    else if (event.key !== "Tab") return;
    event.preventDefault();
    event.stopPropagation();
  });
  const outside = (e: MouseEvent) => {
    const r = dialog.getBoundingClientRect();
    return e.target === dialog && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom);
  };
  let backdrop = false;
  dialog.addEventListener("pointerdown", event => { backdrop = outside(event); });
  dialog.addEventListener("click", event => { if (backdrop && outside(event)) dialog.close(); });
  dialog.addEventListener("close", () => {
    if (dialog.open) return;
    input.value = "";
    targets = [];
    options.replaceChildren();
  });
  trigger.addEventListener("click", show);
  document.addEventListener("keydown", event => {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey ||
        !(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "k") return;
    if (event.target instanceof HTMLElement && (event.target.matches("input, textarea, select") || event.target.isContentEditable)) return;
    if (!event.repeat && !dialog.open) show();
    if (dialog.open) event.preventDefault();
  });
}

// The isolated UI fixture and first-run language dialog can mount the real shell asynchronously.
const root = document.getElementById("app");
if (root && document.documentElement.dataset.edition === "atlas") {
  const mount = () => {
    const nav = root.querySelector<HTMLElement>(".sidebar .nav-list");
    if (!nav) return;
    observer.disconnect();
    install(nav);
  };
  const observer = new MutationObserver(mount);
  observer.observe(root, { childList: true });
  mount();
}
