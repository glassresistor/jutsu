# jutsu-core (pure Rust)

The Rust core for the [jutsu](https://github.com/glassresistor/jutsu) template engine — a port of jinja2. This crate is dual-target:

- **Default build** (`pyo3` feature): the Python extension module `_jutsu` used by the `jutsu` wheel.
- **Pure Rust** (`--no-default-features`): no CPython, no pyo3 — powers the WASM target and native/host use. This is the configuration documented below.

The lexer and parser are shared by both targets; only the value representation (`RValue` vs live CPython objects) and the evaluator differ.

## Setup

Requires a stable Rust toolchain. Nothing else — the pure-Rust build has no C/C++ dependencies:

```bash
# Build the pure-Rust core (no pyo3)
cargo build --no-default-features -p jutsu-core

# Run the native test suite (host, no pyo3)
cargo test --no-default-features -p jutsu-core
```

To use it as a dependency from another crate:

```toml
[dependencies]
jutsu-core = { version = "3.1", default-features = false }
```

## Usage

The entry point is `rust_eval::render`:

```rust
use std::collections::HashMap;
use _jutsu::rust_eval::render;
use _jutsu::values::RValue;

fn main() {
    let mut vars = HashMap::new();
    vars.insert("name".to_string(), RValue::Str("world".into()));
    vars.insert("count".to_string(), RValue::Int(42));

    let out = render("Hello {{ name }}! You have {{ count }} messages.", &vars, false)?;
    println!("{out}"); // Hello world! You have 42 messages.
    Ok::<(), _>(())
}
```

`render_str(source)` renders with an empty variable set and no autoescape.

### Values

Variables are `RValue` (`values::RValue`):

```rust
RValue::Str(String)        // "hello"
RValue::Int(i128)          // 42
RValue::Float(f64)         // 3.14
RValue::Bool(bool)         // true
RValue::None               // None
RValue::Undefined          // undefined name (renders as "", falsy)
RValue::List(Vec<RValue>)  // [1, 2, 3]
RValue::Dict(Vec<(RValue, RValue)>)  // {"a": 1} — insertion-ordered pairs
```

Integers are `i128` on this path (arbitrary-precision integers beyond i128 are a Python-wheel concern; see the crate docs for D-E7). Float formatting is an approximation of CPython's shortest-round-trip repr.

### Errors

`render` returns `Result<String, RenderErr>` where `RenderErr` is:

- `Parse(msg)` — deterministic lex/parse failure (syntax error in the template)
- `Unsupported(msg)` — a node/feature outside the supported subset
- `Runtime(msg)` — a genuine evaluation error

### Autoescape

Pass `autoescape = true` to HTML-escape interpolated values (`<`, `>`, `&`, `"`, `'`). The default is `false`.

## WASM / Node

The same pure-Rust core compiles to `wasm32-unknown-unknown`; see `docs/PROCESS_E.md` in the repository for the layered architecture (JS bridge → wasm FFI → this crate) and `js/` for the JS side. The WASM artifact is built by the repository's CI, not from this crate alone.

## Examples

```bash
cargo run --release --no-default-features -p jutsu-core --example bench_render [N]
cargo run --no-default-features -p jutsu-core --example dump_ast
cargo run --no-default-features -p jutsu-core --example render   # minimal end-to-end demo
```

## Profiling

The pyo3 evaluator has optional wall-clock profiling behind the `prof` feature (off by default, zero-cost when off). Build with it to time hot paths and count events; stats print to stderr on flush:

```bash
cargo build --features "pyo3 prof" -p jutsu-core
```

## License

BSD-3-Clause. See the repository root for full license text.
