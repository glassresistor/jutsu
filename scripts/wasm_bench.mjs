// Benchmark the pure-Rust engine running in WASM (the E5/E6 standalone path).
//
// Measures end-to-end `render(source, vars)` cost -- tokenize + parse + evaluate
// all happen inside the wasm module on every call (there is no separate compile
// step exposed to JS, so "warm" and "cold" are the same thing here).  Prints a
// JSON object to stdout for scripts/bench_engines.py to fold into one table.
//
// Usage: node scripts/wasm_bench.mjs [N]

import { loadWasmBackend } from "../js/src/wasm-backend.mjs";

const N = parseInt(process.argv[2] ?? "3000", 10);
const backend = await loadWasmBackend();

// Templates in the intersection of all three engines (python, pyo3 rust-eval,
// pure-Rust) so the numbers are directly comparable.  STMT uses set+for+if only
// (no {% with %} / loop.*, which the pure-Rust subset declines by design).
const EXPR = "{{ a ~ b }}";
const STMT =
  "{% set x = 'X' %}{% for i in [1,2,3] %}"
  + "{% if i % 2 %}odd {{ i }}{% else %}even {{ i }}{% endif %}"
  + "{% endfor %}|{{ x }}|";
const EXPR_VARS = { a: "a", b: "b" };

function bench(src, vars) {
  // Warm up V8 JIT + any lazy wasm init.
  for (let i = 0; i < 200; i++) backend.render(src, vars);
  const t0 = process.hrtime.bigint();
  for (let i = 0; i < N; i++) backend.render(src, vars);
  const t1 = process.hrtime.bigint();
  return Number(t1 - t0) / N / 1e3; // ns/op -> us/op
}

const exprUs = bench(EXPR, EXPR_VARS);
const stmtUs = bench(STMT, {});

process.stdout.write(JSON.stringify({
  n: N,
  expr_us: exprUs,
  stmt_us: stmtUs,
  // sanity: the engine must actually render correctly
  expr_ok: backend.render(EXPR, EXPR_VARS) === "ab",
  stmt_ok: backend.render(STMT, {}).includes("odd"),
}));