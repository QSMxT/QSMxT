# The QSMxT page

QSMxT's browser page: the `qsmxt` command line and TUI in a terminal, the files, NiiVue viewers,
the run and results views, and BIDS conversion through the TUI. One page, two back ends
(`src/backend/`):

- **Native** (`qsmxt web`): the release binary embeds the page's build (`dist/`) and runs
  QSMxT on the server's files. The page talks to it over protocol v1
  (`crates/qsmxt-protocol/PROTOCOL.md`).
- **In the browser** (served statically, e.g. by [QSMbly](https://astewartau.github.io/qsmbly/), or `?backend=wasm`):
  QSMxT built for WebAssembly (WASI with threads) runs in the page on files kept in the browser.
  One long-lived `qsmxt serve` answers the protocol's query methods there.

Development:

- `npm run wasm` builds `public/qsmxt/qsmxt.wasm` from this checkout (or copy a built one there).
  It is never committed and stays out of `dist/`. Each release attaches it, gzipped, with `dist/`
  (`qsmxt-<tag>-wasm32-wasip1-threads.wasm.gz`, `qsmxt-<tag>-web-dist.tar.gz`), so a static host
  needs no Rust. The page inflates a gzipped module itself; a host names it with
  `<meta name="qsmxt-wasm" content="qsmxt/qsmxt.wasm.gz">` or `?wasm=URL`.
- `npm run dev` serves the page with the cross-origin isolation headers. On a static host the
  isolation comes from `public/qsmxt-sw.js`.
- `npm ci && npm run build` writes `dist/`. It is not committed: `build.rs` embeds it in the
  `qsmxt` binary when it is there, so build it before `cargo build` (cargo picks up a new or
  changed `dist/` by itself). Without it `qsmxt web` serves a page saying how to build it;
  `qsmxt web --ui web/dist` serves `dist/` from disk instead, with no Rust rebuild. CI builds
  and tests the page; the release workflow builds it once for every binary and the
  `qsmxt-<tag>-web-dist.tar.gz` asset.
- `npm test` runs the model tests.
