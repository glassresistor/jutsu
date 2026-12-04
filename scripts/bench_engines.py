"""Cross-engine benchmark: python vs pyo3 rust-eval vs pure-Rust (WASM).

Times the same templates on all three engines that ship with jutsu:

  * **python**        -- the compiled interpreter (jutsu.Environment), cold and warm
  * **rust-pyo3**     -- the CPython-backed tree-walker (`rust_eval.evaluate` ->
                        `_jutsu.eval_parsed`), cold and warm (cached AST)
  * **rust-wasm**     -- the standalone pure-Rust engine (E5/E6) running in
                        Node via WASM; `render(source, vars)` does a full
                        tokenize+parse+evaluate per call (no separate compile step)

Templates are chosen from the intersection of all three engines' supported
subsets so the numbers are directly comparable.  The wasm engine is measured in
a Node subprocess (`scripts/wasm_bench.mjs`) and folded into one table.

Run directly:
    python scripts/bench_engines.py [N]
"""
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))

from jutsu.environment import Environment  # noqa: E402
from jutsu import rust_eval  # noqa: E402

N = int(sys.argv[1]) if len(sys.argv) > 1 else 3000

# Intersection templates (see scripts/wasm_bench.mjs for the matching defs).
EXPR = "{{ a ~ b }}"
STMT = (
    "{% set x = 'X' %}{% for i in [1,2,3] %}"
    "{% if i % 2 %}odd {{ i }}{% else %}even {{ i }}{% endif %}"
    "{% endfor %}|{{ x }}|"
)
EXPR_VARS = {"a": "a", "b": "b"}


def chrono(fn, n):
    fn()  # warm-up call
    t0 = time.perf_counter()
    for _ in range(n):
        fn()
    return (time.perf_counter() - t0) / n * 1e6


def bench_python(env, src, vars_):
    cold = chrono(lambda: env.from_string(src).render(vars_), N)
    tpl = env.from_string(src)
    warm = chrono(lambda: tpl.render(vars_), N)
    return {"cold": cold, "warm": warm}


def bench_pyo3(env, src, vars_):
    rust_eval._AST_CACHE.clear()
    counter = [0]
    def cold():
        counter[0] += 1
        # unique source per call -> bypasses the AST cache (true parse-each-time)
        rust_eval.evaluate(env, src + f"{{# c{counter[0]} #}}", variables=vars_)
    rust_eval._AST_CACHE.clear()
    cold_us = chrono(cold, N)
    rust_eval.evaluate(env, src, variables=vars_)  # prime the AST cache
    warm_us = chrono(lambda: rust_eval.evaluate(env, src, variables=vars_), N)
    return {"cold": cold_us, "warm": warm_us}


def bench_wasm(n):
    node = shutil.which("node")
    if not node:
        return None
    driver = ROOT / "scripts" / "wasm_bench.mjs"
    try:
        out = subprocess.run([node, str(driver), str(n)], capture_output=True,
                             text=True, cwd=str(ROOT), timeout=120)
        if out.returncode != 0:
            return {"error": out.stderr.strip()[-200:]}
        data = json.loads(out.stdout)
        return {"expr_us": data["expr_us"], "stmt_us": data["stmt_us"],
                "ok": data.get("expr_ok") and data.get("stmt_ok")}
    except Exception as e:  # noqa: BLE001
        return {"error": str(e)}


def main():
    env = Environment()
    results = {"n": N, "platform": sys.platform, "python": sys.version.split()[0]}

    for label, src, vars_ in [("expr", EXPR, EXPR_VARS), ("stmt", STMT, {})]:
        py = bench_python(env, src, vars_)
        try:
            rs = bench_pyo3(env, src, vars_)
        except Exception as e:  # noqa: BLE001
            rs = {"error": str(e)}
        results[label] = {"python": py, "rust_pyo3": rs}

    wasm = bench_wasm(N)
    if wasm and "error" not in wasm:
        results["wasm"] = {
            "expr_us": wasm["expr_us"],
            "stmt_us": wasm["stmt_us"],
            "ok": wasm["ok"],
        }
    else:
        results["wasm"] = {"error": (wasm or {}).get("error", "node unavailable")}

    # ------------------------------------------------------------- table
    print(f"\njutsu cross-engine benchmark  (N={N}, python {results['python']})")
    print(f"templates: expr={EXPR!r}  stmt=set+for+if (intersection subset)\n")
    hdr = f"{'engine':<24} {'metric':>8}   {'expr':>10}   {'stmt':>10}"
    print(hdr)
    print("-" * len(hdr))

    def fmt(v):
        return f"{v:.2f}" if isinstance(v, (int, float)) else "  err  "

    py_e, py_s = results["expr"]["python"], results["stmt"]["python"]
    print(f"{'python':<22} {'cold':>8}   {fmt(py_e['cold']):>10} us   {fmt(py_s['cold']):>10} us")
    print(f"{'':<22} {'warm':>8}   {fmt(py_e['warm']):>10} us   {fmt(py_s['warm']):>10} us")

    if "error" not in results["expr"]["rust_pyo3"]:
        rs_e, rs_s = results["expr"]["rust_pyo3"], results["stmt"]["rust_pyo3"]
        print(f"{'rust-pyo3 (eval_parsed)':<22} {'cold':>8}   {fmt(rs_e['cold']):>10} us   {fmt(rs_s['cold']):>10} us")
        print(f"{'':<22} {'warm':>8}   {fmt(rs_e['warm']):>10} us   {fmt(rs_s['warm']):>10} us")
    else:
        print(f"{'rust-pyo3 (eval_parsed)':<22} {'--':>8}   {results['expr']['rust_pyo3']['error']}")

    if "ok" in results.get("wasm", {}):
        w = results["wasm"]
        # wasm has one number per template (full parse+eval); show on both rows it applies to
        print(f"{'rust-wasm (pure)':<22} {'render':>8}   {fmt(w['expr_us']):>10} us   {fmt(w['stmt_us']):>10} us")
    else:
        print(f"{'rust-wasm (pure)':<22} {'--':>8}   {results.get('wasm', {}).get('error', 'n/a')}")

    print("\nunits: microseconds per operation.  lower is faster.")
    print("python warm = compiled template render; rust-pyo3 warm = evaluate() with cached AST;")
    print("rust-wasm render = full tokenize+parse+evaluate (no separate compile step).")

    # machine-readable copy for the report
    print("\n=== JSON ===")
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()