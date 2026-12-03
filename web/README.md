# QSMxT terminal

QSMxT itself (the `qsmxt` command line and TUI, built for WebAssembly) in the browser, with the
files kept in the browser, NiiVue viewers, the run and results views, and BIDS conversion through
the TUI. Deployed at `terminal/` beside qsmbly (staging: `/staging/terminal/`).

- `qsmxt-rev`: the QSMxT commit `qsmxt.wasm` is built from (the browser build is on QSMxT's
  `browser-tui-bridge` branch until it is merged; then this follows qsmbly's `qsmxt-engine` pin).
- Build: `npm run wasm -- path/to/QSMxT` (or copy a built `qsmxt.wasm` to `public/qsmxt/`), then
  `npm run build`; `npm run dev` serves it with the isolation headers.
- Cross-origin isolation (shared wasm memory) on a static host comes from `public/qsmxt-sw.js`,
  registered with this folder as its scope, the longest scope here, so qsmbly's own
  `coi-serviceworker.js` keeps its pages. It also caches the app for offline use.
