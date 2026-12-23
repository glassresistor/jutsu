> ## ⚠️ READ FIRST: `RECOVERY_2026-11-08.md`
>
> This tree was **corrupted after commit `fdd055c`** (2026-11-06). The last
> verified-green commit is **`fdd055c`** — Rust 17 / Python 1036 / JS 156, all
> re-measured from source on 2026-11-08. The current tip (`main-backup` /
> `4fd11db`) **does not compile in Rust** and has 11 failing Python tests from
> invented test files and a stale rebuilt `.so`. Resume work from `fdd055c`,
> confirm the three suites are green, and follow the hard rules R1–R8 in the
> recovery doc before editing anything. Do not trust any status number that is
> not backed by a fresh run.

# jutsu - porting jinja2 to Rust

`jutsu` is a fork of [pallets/jinja](https://github.com/pallets/jinja) (Jinja 3.1.x)
whose long-term goal is to replace the Python implementation with a Rust core,
shipped to Python (and later JavaScript/wasm) as packages that keep working with
the existing Jinja2 extensions and ecosystem.

## 2026-12-22 -- Release engineering + C-v8b increment A

* **Publish dry-run done locally**: `maturin build --release` / `sdist` succeed;
  `twine check` clean after adding `readme = "README.md"`; a clean venv install of the
  built wheel imports, reports the right version and renders. The dry-run caught a real
  bug: `src/jutsu/__init__.py` was stuck at 3.1.0 while pyproject/Cargo said 3.1.3 (bump
  commits missed it) -- fixed and now guarded by `tests/test_version_sync.py` (pins
  pyproject == Cargo.toml == `__version__` and the jinja-compatible 3.1.x minor line).
* **manylinux wheel matrix landed** (`wheels-manylinux` job in ci.yml): cibuildwheel
  builds portable x86_64 wheels for cp310--cp313 inside pypa manylinux containers with an
  in-container install+render smoke test. Supporting fix: `[tool.maturin] manifest-path`
  points at `crates/jutsu-core/Cargo.toml` so plain PEP 517 builds work (verified locally
  via `pip wheel .`). Pending first green CI run; aarch64/musllinux are deliberate
  follow-ups.
* **C-v8b increment A**: the serve verdict no longer refuses `{% include %}` /
  `{% import %}` / `{% from ... import %}` templates -- their orchestration is native in
  `eval.rs` (slice C-v5) and target bodies render through python's loader+codegen, so
  there is no mid-render decline path. Verified: such templates now flip to rust-served
  (`_rust_serve_decide` True where they previously were False) with byte-correct output;
  full suite green at 1068 passed / 1 skipped under BOTH `JUTSU_RUST_EVAL=1` and `=0`,
  pure-rust core tests 55+1, clippy clean. `{% extends %}` stays refused until increment B
  (verdict-time parent-source resolution through the loaders) lands -- `get_unit` needs
  parents' tokens from the srcs channel that `render_served` does not yet populate.

## 2026-12-09 -- Phase F (packaging): clippy + wheels/sdist CI, versioning, drop-in shim

* Clippy pass over the pure-rust core: all warnings fixed (mechanical auto-fixes
  plus manual parser/lexer/tests cleanups; `num_mod` simplified to a single
  python-style modulo formula). `cargo clippy --workspace --locked --no-default-features`
  is now warning-free; CI denies warnings (`clippy` job in .github/workflows/ci.yml).
* Wheel build matrix + sdist: new `wheels` job (ubuntu/macos/windows x py3.10/3.13,
  maturin with `-m crates/jutsu-core/Cargo.toml`) and `sdist` job in CI. Wheel verified
  locally: jutsu-3.1.0 cp313 manylinux_2_34 (release build green). manylinux cross-build
  still open.
* Versioning story: version bumped from 0.1.dev0 to **3.1.0** (jinja-compatible minor
  line; policy documented in pyproject.toml). src/jutsu/__init__.py __version__ updated.
* Drop-in shim experiment: `dropin/jinja2/__init__.py` (thin alias distribution over
  jutsu.hotswap, rebinds sys.modules['jinja2']) + docs/DROPIN_SHIM.md +
  tests/test_dropin_shim.py -- fresh-subprocess proof that `import jinja2` yields the
  jutsu module object, submodules follow, rendering works through the alias, and an
  already-imported real jinja2 is left untouched.
* Verification (fresh): python 1064 passed / 1 skipped; rust core 55 passed; clippy clean;
  wheel + sdist build green.

## Layout

    pyproject.toml            maturin build backend (rust core + python package)
    Cargo.toml                rust workspace
    crates/jutsu-core/        the rust core (pyo3 extension module `_jutsu`)
      src/lib.rs              pyo3 glue exposed to python (`tokenize`)
      src/lexer.rs            port of jinja2's lexer (regex state machine -> hand-written matchers)
      src/unicode_tables.rs   generated tables (scripts/gen_unicode_tables.py) matching CPython `re`
    src/jutsu/                the python package (forked from jinja2, imports renamed)
    tests/                    forked jinja2 test suite + differential rust tests

## Status

| Component | State |
|---|---|
| Python fork (`jinja2` -> `jutsu`) | done; full original test suite runs unchanged |
| Rust lexer (`crates/jutsu-core/src/lexer.rs`) | **done and wired into `Lexer.tokeniter`** |
| Rust parser (`crates/jutsu-core/src/parser.rs`) | **done and wired into `Parser.parse`** (default on; `JUTSU_RUST_PARSER=0` switches back) |
| Packaging (maturin wheel with rust core) | done (`maturin build -r -m crates/jutsu-core/Cargo.toml`) |
| Rust evaluator (`crates/jutsu-core/src/eval.rs`) | **slice C-v2/C-v3a/C-v3b/C-v4a/C-v4b: statements, scoping and macros/call blocks evaluate fully in rust** -- if/elif/else, for (incl. `if=` test filters, else branches, recursive loops with `loop()` recursion, full LoopContext features), set/set-block(+filter), filter blocks, with, namespace refs, `{% macro %}` / `{% call %}` with caller/kwargs/varargs closures; compiled-engine scope semantics reproduced (slot frames, alias-copy on store, per-scope resolve loads, root writeback+exported_vars). Slice C-v4a adds plain block inheritance: `{% extends %}` chains, block invocation with the code generator's runtime guards (`extends_so_far`/`has_known_extends`), `super()` through python's own `Context.super` and `BlockReference`, `self` via `TemplateReference`, required blocks. Slice C-v4b closes scoped blocks: derived eval contexts dumped from the live scope chain at the invocation site through python's own `Context.derived`; includes/imports stay deferred (slice C-v5). Not wired into `Template.render` yet; validated differentially incl. exception type/message parity |
| Code generator / runtime | still python (next targets: block inheritance, includes/imports) |

The lexer port is validated three ways:

1. The original jinja2 test suite (911 tests) passes with the rust core active.
   `JUTSU_RUST_LEXER=0` switches back to the pure-python implementation at any
   time (`Lexer._tokeniter_python`).
2. Rust unit tests (`cargo test`): 14 tests covering whitespace control,
   lstrip/trim blocks, raw blocks, line statements/comments, numeric literals,
   unbalanced-brace errors and end-of-input semantics.
3. Differential fuzzing (`tests/test_rust_lexer.py`): thousands of random
   template sources across 8 lexer configurations are tokenized by both
   implementations and compared token-for-token, including error messages,
   line numbers and partial output produced before an error (the original
   `tokeniter` is a generator, so partial tokens must be yielded before the
   exception).

### Lexer port notes

Jinja's lexer is a regex-driven state machine. The rust port replaces the regex
engine with hand-written matchers over `Vec<char>` (python indexes by code
point), while reproducing CPython `re` semantics exactly:

* character classes (`\s`, `\d`, the generated identifier class) come from
  tables generated out of CPython itself (`scripts/gen_unicode_tables.py`).
* Numeric literals reproduce subtle backtracking behaviour, e.g. `1_2` matches
  as an integer but not as a float, and `010` lexes as integer `0` followed by
  name `10`.
* The raw begin tag (`{% raw %}`) only accepts the `-be\s* | be` variants (no
  `+be`, no trim-blocks suffix), unlike every other end tag.
* Failure rules `(.)` cannot match at end of input, so a dangling `{#` or
  `{% raw %}` silently ends the stream instead of raising.
* Python's `repr()` formatting is reproduced for error messages (`unexpected
  char '\'' at N`).

## Parser port notes

The rust parser consumes *wrapped* tokens (literal conversion already done by
the lexer's `wrap()`), so arbitrary-precision integers and python float
formatting pass through as opaque pyobjects (`__val__` entries) and are never
re-parsed in rust.  The AST is serialized as nested tuples and rebuilt into
`jutsu.nodes.*` instances by `jutsu/ast_rebuild.py` via a registry derived
from the node classes' `fields` -- unknown classes or wrong arities fail
loudly.

Validation layers (all green):

1. Dump equality plus lockstep tree comparison including line numbers and
   attributes (`cmp_tree` in `tests/test_rust_parser.py`).
2. Differential fuzzing: 48k+ random splices across six seeds, custom
   delimiters, repo fixture templates.
3. The original test suite (925 tests) runs with the rust parser as the
   default engine; instrumentation confirmed 1109 parses through rust, 54 of
   them error paths whose messages matched exactly, and only extension-enabled
   environments falling back to the python parser.

Extensions gate the switch: any extension contributing tags (i18n `trans`,
`do`, loopcontrol's `break`/`continue`, debug), or overriding
`filter_stream`/`preprocess`, forces the python parser -- see
`_extensions_contribute()` in `parser.py`.

## Evaluator port notes (slice C-v1)

The evaluator consumes the rust parser's `Av` tree directly -- no python node
rebuild, no codegen.  Every runtime value is a real python object and every
operation goes through the same helper the compiled engine uses
(`Context.resolve`, `Environment.getattr/getitem/call`,
`Environment._filter_test_common`, `runtime.str_join`), so behaviour matches
by construction rather than by reimplementation: undefined objects raise the
same `UndefinedError`, chained comparisons short-circuit like python, and a
failing operation propagates the original exception object untouched (the
compiled engine re-raises it through `Environment.handle_exception`).  Parse
errors get the same `translated` treatment `Environment.compile` applies so
`str()` of them carries just the message.

Validated by fixed cases plus a structured corpus of 6000 generated expression
templates comparing rendered text *and* exception type/message; anything the
slice cannot express -- statements, dynamic call arguments, autoescape/Markup
(the code generator folds constant output children through the non-markup-aware
`Concat.as_const`), environment finalize functions, volatile eval contexts --
is reported as unsupported so callers fall back to the python engine.

## Evaluator port notes (slice C-v2)

Statements execute with the compiled engine's scope model reproduced in rust:
a runtime scope stack mirrors the code generator's frames, and each hard scope
(root, for-body, for-else, with, set-block body) owns slot variables whose
initialization follows the first source occurrence of the name -- parameters
are not loaded, stores alias-copy from the nearest owning ancestor slot (or
stay `missing`), and loads own a slot only when no scope in the chain owns it
(then they resolve from the python context at each entry).  Tuple/list targets
unpack with python's own sequence-unpack semantics and error messages; the
special `loop` variable is provided by a live `LoopContext` (extended loops),
and recursive loops register their loop object so calling it renders the next
recursion level in rust exactly like the generated `loop(...)` call.
Root-level assignments write back into `context.vars` and update
`exported_vars`; stores inside loops/blocks stay local (`_loop_vars`).  The
`{% with %}` values evaluate against the outer scopes (the generator visits
each expression with the parent frame).

A pre-evaluation scan reproduces the code generator's compile-time checks over
the whole tree: nodes outside the evaluated subset (even in never-executed
positions), missing filter/test names, and assignment to `loop` inside any
for-subtree (raised as the same translated `TemplateAssertionError`).  This
closes the gap where python fails at compile time for code the evaluator would
never reach (`{% if false %}{% for loop in [] %}...` etc.).

Perf evidence (statement template, 2000 iterations, this machine): python
parse+compile 735 us, compile+render 770 us, *cached* render 6.2 us; rust
parse+eval 129 us (~6x faster cold, still far behind a warm python cache --
the AST-cache prerequisite before flipping any default remains).

Validated by 40 fixed statement/scope cases plus a structured corpus of 12k
generated full templates across three seeds comparing rendered text *and*
exception type/message (`tests/test_rust_eval.py`, `scripts/fuzz_v2.py`);
zero mismatches.  Deferred on purpose: macros, filter/call blocks, block
inheritance and includes (dedicated slices C-v3/C-v4), dynamic call arguments,
autoescape/Markup, environment finalize functions and volatile eval contexts
-- all reported as unsupported so callers fall back to the python engine.

The `if=` test of a for loop runs in its own frame (mirroring the generated
filter function): its loads resolve from the context and never observe a store
of the same name made by the loop body -- merging those symbols would make
`{% for a in xs if t %}{% set t = ... %}` skip every iteration.  Recursive
loops combined with `if=` are reported as unsupported until the reciter-wrapping
generator path exists.

Slice C-v3a adds filter blocks: body renders into a buffer inside its own
scope frame, the implicit filter target receives the joined buffer and the
chain is applied through `_filter_test_common`, then the result goes through
the normal output finalize.  The symbol-occurrence order follows
`analyze_node` (filter expression before body) for both filter blocks and set
blocks; loop frames analyze target+body before the test expression registers
its loads -- matching when a later occurrence must not override an earlier
decision.

## Evaluator port notes (slice C-v3b)

Macros and call blocks are the first part of the evaluator that must outlive
the statement that defined them, so the evaluator shares its `Session` through
an `Rc` and every macro closure keeps the *defining frame chain* as
`Vec<Rc<RefCell<Scope>>>`: popped frames stay alive (and writable) through
those `Rc`s exactly like the compiled engine's python closures over root
locals, so a macro invoked later sees the current value of a captured
variable -- including variables assigned after the definition.

A `{% macro %}` creates a real `runtime.Macro` python object whose `func` is a
rust callable (`MacroFunc` pyclass), so argument matching, arity errors,
`macro 'm' takes not more than N argument(s)`, the two-values-for-caller
guard and the `<Macro name>` repr all run through python's own `Macro.__call__`
-- byte-identical semantics by construction.  Invoking enters a fresh scope
frame initialized from the define-time symbol analysis (`macro_body` plus the
occurrence order parameters, defaults, body), binds parameters (a missing one
either evaluates its default expression inside the macro frame or builds
`environment.undefined("parameter 'x' was not provided", name=...)`), renders
the buffered body and returns it joined through `Environment.concat`.
Implicit `caller`/`kwargs`/`varargs` follow the code generator: undeclared
loads of the specials mark `accesses_*`, an explicit parameter drops the
name from tracking, and only the *last* `caller` parameter is remembered for
the "must be omitted or be given a default" assertion.

One systematic divergence is handled by falling back instead of trying to
reproduce it: python's code generator writes keyword arguments into generated
source, so a duplicated key (`{{ f(a=1, a=2) }}`, `{{ x|filter(b=1, b=2) }}`,
a call block whose target already spells `caller=`) or a duplicated macro
parameter makes CPython fail with a `SyntaxError` whose message embeds
generated line numbers (`keyword argument repeated: a (<template>, line 12)`)
that no interpreter can echo.  The scan reports those unsupported; when any
keyword key is itself a python keyword the generator takes its dict-literal
workaround instead, where duplicates simply lose to the later entry -- which
is what the interpreter does, so those render normally.

Async-enabled environments (`Environment(enable_async=True)`) fall back
unconditionally as well -- found while validating this slice: even the
synchronous `render` path of an async environment awaits coroutines and
consumes async iterables, which needs the python async runtime modelled
before it can be served (`test_async_falls_back`).

Validated by 33 differential macro/call-block cases (closure lifetime across
`for`/`with`/filter scopes, recursion and mutual recursion, nested macros,
the caller specials, error parity) plus 8 codegen-syntax fallback cases and
4 semantics locks (`tests/test_rust_eval.py`), and a macro-focused structured
corpus of 33k generated templates over eleven seeds comparing rendered text
*and* exception type/message (`scripts/macro_fuzz.py`): zero mismatches; the
only fallback reasons in the whole corpus are the two codegen `SyntaxError`
cases above.

Branch-aware symbol merging (gap found by fuzz seed 2, now closed): the
occurrence walk collects structured occurrences per `if` statement (the test,
then one group per branch, with the elif chain as nested structure), and the
slot-kind builder evaluates each branch group against an independent copy of
the region state before merging them exactly like python's
`Symbols.copy`/`branch_update`: names stored only inside branches become
RESOLVE loads (ALIAS when an ancestor scope owns them) -- a store that may
never have executed cannot shadow the context value with a missing slot.
Nested ifs recurse; stores already made unconditionally before the merge are
not demoted.  Validated by nine fixed branch-merge cases including the
original seed-2 template plus fuzz seeds 1-3 x8k and the full suite.

## Roadmap

1. **Parser** (`jutsu/parser.py` -> rust): done; wired into `Parser.parse`
   with differential validation against the python parser's node trees.
2. **Runtime/interpreter**: a tree-walking evaluator in rust, first as a
   differential renderer used to validate against the python code path,
   then as the default engine once filter/test parity is proven.
3. **Extensions** (`i18n`, `autoescape`, `looplevel`): keep working through the
   python layer; port the hot paths later.
4. **JavaScript/wasm**: share `crates/jutsu-core` via wasm-bindgen once the core
   API is decoupled from pyo3 (move pyo3 glue behind a cargo feature).

## Building

    # python only (no rust build):
    pip install -e .            # uses maturin backend
    # or manually:
    cargo build --release -m crates/jutsu-core/Cargo.toml \
      && cp target/release/lib_jutsu.so src/jutsu/_jutsu.so

Tests run against `src/` directly via pytest's `pythonpath = ["src"]`, so no
install step is required during development.


## Evaluator port notes (slice C-v4a)

Plain template inheritance now runs inside rust: `{% extends %}` chains, block
invocation with the code generator's runtime guards (`extends_so_far` /
`has_known_extends`, mirrored dynamically because a non-executed branch that
contains an `extends` has no observable effect anyway), `super()` implemented by
registering the rust block functions into python's own `Context.blocks` so
python's `Context.super` / `BlockReference` -- including the "there is no parent
block called ..." undefined message and repeated renders -- run unchanged, and
`self` via a real `runtime.TemplateReference`. Required blocks check their list
length before invoking, raising the same translated `TemplateRuntimeError`.

Scoping follows codegen: block functions get an independent symbol table (loads
always resolve from the python context, stores stay local through the new
`local_only` marker), while soft frames of `if` preserve toplevel/rootlevel and
every other construct resets them -- matching which nested blocks are guarded or
dropped. Extends is only legal where codegen accepts it (root body or inside
`if` branches); anything below a block/macro/call-block boundary falls back, as
do scoped blocks (derived eval contexts), non-string extends targets and parents
that cannot be loaded/parsed from the provided sources -- python's loaders stay
in charge for those either way.

Validated by 13 fixed differential inheritance cases in `tests/test_rust_eval.py`
(multi-level chains, nested overrides, super at every level including repeated
calls, self references before and after override definitions, required blocks
both ways, dynamic extends through variables) plus a structured fuzz corpus of
random two/three-level template chains (`scripts/block_fuzz.py`, seeds 1-5 with
200 chains each): ok=58 exc=811 fallbacks=2131 mismatches=0; the only fallback
reason classes in the whole corpus are scoped blocks, duplicate block names
within one template (python's own compile-time failure) and extends parents that
are not provided or cannot be parsed -- where python raises too. Full suite 990
passed with the rust core active. Deferred follow-ups: scoped blocks' derived
context semantics, parent-side error parity instead of fallback, includes /
imports (`{% include %}`, `{% import %}`) as slice C-v5.

## Evaluator port notes (slice C-v4b)

Scoped blocks now run inside rust too. A scoped invocation evaluates its
`dump_local_context` equivalent at the call site: the live scope frames of the
interpreter instance are merged from the top down -- inner layers shadow outer
ones exactly like `Symbols.find_ref`, names owned but still `missing` stay out
of the derived dict (and still shadow, matching the single reference per name),
and the walk stops after the first *boundary* frame: scopes pushed by template
roots and block functions are where a generated function's symbol chain ends,
so nothing below them is ever dumped. The mapping goes through python's own
`Context.derived`, which merges it over the current vars, copies the blocks
lists and shares the eval context -- byte-identical semantics by construction.
The derived object flows onward: block functions run with whatever caller
passed (`BlockFunc.__call__` no longer ignores its argument), `super()` /
`TemplateReference` bind on that same object, nested scoped invocations derive
from it again, and macro closures capture the context current at their own
definition (the generated code's closure over the nearest enclosing function's
`context` variable) rather than whatever caller passes later.

Two systematic mirrors rounded out the slice. First, visit_For's `extended_loop`
is forced by *any* scoped block below a for node -- not just by a `loop` load or
recursive mode -- so the rust loop switches to its LoopContext branch for those
templates as well (the stores of such a loop include the special variable, which
is what makes them dump into derived contexts). Second, test-filtered loops that
would need the code generator's reciter-wrapping / LoopContext-over-the-filter-
generator path are now rejected at scan time instead of mid-execution: an
unsupported report from inside a block function or macro body could no longer
turn into a clean engine switch (it would surface as a python `RuntimeError`
instead), and falling back before anything runs is always allowed -- the whole
statement corpus including never-executed positions keeps that behavior green.

Validated by 10 fixed differential scoped cases (`tests/test_rust_eval.py`:
visibility of loop stores through derived contexts, non-scoped invocations not
seeing them, for-else frames excluding the loop layer, parent loops driving a
derived invocation whose child override reads the parent's locals and chains
`super()` across two levels, scoped nested inside block functions where the
symbol chain ends at that frame, macros defined under a scoped invocation
closing over the derived context, scoped blocks in macro bodies seeing their
parameters as dumped stores, required+scoped raising `Required block 'rb' not
found`, dynamic extends with both branches agreeing) plus the inheritance fuzz
corpus rerun over seeds 1-5 x600 chains: ok=339 exc=3023 fallbacks=5638
mismatches=0 -- the scoped reason class disappeared entirely, and what remains
is exactly the two known deferred classes (duplicate block names within one
template where python's own codegen fails at compile time, unloadable/unparsable
extends parents). Statement corpora seeds 1-10 x8k (`scripts/fuzz_v2.py`), the
macro corpus seeds 1-7 x3k (`scripts/macro_fuzz.py`) and the full suite (991
tests) all green with the rust core active; `cargo test` unchanged at 17.
Remaining deferred: parent-side error parity instead of fallback, includes /
imports as slice C-v5.


## Evaluator port notes (slice C-v5)

Includes and imports now run inside rust as well, with python's loaders staying
fully in charge of the actual template loading.  The lookup function is picked
exactly the way codegen picks it -- a literal string goes to `get_template`, a
literal sequence to `select_template`, anything else (variables, expressions) to
`get_or_select_template` -- and every call passes *this module's* name as the
loader parent argument, so relative names resolve against the template that
contains the statement.  That last piece needed a notion of "current module":
the interpreter carries a `tname`, macro closures and block functions capture the
module they were compiled into (their own `CodeGenerator.name`), and an extends
parent's rendering swaps it for the parent's name and restores it afterwards --
one generator per template module, exactly like python.  A join-path suite with
a path-joining loader environment discriminates all three cases: a child-side
override's include resolves against the child module, a parent's own block body
against the parent, and a sub-directory sibling reaches its own directory file.

`ignore missing` catches only `TemplateNotFound` and wraps only the lookup --
the generated code has no try-block around the rendering itself -- so errors
raised by included bodies propagate untouched; select-list misses surface as
python's own `TemplatesNotFound` with the rendered name list, including the
"none of the templates given were found: ..." message.  With-context includes
call python's own `template.new_context(context.get_all(), True, dump_locals())`
and then iterate the root render function pushing its parts into the caller's
buffer -- reusing byte-for-byte the boundary-aware local dump introduced for
scoped blocks in C-v4b (the same walk that stops at generated-function symbol
chains), which is why stores made before the include reach the included body
while deeper frames stay invisible below boundaries.  Without-context includes
take `_get_default_module()._body_stream` with no arguments, matching compiled
engines and letting python cache the module on the `Template` object across
renders.

Imports mirror `visit_Import` / `visit_FromImport`: `{% import %}` builds a fresh
module through `make_module(all, True, locals)` when context flows in, otherwise
the cached default module -- *with* this context passed along so newly appearing
globals reach it -- and then stores per the codegen rules: slot store always, at
toplevel additionally a direct write into `context.vars`, plus dropping public
aliases from `exported_vars` (an imported module never re-exports).  Named
imports resolve through python's own `getattr(module, name, missing)` falling
back to an undefined built by the environment with codegen's exact message --
which quotes the module name and the original attribute name, not the alias.

Validated by 34 fixed differential cases (context splits, ignore-missing versus
strict raising `TemplateNotFound`, select lists incl. empty-list and nested-list
errors, dynamic targets through variables incl. undefined names, imports with
and without context inside loops / block bodies / macro bodies / caller bodies /
set- and filter-block buffers, underscore aliases keeping their exported_vars
treatment, included templates that themselves inherit or nest includes, runtime
errors crossing the module boundary) plus a join-path suite of three path
templates.  A structured include/import fuzz corpus (`scripts/include_fuzz.py`,
seeds 1-3 x400): ok=643 exc=557 fallbacks=0 mismatches=0 -- zero fallbacks, so
every generated shape is now decided by the rust engine.  Macro / call-block
wrappers are deliberately excluded from that generator: python's own machinery
swallows some render-time errors raised inside *invoked* macro bodies into
unconsumed generator objects whose repr embeds an object address, making those
shapes un-comparable rather than merely different; the fixed cases cover includes
inside macro and caller bodies where nothing raises.  Statement corpora seeds
1-2 x8k (`scripts/fuzz_v2.py`), macro corpus seed 1 x3k
(`scripts/macro_fuzz.py`) and inheritance chains seed 1 x150 all rerun green, the
full python suite passes at 993 tests with the rust core active, `cargo test`
unchanged at 17.

Slice C-v6 -- autoescape and volatile regions.  The code generator's compile-time evaluation context is now mirrored per region next to the live one, so constant folding (including python's non-markup-aware `Concat.as_const`), wrapper choice and markup joins follow the generated engine exactly; `{% autoescape %}` tags with foldable options fix wrappers at entry while volatile regions consult the live attribute per part.  Block functions compile from module-start defaults because python emits them after every scoped tag reverted, which also exposed a latent bug: silent block invocations nested inside scope tags after a known top-level extend were dropped wholesale instead of only while the frame chain stays toplevel (python renders such overrides twice -- once through the inheritance chain and once at their position).  Call blocks, filter blocks and recursion levels push raw objects into the caller buffer.  Fixed suites plus new autoescape parity and inheritance probes green; statement seed 1 x8k rerun ok=1343 exc=6576 fb=81 zero diffs, include/macro/block corpora rerun zero mismatches, suite at 994 tests, cargo test still 17.  Remaining deferred: parent-side error parity instead of fallback, async environments falling out wholesale,
and the performance pass.


Slice C-v7a -- performance pass part 1: per-source parsed AST cache in the
rust evaluator.  The core gained split entry points: compile_ast keeps a parse
outcome alive (the tree itself or a deterministic lexer/parse failure) as a
handle object, and eval_parsed evaluates such a handle with exactly the same
result tuples as the single-shot path, including re-raising stored lexer errors
with their original python arguments.  The driver caches handles keyed by the
lexer-settings tuple plus source, template name and filename -- names belong to
the key because wrapped lexer-error arguments bake them in at compile time;
failures cache too since they are deterministic for a key.  Handles live in an
LRU bounded at 1024 entries; cores without the split entry points keep working
through the old single-shot function untouched.  Benchmarks (scripts/
bench_perf.py, N=3000): expression template -- rust cold unique-source eval
29.7 us vs python cold parse+compile+render 235.8 us (~8x win), python warm
cached render 5.2 us vs rust warm cached-AST eval 10.0; statement template --
rust cold 143.5 vs python cold 769.8 (~5x win), python warm 6.3 vs rust warm
20.3, so caching costs about a seventh of the cold path but compiled execution
still wins for warm renders and the default stays unflipped.  Validation: five
new cache tests (hit-skips-lexing, lexerr reproducibility incl. per-name keys,
lexer-settings isolation, eviction roundtrip, cached unsupported reasons); all
corpora rerun with identical counts to before at zero mismatches; full suite
999 passed with the cache active, cargo test still 17.  Remaining deferred:
parent-side error parity instead of fallback, async environments falling out
wholesale, and the rest of the performance pass (cutting per-node pyo3 round-
trips toward warm-rust parity).

## Retarget (2026-11-01): relaxed completion criteria (PLAN_C_DONE.md)

Phase C stalled on two obligations with no reachable end: making warm rust
*beat* python's compiled cached render, and chasing exception-type/message
parity on every error shape.  Both are reclassified:

* **R1 success parity only.**  Templates that render successfully under
  python must render byte-for-byte identically from rust or decline
  cleanly; reproducing exceptions is no longer chased -- uncertain shapes
  fall back, error-path divergences get recorded as accepted.
  Parent-side inheritance error parity, async runtime modeling and the
  macro-body generator-swallow quirk are closed as accepted divergences.
* **R2 hot-load comparability band replaces the beat-gate.**  Warm (cached)
  loads only need to be similar to python's: <= 4x python warm on both
  bench shapes AND < 50 us absolute, with cold rust >= 3x faster than
  python cold.  Measured today (N=3000): expression rust-warm 10.5 us vs
  python-warm 5.0 (2.1x); statement rust-warm 21.1 vs 6.3 (3.3x); cold
  wins 7.8x / 5.2x -- the band holds already, so no perf blocker remains;
  the runtime.rs mirrors move to optional post-flip backlog.
* **R3 accepted trade-off.**  Repeated renders of rust-served templates
  will cost ~2-4x python's warm cached path after the flip; the wins are
  cold/first-load (~5-8x) and future warm-path work.

Remaining Phase-C slices: C-v8a (wire evaluator into `Template.render`
behind `JUTSU_RUST_EVAL`), C-v8b (cross-template serving), C-v8c (measure
& flip default); optional polish C-v9.  Phase D is split into four
parallel packages D1-D4 plus backlog D5 -- see PLAN_D_PARALLEL.md.

## Settled behavior: the extension fallback rule (Phase D, package D1)

The rule an ecosystem can rely on, now enforced end-to-end and covered by
tests/test_ext_rust.py:

* **Any extension contributing parse tags, `filter_stream` or `preprocess`
  forces the python parse+codegen path** -- and therefore never rust serving.
  All four shipped extensions do exactly that (`loopcontrols` contributes
  `break`/`continue`, `do` contributes `do`, `i18n` contributes `trans`,
  `debug` contributes `debug`), so they are always python-parsed and python-
  compiled.  The predicate is the same one the parser has used since
  PLAN_PARSER.md (`_extensions_contribute`) and, after C-v8a, the serve-side
  predicate `rust_eval.eligible` reuses it.
* **Pure runtime extensions -- filters and tests only -- stay rust-eligible.**
  Filters and tests resolve through the real python `Context`, so nothing
  needs parse-time help; a no-tags extension renders identically through the
  python engine and through the rust evaluator, and keeps selecting the rust
  parser.
* **Every shipped extension renders exactly as upstream jinja does.**  Each
  one was diffed against Jinja2 3.1.6 installed alongside this fork:
  loopcontrols and `do` match byte-for-byte; `debug` matches once the two
  unavoidable differences are normalized (the package prefix inside class
  reprs, and object addresses); i18n matches with translations installed,
  including plural forms -- and, shared with upstream, the trans block's
  literal singular/plural strings are *not* looked up in the mapping (only
  gettext callables are), while oldstyle ngettext returns the translated
  format string without substituting the count.
* **Error paths decline cleanly rather than guessing.**  The rust evaluator
  has no extension machinery, so extension syntax is a parse failure there;
  verified byte-identical to what python's own parser reports for the same
  source without the extension (`Encountered unknown tag 'break' ...`), which
  is exactly the decline R1 asks for.
* **i18n extraction keeps working through the python parse path.**
  `extract_from_ast`, `babel_extract` and `Environment.extract_translations`
  all verified; instrumented runs confirm that with i18n loaded the parse is
  python, so trans nodes exist for extraction to find.  (Plain environments
  may extract from a rust-parsed tree -- both produce equivalent ASTs.)
* **The C-v8a serve predicate matches the rule** and adds its own conditions:
  async, sandboxed and native value environments are never eligible, and
  nothing is eligible while `JUTSU_RUST_EVAL` is off.  Verdicts are per-
  environment-shape: two environments with different extension sets get
  independent answers (the B2 two-environment probe rule).

Validation for D1/D2 together: full python suite green at 1036 passed with
default engines; the three extension suites (test_ext.py forked unchanged,
test_ext_rust.py, test_ext_thirdparty.py) green under both default and
`JUTSU_RUST_EVAL=1`; cargo tests unchanged at 17; zero edits to existing src
files by either package.

Third-party extension compatibility is settled in docs/EXT_COMPAT.md: the
extension API surface measured identical to upstream (eight public members),
so no `jutsu.ext.api` shim is needed; extensions must subclass
`jutsu.ext.Extension`; code that keeps importing real `jinja2` gets
upstream's independent engine, with a documented hazard -- registration is
duck-typed, so such an extension is silently accepted into a jutsu
environment and renders through a mixed AST (jinja2.nodes.Call carrying
jutsu.nodes.Const children) purely by structural coincidence.  The
`jinja2`-named alias package question stays deferred to the Phase-F drop-in
experiment.

## Settled behavior: NativeEnvironment exclusion (Phase D, package D4)

The D4 *minimum* gate is closed: native value environments are excluded from
rust serving and the existing native test suites run green with the rust core
active.  The exclusion itself was already enforced by the C-v8a serve
predicate's strict `type(environment) is not Environment` check --
`NativeEnvironment` subclasses `Environment`, so it is never rust-eligible,
while a plain `Environment` (or an overlay that shares the exact type) is.
What this slice adds is a *pinned* assertion in tests/test_nativetypes_rust.py
so the gate cannot silently regress:

* `test_native_environment_excluded_from_rust_serving_predicate` asserts
  `rust_eval.eligible(NativeEnvironment()) is False`, with a plain-Environment
  control (`eligible(Environment()) is True` when the core is present) proving
  the exclusion is native-specific rather than "rust off".
* `test_native_template_not_rust_served_returns_objects` proves a shape that a
  plain Environment would serve from rust (`{{ x }}`) still renders through
  python codegen under NativeEnvironment -- returning the actual list/int
  object, not text, which the text-returning rust evaluator could never do.

Verified: the full native suite (test_nativetypes.py + test_nativetypes_rust.py)
runs at 38 passed with the rust core active and `JUTSU_RUST_EVAL=1`.  The D4
*stretch* -- serving simple native templates from rust via a mirrored output
mode -- stays a post-flip, coordinated item (TODO.md Phase D).

## D1/D2 follow-up resolved: flag-on path fully green (2026-12-04)

The last five known divergences under `JUTSU_RUST_EVAL=1` now pass -- the full
suite is green at 1063 passed, 1 skipped with the flag set explicitly.  The fix
is clean decline (R1), not a rust-side reimplementation: templates whose filter/
test names fall outside the native registry (e.g. `test_multiple_tests`' custom
`matching` test) get `_rust_serve = False` at serve time and render through
python codegen, which reproduces the exact side-effect count (both `is matching`
calls fire once) and output; the pass_context trio and `test_runtime_error`
resolve through the same scan/decline path.  The flag-on path is therefore fully
green, so the D1/D2 follow-up item in TODO.md is closed.

## Phase C close-out: C-v8a + C-v8c landed (2026-12-04)

With the five flag-on divergences resolved (above), slices C-v8a and C-v8c are
closed; only C-v8b (cross-template serving) remains open in Phase C.

* **C-v8a** -- the evaluator is wired into `Template.render` behind
  `JUTSU_RUST_EVAL`; serve-side tests live in `tests/test_rust_serve.py` and
  render instrumentation is the `env.render_count` / `rust_render_count`
  counters in `environment.py`.  Full suite green with the flag on.
* **C-v8c** -- the default flip was already done (`JUTSU_RUST_EVAL` defaults ON,
  commit c756e61); this slice re-measured the gates fresh.  Full suite is green
  at 1063 passed, 1 skipped under **both** `JUTSU_RUST_EVAL=1` and `=0` (python
  codegen stays reachable).  Bench (`scripts/bench_perf.py`, which now forces
  `=0` so the python baseline is genuine codegen rather than silently rust-
  served) against the R2 comparability band, both shapes in-band:

  | shape   | cold rust vs py (>=3x) | warm rust vs py (<=4x) | warm rust abs (<50us) |
  |---------|------------------------|------------------------|-----------------------|
  | expr    | 10.7x                 | 1.08x                 | 5.5 us               |
  | stmt    | 5.7x                  | 2.64x                 | 16.7 us              |

## Working state (2026-11-02): sweep after an interrupted multi-agent night

No session finished cleanly between commits f978110 and this line; the
working tree carried half-finished work from two in-flight slices.  This
sweep records what landed, what is still open, and cleans up scratch files
left inside the repo (moved to scratch/junk-2026-11-02/, not deleted).

* Slice C-v8a is IN PROGRESS, not complete.  Landed: rust `check_supported`
  serve-decision entry point; python-side eligibility predicate
  (`rust_eval.eligible`), per-template serve verdict cached on the template
  object, and render-through-rust wired into `Template.render` behind
  `JUTSU_RUST_EVAL` (default off); template source retention through
  `Environment.from_string` and the loaders' `from_code` path.  The scan now
  also rejects dynamic call / filter / test arguments at compile time, which
  closes the verdict-vs-scan disagreement behind the two 'dynamic call
  arguments' suite failures reported by D1.  Measured: default suite green at
  1036 passed with the wiring in place; cargo unchanged at 17; under
  `JUTSU_RUST_EVAL=1` five failures remain (5 failed, 1031 passed) -- all
  previously known output/traceback divergences, now down from seven.  Not
  done: serve-side tests, render instrumentation, and the remaining five
  shapes; exit criteria in PLAN_C_DONE.md still apply.
* Phase E slice E0 is STARTED, not complete.  `js/package.json` plus a
  repaired `js/src/values.mjs` (the file was truncated mid-function: the
  `reprElement` body, `objectTypeRepr`, `isPlainObjectish` and the closing
  brace of the `Undefined` class were missing; now completed against
  `runtime.py` / `utils.object_type_repr` message shapes).  Clean under
  node --check.  Filters, tests registry, environment scaffold, index and
  the js/test/ suites are not started; nothing in js/ is settled behavior
  yet -- no E0 rule is pinned until its differential test lands.

## Working state (2026-11-04): slice E0 wrap-up after the second crash

A session crashed again while extending `js/src/values.mjs` with bridge
helpers; this sweep commits what survived and pins one real divergence found
while checking it.  Landed here: the pending values diff (pyLen/pyIter/
pyEq/pyCompare/pyContains/reprElement family plus type-mapping notes), all
the js files recovered from before them (`filters`, `tests`, `environment`,
`index`, README, test suites and golden generator) verified to parse clean;
node --test green at 156 including four direct environment-shell rule tests
(constructor validation, undefined-factory selection by name/class/subclass,
autoescape callable plumbing, decline-not-guess compile/render/attachBackend
contract per decision D-E3).

Measured against engine truth: python `Environment.getitem` is literally
`obj[argument]`, so negative subscripts wrap on lists; JS tryItem rejected
them outright -- repaired and pinned as new golden cases gi-list-neg /
gi-list-neg-oob captured fresh from the real engine.  Golden file regenerates
deterministically (141 cases).

Deliberately NOT settled: pass-kind and lookup-matrix rule suites beyond what
golden replays cover were in flight when this session's own writes began
dropping mid-line; they are left out rather than committed half-written, so
later sessions must treat E0 as still open (TODO.md Phase E carries the
status).  The inert placeholder js/test/debug_int.mjs stays untracked.

## Working state (2026-12-03): Phase E slices E5/E6/E7 + JS rule suites landed

The pure-Rust engine and its WASM/JS surface are now built and verified
end-to-end.  All of the following were done in this session and re-verified on a
clean rebuild:

* **E5 -- pure-Rust evaluator** (`crates/jutsu-core/src/rust_eval.rs`, new):
  a standalone tree-walker over the shared `Av` AST using native `RValue` + the
  existing native filters/tests (no pyo3, no host runtime).  Serves the
documented subset -- expressions (consts, names, int-preserving arithmetic,
  short-circuit bools, chained comparisons + membership, ternary, `~` concat,
  list/dict literals, `.attr`/`[key]`/slices, native filters/tests, `range`) and
  statements (text output, `{% set %}` name+tuple targets, `{% if/elif/else %}`,`
  `{% for %}` with else + per-item if).  Declines everything outside it with a
  typed error (R1: never render a wrong answer) -- cross-template nodes,
  blocks/macros/callblocks, `{% with %}`, set-blocks, recursive loops, tuple
  values, keyword/dynamic calls.  Backed by `crates/jutsu-core/src/json.rs`
  (a dependency-free JSON -> `RValue` decoder for the WASM var boundary).
* **E6 -- WASM render binding + JS wiring** (`wasm/src/ffi.rs`,
  `js/src/wasm-backend.mjs`, new): the wasm crate re-exports the pure-Rust core
  via a hand-written FFI boundary exposing `render(source, vars) -> String`
  (hand-written because the build env has no wasm-bindgen CLI and no network --
  decision D-E1).  Builds to wasm32-unknown-unknown; the JS loader instantiates
  it directly and is attachable as a selectable Environment backend.
  **Differential: `scripts/diff_rust_render.py` renders 59 templates through
  python jutsu AND the WASM engine in Node -- all 59 match byte-for-byte.**
* **E7 -- hotswap jinja2** (`src/jutsu/hotswap.py`, `docs/HOTSWAP_JINJA2.md`,
  new): opt-in meta-path alias mapping `jinja2`/`jinja2.*` -> `jutsu`/`jutsu.*`
  (same module object, so identity checks hold), with `enable()`/`disable()` and
  `JUTSU_HOTSWAP_JINJA2=1`.  Verified by `scripts/check_hotswap.py` (a CI job).
* **JS rule suites** (`js/test/pass-kind.test.mjs`,
  `js/test/lookup-matrix.test.mjs`, new): pin first-arg injection for each
  `pass` mode and the full getitem/getattr matrix.  The lookup matrix exposed a
  real bug -- Node v26/V8 reports array `.length` as an own key, so
  `getattr([1,2], "length")` was leaking `2`; fixed in `js/src/environment.mjs`
  by also blocking names on `Array.prototype` (python lists have no `.length`).

Verification (all green on a clean rebuild): `cargo test --no-default-features`
55 passed; wasm32 build ok; wasm FFI host tests 5 passed; `node --test` **181
passed**; differential 59/59 byte-for-byte; hotswap check all pass.  The pyo3
default lib still compiles (E1 gate).  TODO.md Phase E checkboxes updated to
match; the node-package item stays open for the web bundle + wasm-pack test
matrix (blocked offline).

### Follow-up (same day): differential + hotswap wired into pytest, JS matrix added

On top of the above, the parity checks are now part of `python -m pytest` (not
only standalone scripts), and a hand-rolled wasm-pack-style test matrix was
added to the JS layer:

* **`tests/test_wasm_differential.py`** -- imports the canonical corpus +
  renderers from `scripts/diff_rust_render.py` (one list to maintain) and asserts
  python jutsu == WASM rust byte-for-byte.  Skips where node/the wasm module are
  absent, so it runs only in CI's rust-wasm job.
* **`tests/test_hotswap.py`** -- proves the jinja2->jutsu alias in a fresh
  subprocess (identity, `from ... import`, submodule following, render-through-
  alias, env-var self-enable, disable) plus an in-process enable/disable
  mechanics test that never imports jinja2.
* **CI** (`e-js-wasm.yml` rust-wasm job): now installs pytest+trio and runs
  `python -m pytest tests/test_wasm_differential.py tests/test_hotswap.py`, so
  both suites actually execute in CI.  Also fixed a pre-existing invalid-YAML
  job name (`@jutsu/core ...`) that PyYAML rejected by quoting it.
* **`js/test/wasm-matrix.test.mjs`** + `wasm-matrix.json` -- a data-driven
  parity table (59 rows generated from python jutsu over the canonical corpus via
  `scripts/gen_matrix.py`); the JS test renders every row through the WASM
  backend and asserts byte-for-byte.  Node suite is now **183** passed.

Everything above re-verified green on a clean rebuild (native 55, wasm FFI 5,
node 183, differential 59/59, hotswap all pass).

## Working state (2026-12-08): browser bundle -- last piece of the Phase E node-package item

The `@jutsu/core` TODO item's remaining sub-goal (single-file browser web
bundle + isomorphic loader) landed; no bundler or wasm-pack involved, because
the core is zero-import by design (`wasm/src/ffi.rs`) -- there is nothing to
bundle, only bytes to embed.

* **Isomorphic loader** (`js/src/wasm-backend.mjs`): rewritten with zero
  static node imports (node builtins are now lazy, behind runtime detection),
  so the same file runs in Node and in a browser.  `loadWasmBackend(source)`
  accepts a file path (Node) / URL (browser, fetched; URLs also fetch in Node)
  / raw wasm bytes (everywhere).  The FFI wrapper was factored into an
  exported pure function `instantiateBackend(bytes)` -- single source of truth
  for the boundary logic.  Backward compatible: all pre-existing call sites
  (`loadWasmBackend()` default, `jutsuWasmBackend()`) unchanged.
* **Single-file browser bundle** (`scripts/build_browser_bundle.mjs` ->
  `js/dist/jutsu-wasm-browser.mjs`): generator embeds the built wasm as base64
  and copies `instantiateBackend` verbatim from wasm-backend.mjs (with a purity
  guard that fails if it ever gains node imports), then self-verifies by
  importing the bundle and rendering a smoke template before exiting.  A page
  does `import { loadWasmBackend } from "./jutsu-wasm-browser.mjs"` -- no
  server, fetch or build step at the use site.
* **Tests**: new `js/test/browser-bundle.test.mjs` (self-contained check,
  embedded render cases incl. autoescape + R1 decline; skips when unbuilt) and
  two additions to `wasm-backend.test.mjs` exercising the browser code paths
  from Node (fetch over a local HTTP server; raw bytes).  Node suite **189**
  passed on Node v22.23.5.
* **CI** (`e-js-wasm.yml` rust-wasm job): "Build single-file browser bundle"
  step before the JS suite; `scripts/build_wasm.sh` also builds it locally when
  node is available (guarded, so the pre-setup-node CI position stays valid).
* js/README.md gains a "Browser / single-file bundle" section; TODO.md Phase E
  node-package item closed.

## Working state (2026-12-08): main CI red -- four independent regressions fixed

CI on `main` (`acdaca3`) was failing in three workflows. Root causes and fixes
(branch `fix/main-tests`, one commit each):

* **`ci.yml` "Rust tests" (all 4 python jobs)** -- link failure
  `undefined symbol: _Py_Dealloc`.  The pure-rust decoupling left the test/
  example binaries referencing pyo3 C-API symbols (`ParseErr.lexerr` is
  `Arc<Py<PyAny>>` under the pyo3 feature; its Drop calls `register_decref`,
  and any parser error path pulls it in), while the `extension-module`
  feature never links libpython.  Fix: run the unit tests with
  `--no-default-features` (the pure-rust core -- the same canonical command
  `build_wasm.sh` / Phase E already use; verified 55 passed).  The pyo3
  boundary is exercised by this job's pytest suite instead.
* **`ci.yml` "unicode tables" (both jobs)** -- first run of the job added in
  Phase F: `gen_unicode_tables.py` imported `jutsu._identifier` through the
  package, pulling markupsafe in via `jutsu/__init__`, but that job installs
  nothing.  Fix: load `_identifier.py` directly from its source file (it only
  imports `re`); generator output unchanged (verified with `python -S`, no
  drift).
* **Phase E JS suite (both jobs)** -- `node --test test/` fails on CI's Node 22:
  the < 23 test runner rejects directory positional arguments (tries to execute
  the path as a module -> MODULE_NOT_FOUND).  Fix: glob `test/*.test.mjs`
  explicitly in `scripts/build_js.sh` + `package.json`; verified 183/183 on
  Node v22.23.5.
* **Publish "Build WASM"** -- the hand-written FFI rewrite (E5/E6) removed
  wasm-bindgen from the wasm crate, so `wasm-pack build --target web` died with
  "Ensure that you have wasm-bindgen as a dependency".  Fix: build directly
  with `cargo build --release --target wasm32-unknown-unknown` (like
  build_wasm.sh), copy the module into `pkg/`, and verify through the
  hand-written loader (`render('Hello {{ name }}!') == 'Hello world!'`) instead
  of the stale generated `tokenize` bindings; dropped the unused wasm-pack
  install step.

All previously failing steps re-verified locally with the exact CI commands:
cargo test (pure-rust) 55 passed; cargo build --release ok; rust core loads;
pytest **1064 passed, 1 skipped**; unicode generator in sync; node 22 suite
183/183; wasm render check ok.
