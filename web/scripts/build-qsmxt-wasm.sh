#!/usr/bin/env bash
# Builds public/qsmxt/qsmxt.wasm, which qsmxt.html runs, from a QSMxT checkout with the browser
# build (QSMxT branch browser-wasm): qsmxt for wasm32-wasip1-threads with SIMD and deep learning
# (tract), then without its custom sections, then through wasm-opt when binaryen is installed.
#
#   scripts/build-qsmxt-wasm.sh [path/to/QSMxT]     (default: $QSMXT_DIR, else ../QSMxT)
#
# The wasm (~40 MB) is not committed. For production it would be a QSMxT release asset
# (qsmxt-wasm32-wasip1-threads.wasm), which the page loads with ?wasm=URL or from its own copy.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
qsmxt="${1:-${QSMXT_DIR:-$here/../QSMxT}}"
target=wasm32-wasip1-threads
rustup target add "$target" >/dev/null 2>&1 || true
(cd "$qsmxt" && RUSTFLAGS="-C target-feature=+simd128" cargo build --release --target "$target" --features qsm-core/simd)
mkdir -p "$here/public/qsmxt"
out="$here/public/qsmxt/qsmxt.wasm"
node "$here/scripts/strip-wasm.mjs" "$qsmxt/target/$target/release/qsmxt.wasm" "$out"
if command -v wasm-opt >/dev/null; then
  wasm-opt -O2 --enable-threads --enable-simd --enable-bulk-memory --enable-mutable-globals \
    --enable-sign-ext --enable-nontrapping-float-to-int "$out" -o "$out.opt" && mv "$out.opt" "$out"
else
  echo "wasm-opt not found (binaryen): shipping the unoptimised module" >&2
fi
ls -l "$out"
