"""``import jinja2`` -> jutsu (decision D-E8: hotswap jinja2).

This module makes the name ``jinja2`` resolve to the jutsu engine so that code
written against jinja2 transparently runs on the rust-served core -- no edits
to existing applications or extensions needed.  It is **opt-in**: nothing here
changes until you enable it, and it can be disabled again.

Enable it any of these ways (see ``docs/HOTSWAP_JINJA2.md``):

* call :func:`enable` at process start (before the first ``import jinja2``), or
* set the environment variable ``JUTSU_HOTSWAP_JINJA2=1`` and import
  ``jutsu.hotswap`` (it self-enables), or
* install the thin ``jinja2`` alias distribution (re-exports jutsu) for full
  transparency without a code change.

The mapping is a whole-package alias: ``jinja2`` -> ``jutsu``, and every
submodule follows -- ``jinja2.environment`` -> ``jutsu.environment``, etc.  The
aliased name and the real name are the *same* module object, so
``jinja2.Environment is jutsu.Environment`` holds and identity-based checks in
extensions keep working.
"""

from __future__ import annotations

import importlib
import os
import sys
import typing as t

#: Environment variable that self-enables hotswap on ``import jutsu.hotswap``.
ENABLED_ENV = "JUTSU_HOTSWAP_JINJA2"

_ALIASED_PREFIX = "jinja2"
_TARGET_PACKAGE = "jutsu"


class _AliasLoader:
    """A loader that yields an already-imported module under a second name.

    ``create_module`` returns the real target module object (so both names
    refer to one object) and ``exec_module`` is a no-op because that module has
    already been executed when it was first imported under its own name.
    """

    def __init__(self, module: t.ModuleType) -> None:
        self._module = module

    def create_module(self, spec: t.Any) -> t.ModuleType:
        return self._module

    def exec_module(self, module: t.ModuleType) -> None:
        # Already executed under its real name; nothing to do.
        return None


class _Jinja2AliasFinder:
    """Meta path finder mapping ``jinja2`` / ``jinja2.*`` onto jutsu modules."""

    def find_spec(
        self,
        fullname: str,
        path: t.Any = None,
        target: t.Any = None,
    ) -> t.Any:
        if fullname == _ALIASED_PREFIX:
            target_name = _TARGET_PACKAGE
        elif fullname.startswith(_ALIASED_PREFIX + "."):
            target_name = _TARGET_PACKAGE + fullname[len(_ALIASED_PREFIX):]
        else:
            return None

        # Import the real jutsu module (no aliasing involved for jutsu itself),
        # then hand back a spec whose loader yields that exact object under the
        # jinja2 name.  The import system records sys.modules[jinja2-name] as
        # this same object, completing the alias.
        module = importlib.import_module(target_name)
        loader = _AliasLoader(module)
        spec = importlib.util.spec_from_loader(fullname, loader, origin=getattr(module, "__file__", None))
        # Mark it as a package so submodule imports are permitted through it.
        if fullname == _ALIASED_PREFIX or hasattr(module, "__path__"):
            spec.submodule_search_locations = list(getattr(module, "__path__", []))
        return spec

    def find_module(self, fullname: str, path=None) -> t.Any:  # pragma: no cover - py<3.4 hook
        return None


_FINDER: t.Optional[_Jinja2AliasFinder] = None


def _is_enabled() -> bool:
    return _FINDER is not None and _FINDER in sys.meta_path


def enabled() -> bool:
    """Return True when the jinja2->jutsu alias is currently active."""
    return _is_enabled()


def enable() -> None:
    """Install the ``jinja2`` -> ``jutsu`` alias (idempotent).

    Must be called before the first ``import jinja2`` to take effect for that
    import; a jinja2 already present in ``sys.modules`` is left untouched.
    """
    global _FINDER
    if _is_enabled():
        return
    finder = _Jinja2AliasFinder()
    # Front of the path so it wins over any real jinja2 on disk.
    sys.meta_path.insert(0, finder)
    _FINDER = finder


def disable() -> None:
    """Remove the alias and drop any jinja2 modules it created."""
    global _FINDER
    if _FINDER is not None:
        try:
            sys.meta_path.remove(_FINDER)
        except ValueError:  # already gone
            pass
        _FINDER = None
    # Drop the aliased names so a later re-enable / real import starts clean.
    for name in [k for k in sys.modules if k == "jinja2" or k.startswith("jinja2.")]:
        del sys.modules[name]


# Self-enable when the env var is set, so `JUTSU_HOTSWAP_JINJA2=1` + an early
# `import jutsu.hotswap` (or a site hook that does it) turns hotswap on.
if os.environ.get(ENABLED_ENV) == "1":
    enable()
