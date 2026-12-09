# Drop-in shim experiment (Phase F)

Goal: prove that a `jinja2/__init__.py` shim re-exporting jutsu lets jinja2's
*own* test suite run against the rust-served engine -- the ultimate parity gate.

## Shape

`dropin/jinja2/__init__.py` is a thin alias distribution: it imports
`jutsu.hotswap` and calls `enable()` at import time, so `import jinja2` resolves
to the jutsu module object (same mechanism as the opt-in hotswap; see
docs/HOTSWAP_JINJA2.md). Submodules follow automatically: `jinja2.environment`
-> `jutsu.environment`, etc. Identity holds: `jinja2 is jutsu`.

## What it is NOT

It is not a published `jinja2` package and does not claim to be one. It exists
to test the compatibility claim, not to ship a fork under jinja2's name.

## Verification

- `tests/test_dropin_shim.py` -- fresh subprocess with `src/` + `dropin/` on
  PYTHONPATH: asserts identity (`jinja2 is jutsu`), submodule aliasing, a real
  render through the alias, and that the shim does not disturb an already
  imported real jinja2.
- The forked suite in `tests/` runs against src/jutsu directly; running it with
  the shim on sys.path is the same claim via a different import path.
