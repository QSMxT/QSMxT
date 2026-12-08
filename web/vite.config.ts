import { rmSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

// The WebAssembly QSMxT (public/qsmxt/, for development; a static host such as QSMbly adds it
// at deploy time) stays out of the built page: web/dist is committed and embedded in the native
// binary, which never loads it.
const noWasmInDist = {
  name: "qsmxt-no-wasm-in-dist",
  closeBundle() {
    rmSync(fileURLToPath(new URL("dist/qsmxt", import.meta.url)), { recursive: true, force: true });
  },
};

// The page and its workers. `base: "./"` so the built page runs under any path (qsmbly's
// /terminal/ and /staging/terminal/). The dev server sends the cross-origin isolation headers that
// shared wasm memory needs; the built page gets them from its service worker (public/qsmxt-sw.js).
const isolation = { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" };

export default defineConfig({
  base: "./",
  plugins: [noWasmInDist],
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
