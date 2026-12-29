// Stable shells keep all language packs in the entry chunk, as before.
export const raw = import.meta.glob<string>("../locales/*.ftl", {
  eager: true,
  query: "?raw",
  import: "default",
});
export const deferred: Record<string, () => Promise<string>> = {};
