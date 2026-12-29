/**
 * Bound the live subscription table and profile list without changing their backing data.
 * All searches and page jumps are local. Only the reader can initiate activation.
 */
import { message } from "./i18n";
import type { ProfileRecord, SubscriptionOverview } from "./types";

const SIZE = 25;
const normalize = (s: string) => s.normalize("NFKC").trim().toLowerCase();

export function mountSubscriptionWindow(list: HTMLElement, render: () => void) {
  return mountWindow<SubscriptionOverview>(list, render, item => item.profile, "subscriptions");
}

export function mountProfileWindow(list: HTMLElement, render: () => void) {
  return mountWindow<ProfileRecord>(list, render, profile => profile, "profiles");
}

function mountWindow<T>(list: HTMLElement, render: () => void, profile: (row: T) => ProfileRecord,
  kind: "profiles" | "subscriptions") {
  const profiles = kind === "profiles";
  const title = document.getElementById(profiles ? "profile-list-title" : "subscription-list-title")!;
  const toolbar = document.createElement("div");
  toolbar.className = "atlas-pager " + (profiles ? "atlas-profile-pages" : "atlas-pages");
  toolbar.hidden = true;
  toolbar.innerHTML = `
    <input type="search" autocomplete="off" spellcheck="false" />
    <output aria-live="polite"></output>
    <button class="button" type="button" data-page="current"></button>
    <button hidden class="button" type="button" data-page="local">YAML</button>
    <div class="atlas-step">
      <button class="button" type="button" data-page="prev">‹</button>
      <select></select>
      <button class="button" type="button" data-page="next">›</button>
    </div>`;
  list.before(toolbar);
  const input = toolbar.querySelector("input")!;
  const count = toolbar.querySelector("output")!;
  const picker = toolbar.querySelector("select")!;
  picker.setAttribute("aria-labelledby", title.id);
  for (const control of [input, picker]) control.setAttribute("aria-controls", list.id);
  const button = (page: string) => toolbar.querySelector<HTMLButtonElement>('[data-page="' + page + '"]')!;
  const current = button("current"), local = button("local"), prev = button("prev"), next = button("next");
  let page = 0, pageCount = 0, currentIndex = -1, localIndex = -1;
  let previousCount = -1;
  let query = "";
  const reveal = (index: number) => {
    if (index < 0) return;
    query = input.value = "";
    page = Math.floor(index / SIZE);
    render();
  };
  const revealAndFocus = (index: number) => {
    if (index < 0) return;
    reveal(index);
    const target = list.querySelectorAll<HTMLElement>(profiles ? ".profile-row" : ".subscription-row")[index % SIZE];
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "nearest" });
  };
  function jump(index: number) {
    page = Math.max(0, Math.min(index, pageCount - 1));
    render();
    if (profiles) list.scrollTop = 0;
    if (document.activeElement === document.body) picker.focus({ preventScroll: true });
    toolbar.scrollIntoView({ block: "nearest" });
  }
  function search() {
    const next = normalize(input.value);
    if (next === query) return;
    query = next;
    jump(0);
  }
  input.addEventListener("input", e => {
    if (!(e instanceof InputEvent && e.isComposing)) search();
  });
  input.addEventListener("compositionend", search);
  current.addEventListener("click", () => revealAndFocus(currentIndex));
  local.addEventListener("click", () => revealAndFocus(localIndex));
  picker.addEventListener("change", () => jump(Number(picker.value)));
  prev.addEventListener("click", () => jump(page - 1));
  next.addEventListener("click", () => jump(page + 1));
  return {
    reveal, revealAndFocus,
    slice(rows: T[], active?: string) {
      toolbar.hidden = rows.length <= SIZE;
      if (toolbar.hidden) {
        page = 0;
        query = input.value = "";
        return rows;
      }
      const filtered = query ? rows.filter(row => normalize(profile(row).displayName).includes(query)) : rows;
      currentIndex = rows.findIndex(row => profile(row).id === active);
      localIndex = profiles ? rows.findIndex(row => profile(row).source.type !== "remote_subscription") : -1;
      local.hidden = localIndex < 0;
      if (!local.hidden) {
        local.title = message("ui-a1a0024c56b636") ?? "本地 YAML 配置";
        local.setAttribute("aria-label", local.title);
      }
      pageCount = Math.ceil(filtered.length / SIZE);
      page = Math.max(0, Math.min(page, pageCount - 1));
      const range = (i: number) => (1 + i * SIZE) + "–" + Math.min((i + 1) * SIZE, filtered.length);
      const caption = title.textContent ?? "";
      input.placeholder = (message("ui-3003318e729a86") ?? "查找") + " · " + caption;
      input.setAttribute("aria-label", input.placeholder);
      toolbar.dataset.total = String(rows.length);
      count.textContent = filtered.length + " / " + rows.length;
      current.textContent = profiles ? message("ui-fa4a65266f9b10") ?? "当前档案" : message("ui-4f049417ce1df8") ?? "活动订阅";
      current.disabled = currentIndex < 0;
      prev.disabled = page === 0;
      next.disabled = page + 1 >= pageCount;
      prev.setAttribute("aria-label", prev.disabled ? caption : caption + " " + range(page - 1));
      next.setAttribute("aria-label", next.disabled ? caption : caption + " " + range(page + 1));
      if (previousCount !== filtered.length) {
        picker.replaceChildren(...Array.from({ length: pageCount }, (_, i) => new Option(range(i), String(i))));
        previousCount = filtered.length;
      }
      picker.disabled = pageCount < 2;
      picker.value = String(page);
      return filtered.slice(page * SIZE, page * SIZE + SIZE);
    },
  };
}
