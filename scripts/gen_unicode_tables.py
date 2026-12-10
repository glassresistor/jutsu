"""Generate crates/jutsu-core/src/unicode_tables.rs.

The rust lexer needs character classes that match CPython's `re` semantics
exactly (\\s, \\d) plus the identifier class jinja generated for its name rule.
Run from the repository root::

    python3 scripts/gen_unicode_tables.py

The ws/digit/printable classes come from a *pinned* reference file
(`unicode_classes_15.1.json` next to this script), not from the running
interpreter: CPython bundles different Unicode data per minor version
(3.10 -> 15.0, 3.12/3.13 -> 15.1), so regenerating on each of CI's bracketed
interpreters produces different tables -- and one compiled table can only
match one Unicode version anyway.  The pin is Unicode 15.1 (what the
committed table was generated from).  To re-pin after a reference bump, run
on an interpreter with the new tables::

    python3 scripts/gen_unicode_tables.py --dump > scripts/unicode_classes_16.0.json

and point REFERENCE_FILE at the new file.  The check still catches hand-edits
of unicode_tables.rs on every CI python version (the generator is now
deterministic across interpreters).

Note that the identifier class is pinned too: `_identifier.py`'s pattern starts
with `[\\w...]`, so `re` expands it with the *interpreter's* Unicode tables --
the effective ident set differs between 3.10 (U15.0) and 3.13 (U15.1) even
though the pattern string is identical.  `--check-source` verifies that
_identifier.py still expands to the pinned ident class; CI runs it in the
canonical (3.13) job, so a future edit to _identifier.py or a CI python bump
forces an explicit re-pin instead of silently drifting.

The identifier pattern is loaded from src/jutsu/_identifier.py directly:
the CI drift job runs this script with no pip installs, and `import jutsu`
would fail on markupsafe (pulled in by jutsu/__init__).
"""
import importlib.util
import json
import os
import re
import sys
import unicodedata

# Load the identifier pattern straight from _identifier.py instead of importing
# the jutsu package: the CI drift job runs this script with no pip installs,
# and `import jutsu` would fail on markupsafe (pulled in by jutsu/__init__).
_here = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location(
    "jutsu_identifier",
    os.path.join(_here, "..", "src", "jutsu", "_identifier.py"),
)
_mod = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_mod)
name_re = _mod.pattern

MAX = 0x110000


def ranges_for(comp):
    out = []
    in_set = False
    start = None
    for cp in range(MAX):
        ok = comp.match(chr(cp)) is not None
        if ok and not in_set:
            in_set = True
            start = cp
        elif not ok and in_set:
            in_set = False
            out.append((start, cp - 1))
    if in_set:
        out.append((start, MAX - 1))
    return out


def fmt(rs):
    return ",\n".join(f"    ({a}, {b})" for a, b in rs)


def ranges_printable():
    out = []
    in_set = False
    start = None
    for cp in range(MAX):
        try:
            ok = chr(cp).isprintable()
        except ValueError:
            ok = False
        if ok and not in_set:
            in_set = True
            start = cp
        elif not ok and in_set:
            in_set = False
            out.append((start, cp - 1))
    if in_set:
        out.append((start, MAX - 1))
    return out


# --dump: print this interpreter's four classes as JSON, for re-pinning the
# reference (see module docstring).  ident comes from _identifier.py's pattern
# (the python lexer's name rule); the rest from re/isprintable.
if "--dump" in sys.argv[1:]:
    data = {
        "unicode_version": unicodedata.unidata_version,
        "ident": ranges_for(name_re),
        "ws": [list(r) for r in ranges_for(re.compile(r"\s"))],
        "digit": [list(r) for r in ranges_for(re.compile(r"\d"))],
        "printable": [list(r) for r in ranges_printable()],
    }
    print(json.dumps(data, indent=2))
    raise SystemExit(0)

# Pinned Unicode reference (see module docstring): deterministic on every
# interpreter, so CI's min+max bracket checks the same thing on both.
REFERENCE_FILE = os.path.join(_here, "unicode_classes_15.1.json")
with open(REFERENCE_FILE, encoding="utf-8") as fh:
    ref = json.load(fh)

if "--check-source" in sys.argv[1:]:
    # Verify _identifier.py's pattern still expands to the pinned ident class
    # on this interpreter (i.e. it hasn't drifted from the reference without a
    # re-pin).  CI runs this in the canonical job only -- other versions
    # legitimately expand \\w differently and are not checked here.
    live = ranges_for(name_re)
    pinned = [tuple(r) for r in ref["ident"]]
    if live != pinned:
        sys.stderr.write(
            "_identifier.py's pattern no longer matches the pinned ident class "
            f"({len(live)} vs {len(pinned)} ranges) -- re-pin with\n"
            "`python3 scripts/gen_unicode_tables.py --dump > <new reference file>`\n"
        )
        raise SystemExit(1)
    print("ident source in sync with pinned reference")

ident = [tuple(r) for r in ref["ident"]]
ws = [tuple(r) for r in ref["ws"]]
digit = [tuple(r) for r in ref["digit"]]
printable = [tuple(r) for r in ref["printable"]]

src = f'''//! Unicode character tables generated from CPython's `re` semantics.
//! See `scripts/gen_unicode_tables.py`. Do not edit by hand.

/// Ranges of characters matched by the jinja name rule (`[\\w...]` class).
pub static IDENT_CHARS: &[(u32, u32)] = &[
{fmt(ident)}
];

/// Characters matching Python's `\\s` for str patterns.
pub static WS_CHARS: &[(u32, u32)] = &[
{fmt(ws)}
];

/// Characters matching Python's `\\d` for str patterns.
pub static DIGIT_CHARS: &[(u32, u32)] = &[
{fmt(digit)}
];

/// Ranges of characters where `chr(cp).isprintable()` is True (needed to
/// reproduce python's `repr()` in error messages).
pub static PRINTABLE_RANGES: &[(u32, u32)] = &[
{fmt(printable)}
];

pub fn in_ranges(cp: u32, rs: &[(u32, u32)]) -> bool {{
    let (mut lo, mut hi) = (0usize, rs.len());
    if hi == 0 {{
        return false;
    }}
    hi -= 1;
    while lo <= hi {{
        let mid = (lo + hi) / 2;
        let (a, b) = rs[mid];
        if cp < a {{
            if mid == 0 {{
                break;
            }}
            hi = mid - 1;
        }} else if cp > b {{
            lo = mid + 1;
        }} else {{
            return true;
        }}
    }}
    false
}}

pub fn is_ident(c: char) -> bool {{
    in_ranges(c as u32, IDENT_CHARS)
}}

pub fn is_ws(c: char) -> bool {{
    in_ranges(c as u32, WS_CHARS)
}}

pub fn is_digit(c: char) -> bool {{
    in_ranges(c as u32, DIGIT_CHARS)
}}

pub fn is_printable(c: char) -> bool {{
    in_ranges(c as u32, PRINTABLE_RANGES)
}}
'''

with open("crates/jutsu-core/src/unicode_tables.rs", "w") as fh:
    fh.write(src)

print(
    f"wrote unicode_tables.rs: {len(ident)} ident ranges,"
    f" {len(ws)} ws ranges, {len(digit)} digit ranges"
)
