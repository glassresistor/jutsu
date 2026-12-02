#!/usr/bin/env bash
# Run the jutsu python test suite.
#
# IMPORTANT: do NOT set PYTHONPATH here.  This sandbox injects its package dir
# into sys.path via a startup hook that is *disabled* the moment PYTHONPATH is
# exported, which breaks `import trio` in tests/conftest.py.  pytest adds
# `src` itself via pyproject's `[tool.pytest] pythonpath`, so nothing extra is
# needed.
cd "$(dirname "$0")/.."
python -m pytest -q "$@"
