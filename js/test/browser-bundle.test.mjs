// Single-file browser bundle (Phase E).  The bundle is a self-contained ES
// module -- wasm bytes embedded as base64, zero imports -- so a browser page
// can import it with no server or fetch.  These tests skip cleanly when the
// bundle has not been built (the standalone JS job does not build it); the CI
// rust-wasm job builds it via scripts/build_browser_bundle.mjs and runs them.

import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const BUNDLE = join(here, "..", "dist", "jutsu-wasm-browser.mjs");
const hasBundle = existsSync(BUNDLE);
const skipReason = hasBundle ? false : "browser bundle not built (node scripts/build_browser_bundle.mjs)";

let B = null;
test("build the browser bundle import surface", { skip: skipReason }, async () => {
  B = await import(pathToFileURL(BUNDLE));
  assert.equal(typeof B.loadWasmBackend, "function");
  assert.equal(typeof B.jutsuWasmBackend, "function");
});

test("bundle is self-contained (zero imports)", { skip: skipReason }, async () => {
  const fs = await import("node:fs/promises");
  const src = await fs.readFile(BUNDLE, "utf8");
  // No static or dynamic import statements anywhere in the file.
  assert.ok(!/^\s*import[\s{]/m.test(src), "bundle must not contain import statements");
  assert.ok(!/await\s+import\s*\(/.test(src), "bundle must not use dynamic imports");
});

test("renders from the embedded module", { skip: skipReason }, async () => {
  const b = await B.loadWasmBackend();
  assert.equal(b.render("Hi {{ name }}!", { name: "world" }), "Hi world!");
  assert.equal(b.render("{{ 1 + 2 * 3 }}", {}), "7");
  assert.equal(b.render("{{ xs | join(', ') }}", { xs: ["a", "b"] }), "a, b");
  assert.equal(
    b.render("{{ x }}", { x: "<a>&'b'" }, { autoescape: true }),
    "&lt;a&gt;&amp;&#39;b&#39;"
  );
});

test("declines unsupported nodes like the regular backend (R1)", { skip: skipReason }, async () => {
  const b = await B.jutsuWasmBackend();
  assert.throws(() => b.render("{% extends 'base' %}", {}), /not supported/);
});
