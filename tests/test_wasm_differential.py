"""Pytest wrapper for the pure-Rust (WASM) vs python jutsu differential.

This wires the byte-for-byte parity check into the pytest suite so it runs as
part of ``python -m pytest`` instead of only via a separate script.  The corpus
and the two renderers live in ``scripts/diff_rust_render.py`` (the canonical
source); this module imports them so there is one list to maintain.

It skips -- rather than fails -- when Node or the built WASM module are not
present, so it runs only where the rust-wasm CI job builds them and stays green
(skipped) in the pure-python / rust-core jobs that have neither.
"""
import os
import shutil
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
WASM_DIST = ROOT / "js" / "dist" / "jutsu_wasm.wasm"

node = shutil.which("node")
wasm_present = WASM_DIST.exists()

# Import the canonical corpus + renderers from the script (module-level code is
# side-effect free: main() is guarded by __name__).
sys.path.insert(0, str(ROOT / "scripts"))
import diff_rust_render as drr  # noqa: E402

pytestmark = pytest.mark.skipif(
    node is None or not wasm_present,
    reason="node and/or the built WASM module are unavailable "
           "(run scripts/build_wasm.sh)",
)


def test_python_and_wasm_match_byte_for_byte():
    py = drr.render_python(drr.CASES)
    wasm = drr.render_wasm(drr.CASES)
    assert len(py) == len(wasm), "result count mismatch"
    mismatches = []
    for (tpl, vars_, ae), a, b in zip(drr.CASES, py, wasm):
        if a != b:
            mismatches.append((tpl, vars_, ae, a, b))
    assert not mismatches, (
        "\n".join(
            f"{tpl!r} vars={vars_!r} autoescape={ae}\n"
            f"  python jutsu: {a!r}\n  wasm rust   : {b!r}"
            for (tpl, vars_, ae, a, b) in mismatches
        )
    )


def test_corpus_is_non_trivial():
    """Guard against an accidental empty corpus silently passing."""
    assert len(drr.CASES) >= 50
    # The corpus must actually exercise statements, not only literals.
    joined = "\n".join(t for (t, _, _) in drr.CASES)
    assert any(tag in joined for tag in ("{% for", "{% if", "{% set"))