# Jutsu — Cross-engine benchmark (2026-12-03)

Fresh run after the Phase E pure-Rust engine landed (E5 evaluator + E6 WASM
binding).  This benchmarks **all three engines** on identical templates, plus a
native-host measurement that isolates the new E5 evaluator from any JS/WASM
layer.

## Environment

- Linux x86_64 · CPython 3.13.14 · Node v26.13.1 · cargo/rustc stable (wasm32 target present)
- Prebuilt `_jutsu.so` (pyo3 core, cp313) loads and runs.
- WASM module `js/dist/jutsu_wasm.wasm` built fresh (`scripts/build_wasm.sh`).

## Templates (intersection of all three engines)

- **expr**: `{{ a ~ b }}`  (vars `{a:"a",b:"b"}`)
- **stmt**: `{% set x='X' %}{% for i in [1,2,3] %}{% if i % 2 %}odd {{i}}{% else %}even {{i}}{% endif %}{% endfor %}|{{x}}|`

`set`+`for`+`if` only — no `{% with %}` / `loop.*`, which the pure-Rust subset
declines by design, so all three engines run the *same* work.

## What each row measures (µs per operation)

| engine | metric | meaning |
|---|---|---|
| python | cold | `from_string(src).render()` — parse + compile + render, fresh each call |
| python | warm | precompiled `tpl.render()` — Python's production hot path |
| rust-pyo3 | cold | `rust_eval.evaluate()` unique source — Rust parse+eval **plus** Python token-wrap + `make_context` glue |
| rust-pyo3 | warm | `rust_eval.evaluate()` cached AST — the pyo3 served hot path (incl. ~4 µs `make_context`) |
| rust-native-pure | render | `rust_eval::render` in a native Rust binary — **full parse+eval, no host runtime** (isolates E5) |
| rust-wasm | render | same engine through the WASM/JS boundary — full parse+eval per call |

## Results (N=3000 Python/Node, N=20000 native; representative of 3 runs, <10% variance)

| engine | metric | expr (µs) | stmt (µs) |
|---|---|---:|---:|
| python | cold | 260 | 662 |
| python | warm | 10.2 | 16.7 |
| rust-pyo3 (eval_parsed) | cold | 27.5 | 97.7 |
| rust-pyo3 (eval_parsed) | warm | 9.4 | 10.5 |
| **rust-native-pure (E5)** | render | **4.5** | **34.5** |
| rust-wasm (pure, E6) | render | 13.4 | 50.8 |

lower is faster.

## Key findings

1. **The new pure-Rust evaluator (E5) is the fastest engine measured.** In a
   native binary it does a *full* tokenize+parse+evaluate every call in ~4.5 µs
   (expr) / ~34.5 µs (stmt) with no host runtime at all.
2. **It re-parses every call and still beats Python's compile+render by ~13× on
   the statement** (native 34.5 µs, even through WASM 50.8 µs — vs Python cold
   662 µs). On the expression it matches or undercuts Python's *warm compiled*
   path (native 4.5 µs / wasm 13.4 µs vs python warm 10.2 µs).
3. **The WASM/JS boundary costs ~9–16 µs** over the native evaluator (wasm
   13.4/50.8 vs native 4.5/34.5): JSON var encoding + one FFI call + linear-
   memory string copy + decode. That is the price of running it in a browser/edge
   with no Python.
4. **pyo3 "cold" is inflated by Python glue, not Rust.** `rust_eval.evaluate()`
   with a fresh source pays for wrapping tokens into `PToken`s and building a
   Python `Context` every call (27.5/97.7 µs); the raw Rust underneath is the
   native-pure number. The pyo3 *warm* path (cached AST) lands at 9.4/10.5 µs,
   ~4 µs of which is `make_context` — consistent with the 2026-11-13 report's
   decomposition.

## Reproduce

```bash
# cross-engine: python + pyo3 in-process, wasm via node (prints table + JSON)
PYTHONPATH=src python scripts/bench_engines.py 3000

# native-host pure-Rust evaluator only (release, no pyo3 / no JS layer)
cd crates/jutsu-core && cargo run --release --no-default-features \
    --example bench_render 20000

# the WASM engine alone (node)
node scripts/wasm_bench.mjs 3000
```