# jutsu — to-do list

Reorganized 2026-12-22. Open work lives at the top in dependency order; the
historical phase log was condensed into a summary (details stay in STATUS.md,
PLAN_*.md and ACCEPTED_DIVERGENCES.md). `X` = done, `[ ]` = open.

## Status snapshot (2026-12-22)

* Engine functionally complete across all four targets: CPython (pyo3),
  native Rust (`--no-default-features`), Node.js (`@jutsu/core` + WASM),
  browser single-file bundle. Suite green locally; re-verify before trusting
  any number below or in STATUS.md/HANDOFF.md.
* Phases A–E done; Phase F (release engineering) partially open — see below.
* Version: 3.1.3 (`jinja2`-compatible minor line, fork patch suffix).
* Nothing is published yet; no wheels on PyPI.

## Open work (in dependency order)

### Release engineering (Phase F remainder)

* [~] **manylinux cross-build** — landed locally, pending first CI run: new
  `wheels-manylinux` job in .github/workflows/ci.yml builds portable x86_64
  wheels for cp310–cp313 via cibuildwheel inside pypa manylinux containers,
  with an in-container install+render smoke test. Supporting fix: `[tool.maturin]
  manifest-path` now points at crates/jutsu-core/Cargo.toml so plain PEP 517
  builds work (verified locally with `pip wheel .`). aarch64 + musllinux are
  deliberate follow-ups (QEMU cross-config / separate images). Exit: first green
  run of the job on CI producing manylinux-tagged wheels.
* [x] **publish dry-run** — done locally (2026-12-22): `maturin build --release`
  + `maturin sdist` both succeed; `twine check` passes clean for wheel and sdist
  after adding `readme = "README.md"`; a clean venv install of the built wheel
  imports jutsu, reports the right version, and renders. This dry-run caught a
  real bug: `src/jutsu/__init__.py` was stuck at 3.1.0 while pyproject/Cargo said
  3.1.3 (fixed + guarded by tests/test_version_sync.py). Remaining for first
  public release: tag scheme decision (`vX.Y.Z` matching the crates.io job's
  trigger) and a TestPyPI/PyPI upload step — deliberately not wired until the
  wheel matrix has had a green CI run.
* [~] **credential-guarded publish wiring** — on branch `ci/complete-pipelines`
  (pushed; first CI run pending): `publish.yml` now builds wheel+sdist with
  `twine check`, packs and validates the JS tarball, and gates every registry
  upload (PyPI, npm, crates.io) behind its secret — without keys the jobs stay
  green and leave release-ready artifacts instead of failing. `ci.yml` gains an
  always-on `js` job (`node --test`, no path filter) so the JS pipeline runs on
  every push/PR next to python. Exit: branch CI green; add PYPI_API_TOKEN /
  NPM_TOKEN secrets when ready to cut a real release.

### Engine backlog (post-flip, evidence-gated — do not start without measurements)

* [~] **C-v8b: cross-template serving** — increment A landed (2026-12-22):
  `{% include %}` / `{% import %}` / `{% from ... import %}` templates are now
  rust-served through `Template.render` instead of always falling back to python
  codegen; their target bodies still render via python's loader+codegen machinery
  (the C-v5 design), which has no mid-render decline path. Verified: suite green at
  1068 passed / 1 skipped under both flag settings, pure-rust core tests + clippy clean.
  Remaining for full closure — increment B: `{% extends %}` parents resolved and served
  by rust (verdict-time source collection through the loaders with join-path/`tname`
  semantics preserved; `get_unit` currently needs a srcs channel `render_served` does not
  populate). Exit: the join-path suite in `tests/test_rust_eval.py` stays green, an
  extends-chain template renders rust-served end-to-end with byte-identical output,
  full suite green under both `JUTSU_RUST_EVAL=1` and `=0`.
* [ ] **D5 backlog** — extension hot paths in the rust parser/evaluator, dynamic call
  arguments (`*a` / `**k`) support, async runtime modeling. All are currently
  correct-by-fallback; revisit only with post-flip evidence that a fallback is hot.
* [ ] **C-v9 polish (optional, no gates)** — the measured hoists/caches from
  PROMPT_PERF_2B items B1..B5 plus `runtime.rs` mirrors, landed only where measured
  and proven against the R2 band (`scripts/bench_perf.py`).

### Process rules (always on)

* [ ] Every phase lands with commits; never leave the suite red at commit time.
* [ ] Keep STATUS.md updated per phase; every claim backed by a fresh run.
* [ ] All ports get differential fuzzing (structured generators, not only random
      splices); error-path divergences go to ACCEPTED_DIVERGENCES.md, not chased.

## Completed history (condensed)

Full narratives live in the plan docs and STATUS.md; this is the index.

* **Phase A — fork + rust lexer** (done): jinja2 forked as `jutsu`, imports renamed,
  original suite green; `lexer.rs` wired into `Lexer.tokeniter`; ~68k-case differential
  fuzzing; maturin wheel packaging.
* **Phase B — parser port** (done, PLAN_PARSER.md): full expression + statement grammar
  in `parser.rs` with exact error messages and python-quirk reproduction (`1_2`, `010`,
  raw-tag variants); AST rebuild via `ast_rebuild.py`; differential fuzzing incl. error
  paths; rust parser default-on behind `JUTSU_RUST_PARSER`.
* **Phase C — evaluator port** (done, PLAN_INTERP.md / PLAN_C_DONE.md): tree-walking
  interpreter over the rust AST in `eval.rs` (bytecode emission rejected with evidence);
  slices C-v0..C-v8c covering expressions, statements/scoping, filter blocks,
  macros/call blocks, block inheritance incl. scoped blocks, includes/imports,
  autoescape, per-source AST cache; wired into `Template.render` behind
  `JUTSU_RUST_EVAL` (default ON since c756e61) with clean-decline eligibility predicate
  and instrumentation counters. Performance band met: warm rust <= 4x python warm and
  < 50 us, cold >= 3x faster than python cold; pure-Rust engine is the fastest measured
  (~4.5 us expr).
* **Phase D — extensions & ecosystem** (done, PLAN_D_PARALLEL.md): D1 extension gating/
  fallback correctness (`tests/test_ext_rust.py`); D2 third-party compat + opt-in strict
  gate `JUTSU_STRICT_EXTENSIONS=1` (docs/EXT_COMPAT.md); D3 loaders/bytecache audit
  (pure-python justified by profiling, docs/LOADERS_RUST.md); D4 NativeEnvironment
  exclusion pinned (`tests/test_nativetypes_rust.py`). D5 remains open above.
* **Phase E — JS/WASM** (done, PLAN_JS.md): pyo3 glue behind the `python` cargo feature;
  pure-Rust evaluator `rust_eval.rs`; `jutsu-wasm` crate over hand-written FFI;
  `@jutsu/core` node package with value bridge + filter/test registries; isomorphic
  loader and single-file browser bundle (`scripts/build_browser_bundle.mjs`, wasm as
  base64); hotswap alias so `import jinja2` resolves to jutsu (docs/HOTSWAP_JINJA2.md,
  CI-checked by scripts/check_hotswap.py). WASM renders byte-for-byte vs python
  (59/59 canonical corpus). Parity caveat documented: JS supports the native subset;
  unported filters/tests are absent, never approximated.
* **Phase F — packaging** (partially done): versioning story settled (`3.1.x.y`, minor
  tracks jinja2); drop-in shim `dropin/jinja2/` re-exporting jutsu via hotswap with
  subprocess tests + docs/DROPIN_SHIM.md; unicode-tables drift check in CI (pinned to
  Unicode 15.1, bracketed on py3.10/3.13); clippy deny-warnings job; per-OS wheels +
  sdist jobs. Remaining: manylinux cross-build and publish dry-run above.

### Verification commands (run before claiming green)

```bash
python -m pytest tests/ -q                                  # python suite (~1064 passed, 1 skipped)
cargo test --workspace --locked --no-default-features       # pure-rust core (~55 tests)
cd js && npm test                                           # node suite (~189 tests, Node 22+)
python scripts/gen_unicode_tables.py && git diff --stat     # must be clean (unicode drift)
scripts/build_wasm.sh                                       # wasm + browser bundle
python scripts/bench_perf.py                                # R2 band check
```

### Hard rules / context

* Un-comparable shapes are accepted, not chased (ACCEPTED_DIVERGENCES.md; PLAN_C_DONE.md R1).
  Differential corpora gate on success-path parity only.
* Never invent test files or status numbers; every claim in STATUS.md must be backed by a
  fresh run. RECOVERY_2026-11-08.md is historical context from an earlier corruption
  episode — current tip was green at handoff, re-verify anyway.
* Push rules: remote `git`, sandbox key only via the `/tmp/gitssh.sh` wrapper; never push
  to main directly — branches + PRs (see HANDOFF.md).
