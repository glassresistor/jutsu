#!/usr/bin/env python
"""Differential render check for the pyo3 RValue seam.

Renders a corpus of templates (numeric literals, arithmetic, comparisons,
filters, loops) through jutsu and diffs against upstream jinja2 3.1.6.  This
exercises the `Av::Val -> RValue -> python` conversion added for the WASM
target: if numeric round-tripping regressed, these would diverge.
"""
import sys
from jutsu import Environment as JEnv
import jinja2 as J2

CASES = [
    # (template, vars)
    ("{{ 42 }}", {}),
    ("{{ -7 }}", {}),
    ("{{ 3.5 }}", {}),
    ("{{ 1 + 2 }}", {}),
    ("{{ 7 / 2 }}", {}),
    ("{{ 7 // 2 }}", {}),
    ("{{ -7 // 2 }}", {}),
    ("{{ 7 % 3 }}", {}),
    ("{{ -7 % 3 }}", {}),
    ("{{ 2 * 3 }}", {}),
    ("{{ 10 - 4 }}", {}),
    ("{{ 'a' ~ 'b' }}", {}),
    ("{{ 5 > 3 and 1 < 2 }}", {}),
    ("{{ x + 1 }}", {"x": 10}),
    ("{{ x|length }}", {"x": [1, 2, 3]}),
    ("{{ x|int }}", {"x": "42"}),
    ("{{ x|float }}", {"x": "3.5"}),
    ("{{ x|upper }}", {"x": "hi"}),
    ("{{ x|default('z') }}", {}),
    ("{% for i in range(3) %}{{ i }}{% endfor %}", {}),
    ("{% if n > 5 %}big{% else %}small{% endif %}", {"n": 9}),
    ("{% set y = 2 * 3 %}{{ y }}", {}),
    ("{{ [1, 2, 3]|join(', ') }}", {}),
    ("{{ x|first }}", {"x": [10, 20]}),
    ("{{ 2 ** 3 if false else 4 }}", {}),
    ("{{ big }}", {"big": 123456789012345678901234567890}),  # > i128
    ("{{ small }}", {"small": 9223372036854775807}),  # i64 max
    ("{{ f }}", {"f": 0.1 + 0.2}),
    ("{{ n if n else 'nope' }}", {}),
    ("{{ x[0] }}", {"x": ["a", "b"]}),
    ("{{ d['k'] }}", {"d": {"k": 5}}),
]

jenv = JEnv()
j2env = J2.Environment()

fails = []
for tpl, vars in CASES:
    try:
        a = jenv.from_string(tpl).render(vars)
    except Exception as e:
        a = "ERR:" + type(e).__name__
    try:
        b = j2env.from_string(tpl).render(vars)
    except Exception as e:
        b = "ERR:" + type(e).__name__
    if a != b:
        fails.append((tpl, vars, a, b))

if fails:
    for tpl, vars, a, b in fails:
        print(f"MISMATCH {tpl!r} vars={vars}\n  jutsu : {a!r}\n  jinja2: {b!r}")
    print(f"\n{len(fails)} mismatches / {len(CASES)}")
    sys.exit(1)
print(f"OK: all {len(CASES)} cases match jinja2 3.1.6")
