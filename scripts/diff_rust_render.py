#!/usr/bin/env python
"""Differential render check: pure-Rust engine (via WASM) vs python jutsu.

Renders an identical corpus of templates through two engines and reports any
byte difference:

  * python ``jutsu.Environment`` (the reference compiled interpreter), and
  * the pure-Rust core running in Node via the hand-written WASM backend
    (``scripts/wasm_diff_driver.mjs`` -> ``js/src/wasm-backend.mjs``).

The WASM binary is the very same ``render()`` the JS package ships, so host
parity implies wasm parity for the supported subset (PROCESS_E.md step 5).
Exit code 0 == full byte-for-byte agreement.

Only JSON-serializable vars are used (int/float/str/bool/None/list/dict).  The
corpus is confined to the native engine's *supported subset* (see
``crates/jutsu-core/src/rust_eval.rs``): cross-template nodes, macros and
tuple values are deliberately excluded because both engines would render them
but the native one declines them by design (R1: it raises, it does not
approximate).  Out-of-i128 integers are likewise excluded -- JS numbers are
IEEE-754, so a 39-digit int cannot round-trip identically (decision D-E7).
"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WASM_DIST = os.path.join(ROOT, "js", "dist", "jutsu_wasm.wasm")
WASM_TARGET = os.path.join(
    ROOT, "wasm", "target", "wasm32-unknown-unknown", "release", "jutsu_wasm.wasm"
)
DRIVER = os.path.join(ROOT, "scripts", "wasm_diff_driver.mjs")

# (template, vars, autoescape?) -- all within the native supported subset.
CASES = [
    # --- plain text / interpolation -------------------------------------
    ("hello world", {}, False),
    ("a\nb\nc", {}, False),
    ("{{ name }}!", {"name": "world"}, False),
    ("[{{ missing }}]", {}, False),          # undefined -> empty
    ("{{ 42 }}", {}, False),
    ("{{ -7 }}", {}, False),
    ("{{ 3.5 }}", {}, False),
    # --- arithmetic (int-preserving) ------------------------------------
    ("{{ 1 + 2 }}", {}, False),
    ("{{ 7 / 2 }}", {}, False),              # true div -> float
    ("{{ 7 // 2 }}", {}, False),
    ("{{ -7 // 2 }}", {}, False),            # floor toward -inf
    ("{{ 7 % 3 }}", {}, False),
    ("{{ -7 % 3 }}", {}, False),             # python sign rule
    ("{{ 2 ** 10 }}", {}, False),
    ("{{ x * 3 + 1 }}", {"x": 4}, False),
    ("{{ 'a' ~ 'b' }}", {}, False),          # tilde concat
    ("{{ 1 ~ '-' ~ 2 }}", {}, False),
    # --- comparisons / boolean ------------------------------------------
    ("{{ 'yes' if n > 5 else 'no' }}", {"n": 9}, False),
    ("{{ 'yes' if n > 5 else 'no' }}", {"n": 1}, False),
    ("{{ 1 == 1 and 2 < 3 }}", {}, False),
    ("{{ not false }}", {}, False),
    ("{{ 'ok' if 1 < 2 < 3 else 'no' }}", {}, False),   # chained
    ("{{ n if n else 'nope' }}", {"n": 0}, False),      # falsy -> else
    ("{{ 2 in xs }}", {"xs": [1, 2, 3]}, False),
    ("{{ 9 in xs }}", {"xs": [1, 2, 3]}, False),
    ("{{ 'a' in 'banana' }}", {}, False),
    # --- filters --------------------------------------------------------
    ("{{ x|upper }}", {"x": "hi"}, False),
    ("{{ x|lower }}", {"x": "HI"}, False),
    ("{{ x|length }}", {"x": [1, 2, 3]}, False),
    ("{{ x|int }}", {"x": "42"}, False),
    ("{{ x|float }}", {"x": "3.5"}, False),
    ("{{ x|default('z') }}", {}, False),
    ("{{ [1, 2, 3]|join(', ') }}", {}, False),
    ("{{ [3, 1, 2]|sort|join('-') }}", {}, False),
    ("{{ x|first }}", {"x": [10, 20]}, False),
    ("{{ x|last }}", {"x": [10, 20]}, False),
    ("{{ '42'|int + 1 }}", {}, False),
    # --- tests ----------------------------------------------------------
    ("{{ 'y' if x is defined else 'n' }}", {"x": 1}, False),
    ("{{ 'y' if x is undefined else 'n' }}", {}, False),
    ("{{ 3 is odd }}", {}, False),
    ("{{ 4 is even }}", {}, False),
    ("{{ 2 > 1 }}", {}, False),
    # --- set / if / for -------------------------------------------------
    ("{% set y = 2 * 3 %}{{ y }}", {}, False),
    ("{% set a, b = [1, 2] %}{{ a }}-{{ b }}", {}, False),
    ("{% if n > 5 %}big{% elif n > 2 %}mid{% else %}small{% endif %}", {"n": 9}, False),
    ("{% if n > 5 %}big{% elif n > 2 %}mid{% else %}small{% endif %}", {"n": 3}, False),
    ("{% if n > 5 %}big{% elif n > 2 %}mid{% else %}small{% endif %}", {"n": 1}, False),
    ("{% for x in xs %}{{ x }}{% endfor %}", {"xs": ["a", "b", "c"]}, False),
    ("{% for x in xs %}{{ x }}{% else %}none{% endfor %}", {"xs": []}, False),
    ("{% for x in xs if x > 2 %}{{ x }}{% endfor %}", {"xs": [1, 2, 3, 4]}, False),
    ("{% for i in range(3) %}{{ i }}{% endfor %}", {}, False),
    ("{% for i in range(2, 5) %}{{ i }}{% endfor %}", {}, False),
    # --- literals / lookups ---------------------------------------------
    ("{{ [1, 2, 3]|join(', ') }}", {}, False),
    ("{{ {'a': 7}['a'] }}", {}, False),
    ("{{ xs[0] }}", {"xs": ["a", "b"]}, False),
    ("{{ xs[-1] }}", {"xs": ["a", "b"]}, False),
    ("{{ d['k'] }}", {"d": {"k": 5}}, False),
    # --- autoescape -----------------------------------------------------
    ("{{ x }}", {"x": "<a>&'b'"}, True),
    ("{% for c in '<&>'|list %}{{ c }}{% endfor %}", {}, True),
]


def ensure_wasm():
    if os.path.exists(WASM_DIST):
        return
    if os.path.exists(WASM_TARGET):
        os.makedirs(os.path.dirname(WASM_DIST), exist_ok=True)
        import shutil
        shutil.copyfile(WASM_TARGET, WASM_DIST)
        return
    sys.stderr.write(
        "WASM module not found. Build it first:\n"
        "  bash scripts/build_wasm.sh\n"
    )
    sys.exit(2)


def render_python(cases):
    from jutsu import Environment
    out = []
    for tpl, vars_, ae in cases:
        env = Environment(autoescape=ae)
        try:
            out.append(env.from_string(tpl).render(vars_))
        except Exception as e:  # noqa: BLE001 - mirror the driver's ERR form
            out.append("ERR:" + type(e).__name__)
    return out


def render_wasm(cases):
    payload = json.dumps(
        [{"t": t, "v": v, "ae": bool(ae)} for (t, v, ae) in cases]
    )
    proc = subprocess.run(
        ["node", DRIVER], input=payload, capture_output=True,
        text=True, cwd=ROOT,
    )
    if proc.returncode != 0:
        sys.stderr.write("node driver failed:\n" + proc.stderr)
        sys.exit(2)
    return json.loads(proc.stdout)


def main():
    ensure_wasm()
    py = render_python(CASES)
    wasm = render_wasm(CASES)
    if len(py) != len(wasm):
        sys.stderr.write(f"result count mismatch: {len(py)} vs {len(wasm)}\n")
        sys.exit(1)

    fails = []
    for (tpl, vars_, ae), a, b in zip(CASES, py, wasm):
        if a != b:
            fails.append((tpl, vars_, ae, a, b))
    if fails:
        for tpl, vars_, ae, a, b in fails:
            print(f"MISMATCH {tpl!r} vars={vars_!r} autoescape={ae}")
            print(f"  python jutsu: {a!r}")
            print(f"  wasm rust   : {b!r}")
        print(f"\n{len(fails)} mismatches / {len(CASES)}")
        sys.exit(1)
    print(f"OK: all {len(CASES)} cases match byte-for-byte (python jutsu == wasm rust)")


if __name__ == "__main__":
    main()