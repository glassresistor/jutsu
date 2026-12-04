// Hand-rolled wasm-pack-style test matrix (Phase E, slice E2/E3).
//
// A data-driven parity table: every row of `wasm-matrix.json` is rendered
// through the WASM backend and asserted byte-for-byte against a pinned
// expected output.  The fixture was generated from python jutsu over the
// canonical differential corpus (`scripts/gen_matrix.py`), so this locks
// cross-language parity at the JS layer -- exactly what wasm-pack's
// `#[wasm_bindgen_test]` table would provide, written by hand because the build
// environment has no wasm-pack and no network (decision D-E1).
//
// Skips cleanly when the .wasm is not built (standalone JS job); the CI
// rust-wasm job builds it first so the matrix runs for real.

import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const WASM = join(here, "..", "dist", "jutsu_wasm.wasm");
const hasWasm = existsSync(WASM);
const skipReason = hasWasm ? false : "wasm not built (run scripts/build_wasm.sh)";

import * as V from "../src/index.mjs";

const ROWS = JSON.parse(readFileSync(join(here, "wasm-matrix.json"), "utf8"));

test("matrix fixture is non-trivial", () => {
  assert.ok(ROWS.length >= 50, `expected a substantial matrix, got ${ROWS.length}`);
  for (const row of ROWS) {
    assert.ok(typeof row.t === "string", "row.t is the template");
    assert.ok("v" in row && "ae" in row && "expected" in row, "row has v/ae/expected");
  }
});

// The whole matrix as a single test keeps node's reporter output compact while
// still asserting every row; the failure message names the first mismatching
// row so it is easy to locate.
test("wasm backend reproduces the full matrix byte-for-byte", { skip: skipReason }, async () => {
  const backend = await V.jutsuWasmBackend();
  const bad = [];
  for (const { t, v, ae, expected } of ROWS) {
    let actual;
    try {
      actual = backend.render(t, v ?? {}, { autoescape: !!ae });
    } catch (e) {
      actual = "ERR:" + (e && e.message ? e.message : String(e));
    }
    if (actual !== expected) bad.push({ t, v, ae, expected, actual });
  }
  assert.deepEqual(
    bad,
    [],
    `\n` + bad.slice(0, 10).map((b) =>
      `template: ${JSON.stringify(b.t)} vars=${JSON.stringify(b.v)} autoescape=${b.ae}\n`
      + `  expected: ${JSON.stringify(b.expected)}\n  actual  : ${JSON.stringify(b.actual)}`
    ).join("\n"),
  );
});