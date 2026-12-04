// Differential driver for scripts/diff_rust_render.py.
//
// Reads a JSON array of cases from stdin: each case is {t, v, ae} where `t` is
// the template source, `v` a JSON-serializable vars object and `ae` an optional
// autoescape flag.  Renders every case through the WASM backend and prints a
// JSON array of results (rendered strings, or "ERR:<message>" on failure) to
// stdout.  The Python harness compares these against python jutsu byte-for-byte.

import { loadWasmBackend } from "../js/src/wasm-backend.mjs";

const backend = await loadWasmBackend();

let input = "";
for await (const chunk of process.stdin) input += chunk;
const cases = JSON.parse(input);

const out = [];
for (const c of cases) {
  try {
    out.push(backend.render(c.t, c.v ?? {}, { autoescape: !!c.ae }));
  } catch (e) {
    out.push("ERR:" + (e && e.message ? e.message : String(e)));
  }
}
process.stdout.write(JSON.stringify(out));