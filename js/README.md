# @jutsu/core (JavaScript wrapper, Phase E)

A JavaScript package for the jutsu template engine. Two layers:

* **The JS value bridge** (`src/values.mjs`, `filters.mjs`, `tests.mjs`,
  `environment.mjs`) -- a standalone mirror of the python value/filter/test
  rules (slice E0), reachable without any backend through `callFilter` /
  `callTest` and the lookup primitives.
* **The WASM rendering path** (`src/wasm-backend.mjs` + the compiled
  `jutsu_wasm.wasm`) -- attaches as a selectable `Environment` backend and
  renders real templates through the pure-Rust evaluator (slices E5/E6). This
  is the engine that actually compiles+renders; it uses the *native Rust*
  filter/test subset, not the JS bridge registry above.

See PLAN_JS.md for the plan; STATUS.md tracks progress.

## Layout

    src/values.mjs      Undefined family, Markup/escape, str()/truthiness,
                        len/iter/eq/compare/contains bridge rules
    src/filters.mjs     ported filter subset + registry (filters.py mirror)
    src/tests.mjs       tests registry (tests.py mirror)
    src/environment.mjs Environment shell: registration, undefined factory,
                        autoescape, getitem/getattr, callFilter/callTest,
                        attachBackend/compile/render decline points
    src/index.mjs       public surface
    test/               node:test suites + golden.json replay harness

## Running the tests

    node --test js/test/          # from the repo root (no npm deps)
    python scripts/js_golden.py   # regenerate js/test/golden.json

The golden file is optional: without it the golden suites skip, and the
direct rule suites still run. With it present every CPython-captured case is
replayed against the JS bridge.

## Parity caveats (E0 scope)

These are deliberate deviations or approximations; each is pinned by a test
or documented here as required by decision D-E4:

1. **Python filters and extensions are NOT available in JS.** The ported
   subset is the documented Phase-E list (`upper/lower/join/length/default/
   escape` plus companions). Anything else is *absent* from the registry,
   never approximated -- `ABSENT_FILTERS`/`ABSENT_TESTS` enumerate the names
   that would exist under full parity.
2. **Type mapping.** `None <-> null` (JS `undefined` is not None); dicts are
   `Map` *or* plain object literals; tuples have no representation (tuple
   golden cases skip). Numeric dict keys need a `Map`: plain-object keys are
   strings, so `{1: 'a'}` becomes `new Map([[1,'a']])`.
3. **int/float indistinguishable.** JS cannot tell `1` from `1.0`, so the
   `integer`/`float` tests approximate via `Number.isInteger`; those two
   golden cases skip.
4. **Unicode character classes are ASCII-fast-pathed** where CPython uses
   full cased-letter tables (`str.islower`, title-casing internals) and
   whitespace code points in `trim`. BMP behavior matches; exotic code point
   sets are a known gap until the golden suites widen.
5. **No built-in attribute leakage.** Python's getattr finds `dict.keys` or
   `str.upper` as bound methods; the JS bridge resolves attributes only on
   plain objects and user class instances, never on Array/Map/Set/string/
   number built-ins (`Map.size`, `array.length` etc. must not surface into
   templates). This is a documented divergence from CPython, pinned in the
   lookup rule tests rather than golden.
6. **Comparison failure messages** carry CPython's operand-order quirks:
   `sorted()` names operands as `'int' and 'str'` (incoming-vs-earlier),
   while direct `>` probes name `'str' and 'int'`; both shapes are pinned.

## WASM rendering path -- filter/test parity (E5/E6)

When a template is rendered through the attached WASM backend it runs in the
pure-Rust evaluator (`crates/jutsu-core/src/rust_eval.rs`), which has its own
*fixed native* filter and test subset -- **not** the python `Environment`'s
registered filters/extensions, and *not* the JS bridge registry above. So for
the rendering path:

* **Python-registered filters and extensions are NOT available.** A filter or
  test name that is not in the native set declines cleanly (R1: never render a
  wrong answer) rather than approximating -- e.g. `{{ x|sum }}` declines, because
  `sum` is not ported natively.
* **Available filters:** upper, lower, capitalize, trim, string, length/count,
  abs, int, float, default/d, escape/e, first, last, reverse, list, sort, join,
  replace, map, select, reject, selectattr, rejectattr.
* **Available tests:** defined, undefined, none, boolean, false, true, string,
  integer, float, number, mapping, sequence, iterable, lower, upper, escaped
  (placeholder, always false), sameas, in, odd, even, divisibleby, and the
  comparison operators (==/!=/>/>=/</<= plus their `eq`/`ne`/`gt`/... aliases).
* **Deliberately absent** (decline, never approximate): filters `attr batch
  center dictsort filesizeformat forceescape format groupby indent items max min
  pprint random round safe slice striptags sum truncate unique urlencode urlize
  wordcount wordwrap xmlattr tojson`; test `callable`.

The exact lists are the source of truth: `ABSENT_FILTERS` /
`ABSENT_TESTS` in `crates/jutsu-core/src/rust_filters.rs` and `rust_tests.rs`.
The end-to-end subset is pinned by the 59-case python-vs-WASM differential
(`scripts/diff_rust_render.py`, wired into `tests/test_wasm_differential.py`).

## Decline, not guess (R1)

A JS `Environment` without an attached backend throws `EngineUnavailable`
on `compile()`/`render()` -- it does not ship a secret second interpreter.
Filters/tests/bridge rules are reachable standalone through
`callFilter`/`callTest` and the lookup primitives; template compilation is
E2's job over the wasm core.
