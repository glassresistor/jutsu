# Jutsu

**Jinja2, ported to Rust — one core, four targets.**

`jutsu` is a fork of [pallets/jinja](https://github.com/pallets/jinja) (Jinja 3.1.x)
in which the engine internals have been rewritten in Rust. The Python package
remains a drop-in replacement for the Jinja2 public API, and the same Rust core
also compiles to native Rust and WebAssembly — so one lexer, parser and
evaluator can render templates from CPython, a standalone Rust binary, Node.js
or a browser.

Try it in your browser: <https://glassresistor.github.io/jutsu/>

> **Status: work in progress.** The engine is functionally complete across all
> four targets; the test and benchmark numbers below come from fresh local runs
> on 2026-12-12. What remains is release engineering: a wheel matrix, versioning
> and distribution packaging. Nothing here is published yet.

## One core, four targets

All template processing lives in one Rust crate (`crates/jutsu-core`). It builds
in two configurations:

* **pyo3** (default) — the CPython extension module `_jutsu`; the evaluator
  works on live Python objects at every step.
* **pure Rust** (`--no-default-features`) — no CPython, no pyo3; values are
  native `RValue`s instead of Python objects. This configuration powers both the
  standalone Rust target and the WASM build.

| # | Target | Artifact | Host runtime | Use when… |
|---|--------|----------|--------------|-----------|
| 1 | **CPython** | `jutsu` wheel (`_jutsu.so`) | Python ≥ 3.10 | Drop-in replacement for Jinja2 in an existing Python codebase |
| 2 | **Native Rust** | `jutsu-core` crate (pure build) | none — any Rust binary | Server-side rendering with zero host runtime, or embedding in a Rust app |
| 3 | **Node.js** | `@jutsu/core` + `dist/jutsu_wasm.wasm` | Node ≥ 22 | Rendering templates server- or edge-side without Python |
| 4 | **Browser** | `dist/jutsu-wasm-browser.mjs` (single-file bundle) | any modern browser | In-page rendering with no backend and no build step |

All four targets run the *same* tokenizer, parser and evaluator source — only
the value representation differs. There is no second interpreter to drift out
of sync: WASM output is checked byte-for-byte against the Python engine on
every run (`scripts/diff_rust_render.py`, 59/59 cases).

### 1. CPython — drop-in for Jinja2

```python
from jutsu import Environment, Template, FileSystemLoader

env = Environment(loader=FileSystemLoader("templates"))
tpl = env.get_template("index.html")
print(tpl.render(name="world", items=[1, 2, 3]))
```

The public surface is the Jinja2 one: `Environment`, `Template`, all loaders,
the `Undefined` family, `select_autoescape`, the `pass_context` /
`pass_eval_context` decorators, and the full exception hierarchy. Existing
applications can also be migrated wholesale with an opt-in import alias — with
`jutsu.hotswap` enabled, `import jinja2` resolves to the jutsu engine (see
[docs/HOTSWAP_JINJA2.md](docs/HOTSWAP_JINJA2.md)).

### 2. Native Rust

```rust
use std::collections::HashMap;
use _jutsu::rust_eval::render;
use _jutsu::values::RValue;

let mut vars = HashMap::new();
vars.insert("name".to_string(), RValue::Str("world".into()));

let out = render("Hello {{ name }}!", &vars, false)?;
// "Hello world!"
```

`render` does a full tokenize + parse + evaluate per call and returns
`Result<String, RenderErr>` (`Parse` / `Unsupported` / `Runtime`). See
[crates/jutsu-core/README.md](crates/jutsu-core/README.md) for the value model,
error types and autoescape.

### 3. Node.js

```js
import { loadWasmBackend } from "@jutsu/core"; // in-repo: "../src/index.mjs"

const backend = await loadWasmBackend();
console.log(backend.render("Hi {{ name }}!", { name: "world" })); // "Hi world!"
console.log(backend.render("{{ xs | join(', ') }}", { xs: ["a", "b"] })); // "a, b"
```

`@jutsu/core` has no npm dependencies: a value bridge, a documented filter/test
subset, and an `Environment` shell that attaches the WASM backend. The same
module runs unchanged in Node and in browsers.

### 4. Browser

The single-file bundle embeds the wasm bytes as base64 — zero imports, no
server, no fetch:

```html
<script type="module">
  import { loadWasmBackend } from "./jutsu-wasm-browser.mjs";
  const backend = await loadWasmBackend();
  document.body.textContent = backend.render("Hi {{ name }}!", { name: "world" });
</script>
```

## Benchmarks

Measured 2026-12-12 on Linux x86_64 with CPython 3.13.14 and Node v26.14.0; the
native run is a release build of stable Rust. N = 3000 for Python/Node, 20000
for the native run; numbers are representative of three runs with <10% variance.

Templates are chosen from the intersection of every engine's supported subset:

* **expr**: `{{ a ~ b }}`
* **stmt**: `{% set x='X' %}{% for i in [1,2,3] %}{% if i % 2 %}odd {{i}}{% else %}even {{i}}{% endif %}{% endfor %}|{{x}}|`

| engine | metric | expr (µs) | stmt (µs) |
|---|---|---:|---:|
| python — cold (`from_string().render()`) | parse + compile + render, fresh each call | 263 | 675 |
| python — warm | compiled template `.render()` — Python's production hot path | 10.7 | 16.6 |
| rust-pyo3 — cold | Rust parse + eval plus Python token/context glue | 28.6 | 101.9 |
| rust-pyo3 — warm | cached AST — the pyo3 served hot path | 9.8 | **10.7** |
| rust-native (pure Rust) | full parse + eval per call, no host runtime | **4.5** | 34.7 |
| rust-wasm (Node) | same engine through the WASM/JS boundary | 13.6 | 49.2 |

Lower is faster. How to read this:

* **Per-call cost (cold):** Rust wins by ~9× on expressions and ~19× on
  statements — Python pays a full parse + compile every call, while the Rust
  path does parse + eval in one pass.
* **Compiled hot path (warm):** the pyo3 evaluator with a cached AST beats
  Python's compiled template on both shapes. The pure-Rust native engine
  re-parses every call: it is the fastest expression render measured (4.5 µs
  vs 10.7 µs), but Python's precompiled statement loop still wins there — that
  gap is parse cost, not evaluation cost.
* **WASM boundary:** ~9–15 µs over native (JSON var encoding + one FFI call +
  linear-memory string copy). That is the price of rendering in a browser or
  edge worker with no Python present.

Reproduce:

```bash
# all engines in one table (python + pyo3 in-process, wasm via node)
PYTHONPATH=src python scripts/bench_engines.py 3000

# native pure-Rust evaluator only (release build, no host runtime)
cargo run --release --no-default-features -p jutsu-core --example bench_render 20000

# wasm engine alone (node)
node scripts/wasm_bench.mjs 3000
```

## How correctness is proven

"It works on my tests" is not enough for a drop-in replacement, so every ported
component is validated several ways:

1. **The original Jinja2 test suite**, run unchanged against the Rust core —
   1066 passed, 1 skipped.
2. **Rust unit tests** (`cargo test --no-default-features`) — 55 tests covering
   whitespace control, lstrip/trim blocks, raw blocks, numeric literals and
   error semantics.
3. **Node suite** — 189 tests: value-bridge rules, filter/test registries and
   the WASM backend.
4. **WASM differential matrix** — 59 hand-picked templates render byte-for-byte
   identical between Python jutsu and the Rust engine through WASM
   (`scripts/diff_rust_render.py`).
5. **Differential fuzzing** — 48k+ randomly generated sources processed by both
   implementations and compared token-for-token / node-for-node, including
   error messages, line numbers and partial output produced before an error.

A few subtleties the ports had to reproduce exactly (each pinned by tests):
CPython `re` character classes are generated from CPython itself; numeric-literal
backtracking (`1_2` matches as an integer but not a float; `010` lexes as
integer `0` followed by name `10`); and Python's `repr()` formatting for error
messages.

### Extensions

Third-party extensions should subclass `jutsu.ext.Extension`. Any extension
that contributes tags (i18n `trans`, loopcontrol `break`/`continue`, debug),
overrides `filter_stream` / `preprocess`, or runs in an async/sandboxed
environment forces the Python parser + codegen path — never a guess. Pure
runtime extensions (filters/tests only) may still be served by the Rust
evaluator. The rule is enforced end-to-end and covered by differential tests for
each shipped extension (`tests/test_ext_rust.py`); see
[docs/EXT_COMPAT.md](docs/EXT_COMPAT.md).

## Design decisions

* **Tree-walking interpreter over the Rust AST.** Python bytecode emission was
  rejected: rebuilding Python nodes costs more than the whole Rust parse, so
  evaluating directly on the Rust AST is the only path with real headroom.
* **The Python layer is not a thin shim.** Every operation goes through the same
  helpers the compiled Jinja engine uses (`Context.resolve`,
  `Environment.getattr` / `getitem` / `call`, `runtime.str_join`), so behaviour
  matches *by construction*: `Undefined` raises the same `UndefinedError`,
  chained comparisons short-circuit like Python, and a failing operation
  propagates the original exception object untouched.
* **Loaders and bytecode caches stay pure Python.** Filesystem/zip/module-cache
  work has no Rust value; revisit only if profiling says otherwise.
* **The JS target is a documented subset, never an approximation.** Python
  filters and extensions are not available in JavaScript; anything unported is
  *absent* from the registry (enumerated in `ABSENT_FILTERS` / `ABSENT_TESTS`).
  The full parity-caveat list lives in [js/README.md](js/README.md).

## Repository layout

```
pyproject.toml                 maturin build backend (Rust core + Python package)
Cargo.toml                      Rust workspace
crates/jutsu-core/              the engine: lexer.rs, parser.rs, eval.rs (pyo3 evaluator),
                                rust_eval.rs (pure-Rust evaluator), values.rs (RValue),
                                pyrepr.rs, unicode_tables.rs (generated)
wasm/                           jutsu-wasm crate: re-exports the pure-Rust core over a hand-written FFI
src/jutsu/                      Python package (forked from jinja2); rust_eval.py / rust_parse.py drive the core
js/                             @jutsu/core: value bridge, filter/test registries, Environment shell,
                                wasm-backend.mjs; dist/ holds the built .wasm + browser bundle
tests/                          forked Jinja2 suite + differential Rust tests
scripts/                        fuzz drivers, unicode-table generator, benchmarks, WASM build scripts
docs/                           EXT_COMPAT.md, HOTSWAP_JINJA2.md, PROCESS_E.md
STATUS.md / TODO.md             per-phase status and the ordered to-do list
PLAN_*.md                       design docs (parser, interpreter, Phase C/D/E plans)
```

## Building and testing

```bash
pip install -e .                        # maturin builds the Rust core for you
# or manually:
cargo build --release -p jutsu-core && cp target/release/lib_jutsu.so src/jutsu/_jutsu.so

pytest                                  # forked Jinja2 suite + differential + hotswap tests (no install needed)
cargo test --workspace --locked --no-default-features   # pure-Rust core, no CPython
bash scripts/build_wasm.sh              # build the wasm backend into js/dist/
node --test js/test/*.test.mjs          # JS suites incl. WASM byte-for-byte matrix (no npm deps)
```

The Rust core is optional at import time: if `_jutsu` cannot be imported, `jutsu`
degrades to the pure-Python implementation rather than failing.

### Feature flags

| Variable | Default | Effect |
|---|---|---|
| `JUTSU_RUST_LEXER` | `1` | `=0` falls back to the pure-Python lexer |
| `JUTSU_RUST_PARSER` | `1` | `=0` switches parsing back to the Python parser |
| `JUTSU_RUST_EVAL` | `1` | `=0` disables the Rust evaluator, forcing fallback to Python codegen |
| `JUTSU_HOTSWAP_JINJA2` | `0` | `=1` makes `import jinja2` resolve to jutsu (see [docs/HOTSWAP_JINJA2.md](docs/HOTSWAP_JINJA2.md)) |

## Versioning and compatibility

The version tracks Jinja's minor line (`jutsu 3.1.x`) so that "drop-in
compatible with Jinja2" is a claim that can be tested: the plan includes a
`jinja2/__init__.py` shim that re-exports `jutsu` and runs Jinja's *own* test
suite against it as the ultimate parity gate.

## License

Same terms as upstream Jinja (BSD-3-Clause, Pallets) — see [LICENSE.txt](LICENSE.txt).

## Why "jutsu"?

Jinja is some weird rename of ninja, which is itself a weird rename of shinobi.
`jutsu` keeps the same first letter, isn't confused with anything else, and
probably makes for a cool icon.

