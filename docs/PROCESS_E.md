# Process: Phase E (JavaScript / WASM)

This is the operating process for Phase E. It defines the layers, how each is
built and tested in this environment (no npm, no wasm-pack, no network at build
time), the decision log, and the gates a slice must clear before it is called
done. Read this before touching anything under `js/`, `wasm/`, or the core's
non-pyo3 surface.

## The layers, bottom-up

```
  node / browser   @jutsu/core (js/)         value bridge + Environment + backend glue
        │                 attachBackend(wasm)
  ┌────▼──────────────────────────────────────────────────────────────────┐
  │  jutsu-wasm (wasm/)  wasm-bindgen: render(source, vars) -> Result<..>  │
  ├───────────────────────────────────────────────────────────────────────┤
  │  jutsu-core --no-default-features  (pure Rust, NO pyo3)                │
  │    lexer.rs            pure-Rust tokenizer (string tokens)             │
  │    parser.rs           Av AST; numbers are native RValue              │
  │    values.rs           RValue: truthiness / str() / compare / lookup   │
  │    rust_filters.rs     native filters (parallel to js/src/filters.mjs) │
  │    rust_tests.rs       native tests   (parallel to js/src/tests.mjs)   │
  │    rust_eval.rs        tree-walking evaluator over Av + RValue         │
  └───────────────────────────────────────────────────────────────────────┘
```

The **same** `lexer`/`parser` the Python extension uses are reused for WASM; only
the value representation (`RValue`) and the evaluator differ. The pyo3-backed
evaluator (`eval.rs`) is untouched except at its one numeric seam.

## Build & test in this environment

No npm, no wasm-pack, no network. Everything below runs offline against the
installed toolchain (node v26, cargo 1.99, targets `x86_64-unknown-linux-gnu`
and `wasm32-unknown-unknown`).

```bash
# 1. JS layer (value bridge / filters / tests / Environment scaffold)
cd js && node --test test/            # must be green

# 2. Pure-Rust core compiles standalone (no pyo3) — the E1 gate
cd crates/jutsu-core && cargo build --no-default-features

# 3. Native Rust value/filter/test/evaluator unit tests (host)
cd crates/jutsu-core && cargo test --no-default-features

# 4. WASM binding compiles to wasm (verifies the js-facing surface builds)
cd wasm && cargo build --release --target wasm32-unknown-unknown

# 5. Differential: rust engine vs python jutsu, same templates
cd <repo> && python scripts/diff_rust_render.py   # exit 0 == parity
```

Step 5 is the *trust* step: it renders an identical template corpus through
python `jutsu` and through the pure-Rust engine (via a small native CLI in
`wasm/`) and reports any byte difference. The WASM binary exposed to JS calls
the very same `render()` that this harness drives, so host parity implies wasm
parity for the supported subset.

## Decision log

* **D-E1 (unchanged):** bridge is hand-written, differential-tested against
  CPython goldens; no codegen from python type hints.
* **D-E2 (unchanged):** no npm dependency footprint in `js/`; node built-ins only.
* **D-E3 (extended):** the JS `Environment` declines compile/render *until a
  backend is attached*. The backend is now real: `wasm.render(source, vars)`
  over the pure-Rust engine. No secret second interpreter — it is the same core.
* **D-E5 (new): the core compiles without pyo3.** `pyo3` is a cargo feature
  (default on for the python wheel). The non-pyo3 build is the WASM target and
  must always compile; CI gates it. Numeric literals are carried as native
  `RValue`, not `Arc<Py<PyAny>>`; the pyo3 boundary converts at `to_ptokens` /
  `av_to_py`.
* **D-E6 (new): one evaluator per host.** The pyo3 path keeps `eval.rs`
  (live python objects). The non-pyo3 path uses `rust_eval.rs` over native
  `RValue` + native filters. They share the `Av` AST and the lexer/parser.
* **D-E7 (new): integer width.** Native `RValue::Int` is `i128`. The pyo3 path
  preserves arbitrary-precision ints via an `IntBig(String)` variant so the
  python wheel stays byte-exact; the native/WASM path scopes to `i128` and
documents out-of-range integers as unsupported (the JS bridge already treats
numbers as IEEE-754, so this is at least as capable).
* **D-E8 (new): hotswap jinja2.** A config/install setting plus a `jinja2`
  alias package that re-exports `jutsu`, so `import jinja2` yields the rust-
  served engine and existing extensions keep working. See
  docs/HOTSWAP_JINJA2.md.

## Slice gates (a slice is done when)

* **E0 (JS scaffold):** value/filter/test/Environment suites green under
  `node --test`; pass-kind + lookup-matrix rule suites present; every CPython-
  borrowed semantic has a named JS rule + test.
* **E1 (core decoupling):** `cargo build --no-default-features` succeeds and the
  python wheel still builds with pyo3 default-on; full python suite green.
* **E2 (rust engine usable from js):** native filters/tests/evaluator unit
tests green; WASM binding compiles to wasm; differential harness step 5 reports
zero mismatches on the supported subset; `js` renders a real template through
the attached backend in node without python.
* **E3 (packaging):** node package + web bundle buildable; parity caveats
documented (python filters/extensions NOT available in js).

## Supported-subset contract (rust_eval.rs)
The native evaluator serves a documented subset and declines everything else
with a typed error (R1: never render a wrong answer). Current supported set is
listed in `crates/jutsu-core/src/rust_eval.rs` header; anything outside it must
raise, not approximate.
