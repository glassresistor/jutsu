// WASM backend rule suites (Phase E, slice E2).  Proves the pure-Rust engine
// renders from Node through the hand-written FFI boundary, byte-for-byte,
// and is attachable as a selectable Environment backend.  These tests skip
// cleanly when the .wasm has not been built (the standalone JS job does not
// build it) so `node --test` stays green on its own; scripts/build_wasm.sh +
// the CI rust-wasm job build the module and run them for real.

import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const WASM = join(here, "..", "dist", "jutsu_wasm.wasm");
const hasWasm = existsSync(WASM);

import * as V from "../src/index.mjs";

const skipReason = hasWasm ? false : "wasm not built (run scripts/build_wasm.sh)";

let backend = null;
test("load the wasm backend", { skip: skipReason }, async () => {
  backend = await V.loadWasmBackend();
  assert.equal(typeof backend.render, "function");
});

test("renders templates byte-for-byte from node", { skip: skipReason }, async () => {
  const b = await V.jutsuWasmBackend();
  assert.equal(b.render("Hi {{ name }}!", { name: "world" }), "Hi world!");
  assert.equal(b.render("{{ 1 + 2 * 3 }}", {}), "7");
  assert.equal(b.render("{{ -7 // 2 }}", {}), "-4");
  assert.equal(b.render("{{ xs | join(', ') }}", { xs: ["a", "b", "c"] }), "a, b, c");
  assert.equal(b.render("{% for i in range(3) %}{{ i }}{% endfor %}", {}), "012");
  assert.equal(b.render("{% if n > 5 %}big{% else %}small{% endif %}", { n: 9 }), "big");
  assert.equal(b.render("[{{ missing }}]", {}), "[]"); // undefined -> empty
});

test("autoescape escapes interpolation", { skip: skipReason }, async () => {
  const b = await V.jutsuWasmBackend();
  assert.equal(
    b.render("{{ x }}", { x: "<a>&'b'" }, { autoescape: true }),
    "&lt;a&gt;&amp;&#39;b&#39;"
  );
});

// The backend is attachable and usable through the Environment (D-E3: it is a
// real selectable backend, not a secret second interpreter).
test("attaches to an Environment as a selectable backend", { skip: skipReason }, async () => {
  const b = await V.jutsuWasmBackend();
  const env = new V.Environment().attachBackend(b);
  assert.equal(env.render("{{ n + 1 }}", { n: 41 }), "42");
  // compile -> render round-trip
  const compiled = env.compile("{% for x in xs %}{{ x }}{% endfor %}");
  assert.equal(env.render(compiled, { xs: ["a", "b"] }), "ab");
});

test("declines unsupported nodes with a typed error (R1)", { skip: skipReason }, async () => {
  const b = await V.jutsuWasmBackend();
  assert.throws(() => b.render("{% extends 'base' %}", {}), /not supported/);
  assert.throws(() => b.render("{% macro f() %}{% endmacro %}{{ f() }}", {}), /not supported/);
});