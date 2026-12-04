# Hotswap jinja2 -> jutsu (decision D-E8)

`import jinja2` can be made to resolve to the **jutsu** engine, so applications
and extensions written against jinja2 run on the rust-served core with no code
change. The mapping is a whole-package alias implemented as an opt-in import
system hook in [`jutsu.hotswap`](../src/jutsu/hotswap.py).

## What it does

When enabled, the name `jinja2` (and every submodule) resolves to the
corresponding jutsu module:

| you import          | you get              |
|---------------------|----------------------|
| `import jinja2`     | the `jutsu` package  |
| `from jinja2 import Environment` | `jutsu.Environment` |
| `import jinja2.environment`      | `jutsu.environment`  |
| `import jinja2.exceptions`       | `jutsu.exceptions`   |

The aliased name and the real name are the **same module object**, so
`jinja2 is jutsu`, `jinja2.Environment is jutsu.Environment`, and identity-based
checks inside extensions all keep working. jutsu exposes the same public API as
jinja2 (`Environment`, `Template`, the exception hierarchy, loaders, the
`Undefined` family, `pass_context`/`pass_environment`/`pass_eval_context`,
`select_autoescape`, ...), so typical usage is drop-in.

## How to enable it (pick one)

1. **Call `enable()` at startup** -- before the first `import jinja2`:
   ```python
   import jutsu.hotswap
   jutsu.hotswap.enable()          # now `import jinja2` gives you jutsu
   import jinja2                    # -> jutsu
   ```
2. **Environment variable** -- set `JUTSU_HOTSWAP_JINJA2=1` and make sure
   `jutsu.hotswap` is imported early (e.g. in your entry point or a
   `sitecustomize`). It self-enables on import:
   ```bash
   JUTSU_HOTSWAP_JINJA2=1 python app.py
   ```
3. **Alias distribution** -- install the thin `jinja2` package that re-exports
   jutsu, for full transparency with no code or env change in the target app.

## Disabling

```python
import jutsu.hotswap
jutsu.hotswap.disable()   # removes the hook and drops the aliased names
```

`enable()` / `disable()` are idempotent and safe to call repeatedly.

## Semantics & caveats

* **Enable before the first `import jinja2`.** A `jinja2` already present in
  `sys.modules` is left untouched (Python caches modules); enable at the very
  start of the process to swap it.
* **It is an alias, not a fork.** Both names point at one module object; there
  is no second copy of the engine and no duplicated state.
* **jutsu is a jinja2-compatible port.** The public API matches, but very deep
  or private internals (double-underscore helpers, exact bytecode-cache file
  layout, extension C-extension hooks) may differ. For production swaps, run
  your app's test suite under the alias -- that is exactly what the check below
  does at a smoke level.
* **No effect on `jutsu` itself.** Importing or using `jutsu` directly is
  unchanged whether or not the alias is on.

## Verification

A standalone, dependency-free check (no pytest/trio required) exercises the
alias in a fresh interpreter -- identity, `from ... import`, submodule
following, a real render through the aliased name, and disable/restore:

```bash
PYTHONPATH=src python scripts/check_hotswap.py
```

Expected: every line is `ok` and the final line reads
`OK: all hotswap checks passed`.
