// The preview packages all resources locally, but loads only the source-language bridge up front.
export const raw = import.meta.glob<string>("../locales/zh-Hans.ftl", {
  eager: true,
  query: "?raw",
  import: "default",
});
export const deferred = import.meta.glob<string>([
  "../locales/*.ftl", "!../locales/zh-Hans.ftl",
], {
  query: "?raw",
  import: "default",
});
