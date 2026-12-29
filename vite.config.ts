import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// Only preview packaging opts in. The stable WebView must not ship Atlas assets or handlers.
// @ts-expect-error process is a nodejs global
const atlas = process.env.SERYLANE_PREVIEW_EDITION === "atlas";

// https://vite.dev/config/
export default defineConfig(async () => ({

  resolve: atlas ? { alias: { "./locale-sources": "/src/atlas-locales.ts" } } : undefined,
  plugins: atlas ? [{
    name: "serylane-atlas",
    // Bake the native night palette into the preview CSS at build time. No
    // runtime SVG manipulation, shader filter or second network request.
    enforce: "pre",
    transform(source, id) {
      if (!id.split("?", 1)[0].endsWith("/src/atlas-manager.css")) return;
      const asset = (file: string) => {
        const path = fileURLToPath(new URL("./src-gpui/assets/atlas/" + file, import.meta.url));
        this.addWatchFile(path);
        return readFileSync(path, "utf8");
      };
      let dusk = asset("pass.svg");
      for (const pair of asset("dusk.txt").trim().split(/\r?\n/)) {
        const [from, to] = pair.split(" ");
        if (!/^[\dA-F]{6} [\dA-F]{6}$/.test(pair)) throw new Error("Invalid Atlas palette");
        dusk = dusk.replaceAll(from, to);
      }
      return source.replace("/* atlas-dusk */ none", 'url("data:image/svg+xml,' + encodeURIComponent(dusk) + '")');
    },
    transformIndexHtml: {
      order: "pre",
      handler(html, ctx) {
        if (ctx.path !== "/" && ctx.path !== "/index.html" && ctx.path !== "/tests/fixtures/theme-preview.html") return html;
        return html
          .replace("<html ", '<html data-edition="atlas" ')
          .replace("<title>Serylane</title>", "<title>Serylane Atlas</title>")
          .replace(/(?:\.\.\/\.\.\/|\/)assets\/brand\/app-icon-128\.png/, "/src-gpui/assets/atlas/atlas.png")
          .replace("</head>", '<link rel="stylesheet" href="/src/atlas-manager.css" />\n  </head>')
          .replace("</body>", '<script type="module" src="/src/atlas-manager.ts"></script>\n  </body>');
      },
    },
  }] : [],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
