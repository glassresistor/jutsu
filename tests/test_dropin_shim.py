"""Drop-in shim experiment (Phase F): a `jinja2` alias package re-exporting jutsu.

The proof runs in a **fresh subprocess** so that an already-imported or
already-installed real ``jinja2`` cannot mask the import path -- this is exactly
the condition a real application starts in.  No rust core required: rendering
through the alias uses the normal engine, so these pass in both CI jobs.
"""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
DROPIN = ROOT / "dropin"


def _probe(code: str, extra_env=None) -> subprocess.CompletedProcess:
    env = {**os.environ, "PYTHONPATH": f"{SRC}{os.pathsep}{DROPIN}"}
    if extra_env:
        env.update(extra_env)
    return subprocess.run(
        [sys.executable, "-c", code], capture_output=True, text=True, env=env,
    )


def test_shim_alias_identity_and_render():
    """`import jinja2` yields the jutsu module object; submodules follow."""
    code = (
        "import sys, os\n"
        "sys.path.insert(0, os.environ['PYTHONPATH'].split(os.pathsep)[1])\n"
        "import jinja2\n"
        "import jutsu\n"
        "assert jinja2 is jutsu, 'shim did not alias jinja2 to jutsu'\n"
        "assert jinja2.Environment is jutsu.Environment\n"
        "from jinja2 import Environment as JEnv\n"
        "assert JEnv is jutsu.Environment\n"
        "import jinja2.environment as je, jutsu.environment as jte\n"
        "assert je is jte\n"
        "out = jinja2.Environment().from_string('Hi {{ n }}!').render(n='X')\n"
        "assert out == 'Hi X!', repr(out)\n"
        "print('OK')\n"
    )
    p = _probe(code)
    assert p.stdout.strip() == "OK", f"shim probe failed:\nstdout={p.stdout}\nstderr={p.stderr}"


def test_shim_does_not_disturb_imported_real_jinja2():
    """A real jinja2 already in sys.modules is left untouched by the shim."""
    code = (
        "import sys, os\n"
        "sys.path.insert(0, os.environ['PYTHONPATH'].split(os.pathsep)[1])\n"
        "import jinja2 as real_jinja2\n"
        "real_file = real_jinja2.__file__\n"
        "import jutsu.hotswap as hs\n"
        "hs.enable()\n"
        "import jinja2 as after\n"
        "assert after is real_jinja2, 'shim replaced an already-imported real jinja2'\n"
        "assert after.__file__ == real_file\n"
        "print('OK')\n"
    )
    p = _probe(code)
    assert p.stdout.strip() == "OK", f"shim probe failed:\nstdout={p.stdout}\nstderr={p.stderr}"
