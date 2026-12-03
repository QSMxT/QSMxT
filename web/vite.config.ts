import { defineConfig } from "vite";

// The page and its workers. `base: "./"` so the built page runs under any path (qsmbly's
// /terminal/ and /staging/terminal/). The dev server sends the cross-origin isolation headers that
// shared wasm memory needs; the built page gets them from its service worker (public/qsmxt-sw.js).
const isolation = { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" };

export default defineConfig({
  base: "./",
  // Stable file names (no content hashes): web/dist is committed, and a change then shows as a
  // diff of the files it touched (qsmxt web embeds it; the service worker revalidates them).
  build: {
    target: "esnext",
    rollupOptions: {
      output: { entryFileNames: "assets/[name].js", chunkFileNames: "assets/[name].js", assetFileNames: "assets/[name][extname]" },
    },
  },
  worker: { format: "es" },
  server: { headers: isolation },
  preview: { headers: isolation },
});
