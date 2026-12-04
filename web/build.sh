#!/bin/sh
# Build the browser crate and emit the ES module web/shell.js imports.
# wasm-bindgen must be the same version as the wasm-bindgen crate in Cargo.lock.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$root"
profile=debug
extra=
if [ "${1:-}" = "--release" ]; then
  profile=release
  extra=--release
fi
cargo build -p nf-web --target wasm32-unknown-unknown $extra
wasm-bindgen "$root/target/wasm32-unknown-unknown/$profile/nf_web.wasm" \
  --out-dir "$root/web/pkg" --target web
