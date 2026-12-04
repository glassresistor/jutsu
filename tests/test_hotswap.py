"""Tests for the jinja2 -> jutsu hotswap (decision D-E8, `jutsu.hotswap`).

The alias proof runs in a **fresh subprocess** so that an already-imported or
already-installed ``jinja2`` cannot mask the import hook -- this is exactly the
condition a real application starts in.  A separate in-process test checks the
``enable``/``disable``/``enabled`` mechanics without ever importing jinja2 here,
so it never pollutes the pytest process's module cache.

No rust core required: hotswap aliases the package name, and rendering through
the alias uses the normal (python) engine, so these pass in both the pure-python
and rust-core CI jobs.
"""
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"


def _probe(code: str, extra_env=None) -> subprocess.CompletedProcess:
    env = {**os.environ, "PYTHONPATH": str(SRC)}
    if extra_env:
        env.update(extra_env)
    return subprocess.run(
        [sys.executable, "-c", code], capture_output=True, text=True, env=env,
    )


# --------------------------------------------------------------- alias proof

def test_alias_identity_fromimport_submodule_and_render():
    """`import jinja2` yields the jutsu module object; `from ... import`,
    submodule following and a real render all work through the alias."""
    code = (
        "import sys, os\n"
        "sys.path.insert(0, os.environ['PYTHONPATH'])\n"
        "import jutsu\n"
        "from jutsu import hotswap\n"
        "hotswap.enable()\n"
        "assert hotswap.enabled(), 'enable() did not take effect'\n"
        "import jinja2\n"
        "assert jinja2 is jutsu, 'jinja2 is not the jutsu module object'\n"
        "assert jinja2.Environment is jutsu.Environment, 'Environment mismatch'\n"
        "from jinja2 import Environment as JEnv\n"
        "assert JEnv is jutsu.Environment, 'from-import mismatch'\n"
        "import jinja2.environment as je, jutsu.environment as jte\n"
        "assert je is jte, 'submodule following failed'\n"
        "out = jinja2.Environment().from_string('Hi {{ n }}!').render(n='X')\n"
        "assert out == 'Hi X!', repr(out)\n"
        "print('OK')\n"
    )
    p = _probe(code)
    assert p.stdout.strip() == "OK", f"alias probe failed:\nstdout={p.stdout}\nstderr={p.stderr}"


def test_env_var_self_enable():
    """JUTSU_HOTSWAP_JINJA2=1 makes `import jutsu.hotswap` self-enable."""
    code = (
        "import sys, os\n"
        "sys.path.insert(0, os.environ['PYTHONPATH'])\n"
        "import jutsu.hotswap as h\n"
        "assert h.enabled(), 'env var did not self-enable'\n"
        "import jinja2\n"
        "assert jinja2 is __import__('jutsu'), 'alias failed under env var'\n"
        "print('OK')\n"
    )
    p = _probe(code, {"JUTSU_HOTSWAP_JINJA2": "1"})
    assert p.stdout.strip() == "OK", f"env-var probe failed:\nstdout={p.stdout}\nstderr={p.stderr}"


def test_disable_removes_aliased_names():
    code = (
        "import sys, os\n"
        "sys.path.insert(0, os.environ['PYTHONPATH'])\n"
        "from jutsu import hotswap\n"
        "hotswap.enable()\n"
        "import jinja2\n"
        "assert 'jinja2' in sys.modules\n"
        "hotswap.disable()\n"
        "assert not hotswap.enabled()\n"
        "assert 'jinja2' not in sys.modules, 'disable left jinja2 in sys.modules'\n"
        "print('OK')\n"
    )
    p = _probe(code)
    assert p.stdout.strip() == "OK", f"disable probe failed:\nstdout={p.stdout}\nstderr={p.stderr}"


# ------------------------------------------------------ in-process mechanics

def test_enable_disable_mechanics():
    """enable/disable are idempotent and leave no jinja2 names behind.

    Runs in the pytest process but never imports jinja2, so it cannot be masked
    by (or mask) an already-loaded module; cleanup is guaranteed by finally.
    """
    from jutsu import hotswap

    try:
        assert not hotswap.enabled()
        hotswap.enable()
        assert hotswap.enabled()
        hotswap.enable()  # idempotent: second call is a no-op
        assert hotswap.enabled()
        # the finder is actually installed on the meta path
        assert any(f is hotswap._FINDER for f in sys.meta_path)
    finally:
        hotswap.disable()
    assert not hotswap.enabled()
    assert not any(name == "jinja2" or name.startswith("jinja2.")
                   for name in sys.modules)