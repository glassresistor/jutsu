#!/usr/bin/env bash
# Phase E: JS layer test harness (no npm; node built-in test runner only).
# Usage: scripts/build_js.sh
set -euo pipefail
cd "$(dirname "$0")/../js"
echo "== @jutsu/core: node --test =="
node --test test/
