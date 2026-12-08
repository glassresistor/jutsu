#!/usr/bin/env bash
# Phase E: build the pure-Rust core standalone, its unit tests, and the WASM
# binding for wasm32-unknown-unknown. No network / no wasm-pack required --
# wasm-bindgen is a normal dependency and the .wasm target is installed.
#
# Usage: scripts/build_wasm.sh [--skip-wasm]
set -euo pipefail
cd "$(dirname "$0")/.."

CORE=crates/jutsu-core

echo "== 1. pure-Rust core compiles standalone (no pyo3) =="
(cd "$CORE" && cargo build --no-default-features)

echo "== 2. native value/filter/test/evaluator unit tests (host) =="
(cd "$CORE" && cargo test --no-default-features)

if [[ "${1:-}" != "--skip-wasm" ]]; then
  echo "== 3. WASM binding compiles to wasm32-unknown-unknown =="
  (cd wasm && cargo build --release --target wasm32-unknown-unknown)

  echo "== 4. publish the module into js/dist for the JS layer + differential =="
  mkdir -p js/dist
  cp wasm/target/wasm32-unknown-unknown/release/jutsu_wasm.wasm js/dist/jutsu_wasm.wasm

  # Single-file browser bundle (skipped where node is unavailable, e.g. before
  # CI's setup-node step; the rust-wasm job builds it explicitly there).
  if command -v node >/dev/null 2>&1; then
    echo "== 5. single-file browser bundle (js/dist/jutsu-wasm-browser.mjs) =="
    node scripts/build_browser_bundle.mjs
  fi
fi

echo "== OK: Phase E rust/wasm layers build and test green =="
