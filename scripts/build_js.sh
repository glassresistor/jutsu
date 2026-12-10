#!/usr/bin/env bash
# Phase E: JS layer test harness (no npm; node built-in test runner only).
# Usage: scripts/build_js.sh
set -euo pipefail
cd "$(dirname "$0")/../js"
echo "== @jutsu/core: node --test =="
# Explicit file list: Node < 23's test runner rejects directory arguments
# (it tries to execute the path as a module), so glob the test files.
node --test test/*.test.mjs
