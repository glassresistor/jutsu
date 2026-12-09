"""Drop-in ``jinja2`` replacement re-exporting the jutsu engine.

This thin alias distribution is the "alias distribution" option of the
jinja2 -> jutsu hotswap (decision D-E8, see docs/HOTSWAP_JINJA2.md): installing
this package (e.g. on a path or with ``pip install --target``) makes
``import jinja2`` resolve to the rust-served jutsu engine with no code change
in the target application.

It is deliberately *not* published as a real `jinja2` package; it exists so the
compatibility claim can be tested: any application written against jinja2's
public API runs on jutsu unchanged.  Enable happens at import time, before any
other ``jinja2`` import in the process -- if a real jinja2 is already in
``sys.modules`` it is left untouched (see docs/HOTSWAP_JINJA2.md).
"""
import sys as _sys

import jutsu as _jutsu
from jutsu import hotswap as _hotswap

_hotswap.enable()
# Rebind the in-progress `import jinja2` (this __init__ is executing for it) to
# the real jutsu module object, so both names refer to one engine.
_sys.modules["jinja2"] = _jutsu
