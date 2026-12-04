#!/usr/bin/env python
"""Standalone verification for the jinja2->jutsu hotswap (decision D-E8).

Runs in a fresh interpreter: enables the alias, then proves ``import jinja2``
yields the jutsu engine (identity + a real render), that submodules follow,
and that disable() restores.  Exits 0 on success.  No pytest/trio needed.
"""
import os
import subprocess
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "src"))

import jutsu  # noqa: E402
from jutsu import hotswap  # noqa: E402

failures = []


def check(label, cond):
    print(("ok  " if cond else "FAIL") + " - " + label)
    if not cond:
        failures.append(label)


# --- env-var self-enable (fresh subprocess) -------------------------------
_env = dict(os.environ, JUTSU_HOTSWAP_JINJA2="1", PYTHONPATH=os.path.join(
    os.path.dirname(__file__), "..", "src"))
_env_out = subprocess.run(
    [sys.executable, "-c",
     "import sys,os; src=os.environ['PYTHONPATH']; import jutsu.hotswap as h; "
     "import jinja2; print('OK' if (h.enabled() and jinja2 is __import__('jutsu')) else 'BAD')"],
    env=_env, capture_output=True, text=True,
)
check("JUTSU_HOTSWAP_JINJA2=1 self-enables on import", _env_out.stdout.strip() == "OK")


# --- enable the alias before any `import jinja2` ------------------------
hotswap.enable()
check("enabled() is True", hotswap.enabled())

import jinja2  # noqa: E402  (must resolve to jutsu now)

check("jinja2 IS the jutsu module object", jinja2 is jutsu)
check("jinja2.Environment is jutsu.Environment", jinja2.Environment is jutsu.Environment)
check("jinja2.__name__ alias kept as 'jinja2' in sys.modules",
      "jinja2" in sys.modules and sys.modules["jinja2"] is jutsu)

# `from jinja2 import X` works through the alias.
from jinja2 import Environment as JEnv  # noqa: E402
check("from jinja2 import Environment", JEnv is jutsu.Environment)

# Submodule following: jinja2.environment -> jutsu.environment.
import jinja2.environment as je  # noqa: E402
import jutsu.environment as jte  # noqa: E402
check("jinja2.environment is jutsu.environment", je is jte)

# A real render through the aliased name.
tpl = JEnv().from_string("Hello {{ name }}! {% for i in range(3) %}{{ i }}{% endfor %}")
out = tpl.render(name="world")
check(f"render through aliased jinja2 ({out!r})", out == "Hello world! 012")

# --- disable restores ----------------------------------------------------
hotswap.disable()
check("enabled() is False after disable", not hotswap.enabled())
check("jinja2 removed from sys.modules by disable", "jinja2" not in sys.modules)

print()
if failures:
    print(f"{len(failures)} hotswap checks FAILED")
    sys.exit(1)
print("OK: all hotswap checks passed")