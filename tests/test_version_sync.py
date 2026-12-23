"""Version-drift guard for the jinja-compatible versioning policy.

The version lives in three places that must move together on every bump:
pyproject.toml (wheel metadata), crates/jutsu-core/Cargo.toml (crates.io)
and src/jutsu/__init__.py (`jutsu.__version__`).  A past bump commit missed
the python-side string, so wheels shipped METADATA 3.1.3 while the imported
package reported 3.1.0 -- this test makes that class of mistake fail loudly.
"""
import re
from pathlib import Path

import jutsu

_ROOT = Path(__file__).resolve().parent.parent


def _read_version(path: str) -> str:
    text = (_ROOT / path).read_text(encoding="utf-8")
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, flags=re.M)
    assert match is not None, f"no version line found in {path}"
    return match.group(1)


def test_pyproject_cargo_init_versions_agree():
    pyproject = _read_version("pyproject.toml")
    cargo = _read_version("crates/jutsu-core/Cargo.toml")
    assert jutsu.__version__ == pyproject, (
        f"jutsu.__version__ {jutsu.__version__!r} != pyproject version "
        f"{pyproject!r}; bump all three in one commit"
    )
    assert cargo == pyproject, (
        f"crates/jutsu-core/Cargo.toml version {cargo!r} != pyproject "
        f"version {pyproject!r}"
    )


def test_version_follows_jinja_minor_line():
    # Policy (pyproject.toml): the minor line tracks jinja2 3.1.x; a bump off
    # that line is a breaking event and must be justified in STATUS.md.
    assert jutsu.__version__.startswith("3.1."), (
        f"jutsu {jutsu.__version__!r} left the jinja2-compatible 3.1.x minor "
        "line; justify a major/minor bump in STATUS.md and update this test"
    )
