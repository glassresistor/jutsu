// Hand-written Node/browser loader for the jutsu WASM engine (Phase E, slice
// E2).  This is the JS half of the hand-written FFI boundary defined in
// wasm/src/ffi.rs: it instantiates the pure-Rust `jutsu_wasm.wasm` directly
// against `WebAssembly.Instance` (no imports -- the core needs none) and calls
// its `extern "C"` exports.  Functionally identical to a wasm-bindgen binding,
// written by hand because the build environment has no wasm-bindgen CLI and no
// network at build time (decisions D-E1 / D-E6).
//
// The backend exposes `render(source, vars, opts) -> string` and a pass-through
// `compile`, so it can be attached to an Environment via
// `env.attachBackend(await jutsuWasmBackend())`.  It runs the *same* pure-Rust
// core as the Python extension -- one engine, not a second interpreter.

import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));

// The default location of the built module (scripts/build_wasm.sh copies it
// here).  Override by passing an explicit path to loadWasmBackend.
const DEFAULT_WASM = join(here, "..", "dist", "jutsu_wasm.wasm");

/**
 * Instantiate the WASM engine.  `wasmPath` (optional) points at a .wasm file;
 * defaults to the built module in `js/dist/`.  Returns a backend object with
 * `render` and `compile`.
 */
export async function loadWasmBackend(wasmPath = DEFAULT_WASM) {
  const bytes = await readFile(wasmPath);
  // No import object: the core's FFI declares no imports, and Rust's default
  // allocator grows linear memory via the wasm `memory.grow` opcode (no host fn).
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const ex = instance.exports;

  for (const name of ["jutsu_alloc", "jutsu_render", "jutsu_result_len",
    "jutsu_ok", "jutsu_free_last"]) {
    if (typeof ex[name] !== "function")
      throw new Error(`wasm module is missing export '${name}'`);
  }
  if (!ex.memory) throw new Error("wasm module is missing the 'memory' export");

  // Persistent, grow-once input buffers (allocated on the wasm heap via
  // jutsu_alloc and intentionally leaked; only re-allocated when a longer input
  // arrives so the common hot path does no allocation).
  const srcBuf = { ptr: 0, len: 0 };
  const varsBuf = { ptr: 0, len: 0 };
  const encoder = new TextEncoder();

  function ensure(buf, bytes) {
    if (buf.len < bytes.length) {
      buf.ptr = ex.jutsu_alloc(bytes.length);
      buf.len = bytes.length;
    }
    new Uint8Array(ex.memory.buffer).set(bytes, buf.ptr);
    return buf.ptr;
  }

  /**
   * Render a template.  `vars` is a plain JS object (numbers, strings, booleans,
   * null, arrays and nested objects) -- it is JSON-encoded across the boundary
   * into native RValues.  Throws on render/parse errors.
   */
  function render(source, vars = {}, opts = {}) {
    if (typeof source !== "string")
      throw new TypeError("render(): source must be a string");
    const autoescape = !!opts.autoescape;
    const srcBytes = encoder.encode(source);
    const hasVars = vars && typeof vars === "object" && Object.keys(vars).length > 0;
    const varsBytes = encoder.encode(hasVars ? JSON.stringify(vars) : "");

    const sptr = ensure(srcBuf, srcBytes);
    const vptr = ensure(varsBuf, varsBytes);

    const outPtr = ex.jutsu_render(sptr, srcBytes.length, vptr, varsBytes.length, autoescape ? 1 : 0);
    const len = ex.jutsu_result_len();
    // Read the result before any further allocation can move it.
    const out = new Uint8Array(ex.memory.buffer, outPtr, len);
    const text = new TextDecoder().decode(out);
    if (ex.jutsu_ok() === 0) {
      throw new Error(text);
    }
    return text;
  }

  // compile is a pass-through: the native engine renders from source each call
  // (parse+eval is cheap and cache-friendly at this layer); the returned object
  // remembers the source so render(compiled, ...) round-trips.
  function compile(source) {
    if (typeof source !== "string")
      throw new TypeError("compile(): source must be a string");
    return { __jutsuWasm: true, source };
  }

  function renderAny(sourceOrCompiled, vars = {}, opts = {}) {
    const src = sourceOrCompiled && sourceOrCompiled.__jutsuWasm
      ? sourceOrCompiled.source
      : sourceOrCompiled;
    return render(src, vars, opts);
  }

  return { render: renderAny, compile, _raw: ex };
}

/**
 * Convenience: load the default backend (module-level memoized promise).
 */
let _defaultPromise = null;
export function jutsuWasmBackend() {
  if (!_defaultPromise) _defaultPromise = loadWasmBackend();
  return _defaultPromise;
}