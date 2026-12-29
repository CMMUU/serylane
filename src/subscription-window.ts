/** Keep the live, keyboard-accessible subscription table small for unusually large libraries.
 * Search only uses visible names. No sorting/filtering or proxy change is sent to the host. */
import { message } from "./i18n";
import type { SubscriptionOverview } from "./types";

const SIZE = 25;
const normalize = (s: string) => s.normalize("NFKC").trim().toLowerCase();

export function mountSubscriptionWindow(list: HTMLElement, render: () => void) {
  const toolbar = document.createElement("div");
  toolbar.className = "atlas-pages";
  toolbar.hidden = true;
  toolbar.innerHTML = `
    <input type="search" autocomplete="off" spellcheck="false" aria-controls="subscription-manager-list" />
    <output aria-live="polite"></output>
    <button class="button" type="button" data-page="current"></button>
    <button class="button" type="button" data-page="prev">‹</button>
    <select aria-labelledby="subscription-list-title" aria-controls="subscription-manager-list"></select>
    <button class="button" type="button" data-page="next">›</button>`;
  list.before(toolbar);
  const input = toolbar.querySelector("input")!;
  const count = toolbar.querySelector("output")!;
  const picker = toolbar.querySelector("select")!;
  const current = toolbar.querySelector<HTMLButtonElement>('[data-page="current"]')!;
  const prev = toolbar.querySelector<HTMLButtonElement>('[data-page="prev"]')!;
  const next = toolbar.querySelector<HTMLButtonElement>('[data-page="next"]')!;
  const title = document.getElementById("subscription-list-title")!;
  let page = 0, pageCount = 0, currentIndex = -1;
  let previousCount = -1;
  let query = "";
  const reveal = (index: number) => {
    if (index < 0) return;
    query = input.value = "";
    page = Math.floor(index / SIZE);
    render();
  };
  function jump(index: number) {
    page = Math.max(0, Math.min(index, pageCount - 1));
    render();
    if (document.activeElement === document.body) picker.focus({ preventScroll: true });
    toolbar.scrollIntoView({ block: "nearest" });
  }
  input.addEventListener("input", e => {
    if (e instanceof InputEvent && e.isComposing) return;
    query = normalize(input.value);
    jump(0);
  });
  input.addEventListener("compositionend", () => {
    if (normalize(input.value) !== query) {
      query = normalize(input.value);
      jump(0);
    }
  });
  current.addEventListener("click", () => {
    reveal(currentIndex);
    const active = list.querySelector<HTMLElement>(".subscription-row.is-active");
    active?.focus({ preventScroll: true });
    active?.scrollIntoView({ block: "center" });
  });
  picker.addEventListener("change", () => jump(Number(picker.value)));
  prev.addEventListener("click", () => jump(page - 1));
  next.addEventListener("click", () => jump(page + 1));
  return {
    reveal,
    slice(rows: SubscriptionOverview[], active?: string) {
      toolbar.hidden = rows.length <= SIZE;
      if (toolbar.hidden) {
        page = 0;
        query = input.value = "";
        return rows;
      }
      const filtered = query ? rows.filter(row => normalize(row.profile.displayName).includes(query)) : rows;
      currentIndex = rows.findIndex(row => row.profile.id === active);
      pageCount = Math.ceil(filtered.length / SIZE);
      page = Math.max(0, Math.min(page, pageCount - 1));
      const range = (i: number) => (1 + i * SIZE) + "–" + Math.min((i + 1) * SIZE, filtered.length);
      const caption = title.textContent ?? "";
      input.placeholder = (message("ui-3003318e729a86") ?? "查找") + " · " + caption;
      input.setAttribute("aria-label", input.placeholder);
      toolbar.dataset.total = String(rows.length);
      count.textContent = filtered.length + " / " + rows.length;
      current.textContent = message("ui-4f049417ce1df8") ?? "活动订阅";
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
