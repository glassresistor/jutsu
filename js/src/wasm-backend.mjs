// Hand-written loader for the jutsu WASM engine (Phase E, slice E2) --
// isomorphic: it runs unchanged in Node and in browsers.  This is the JS
// half of the hand-written FFI boundary defined in wasm/src/ffi.rs: it
// instantiates the pure-Rust `jutsu_wasm.wasm` directly against
// `WebAssembly.Instance` (no imports -- the core needs none) and calls its
// `extern "C"` exports.  Functionally identical to a wasm-bindgen binding,
// written by hand because the build environment has no wasm-bindgen CLI and
// no network at build time (decisions D-E1 / D-E6).
//
// The backend exposes `render(source, vars, opts) -> string` and a pass-through
// `compile`, so it can be attached to an Environment via
// `env.attachBackend(await jutsuWasmBackend())`.  It runs the *same* pure-Rust
// core as the Python extension -- one engine, not a second interpreter.
//
// Node vs browser: no static node imports (so this module can be served to a
// browser as-is); node builtins are only used lazily, when detected.  A string
// argument is a file path in Node and a URL in a browser; raw wasm bytes
// (ArrayBuffer / TypedArray) work everywhere.

const isNode = typeof process !== "undefined" && !!process.versions?.node;

/**
 * Core FFI wrapper: given the raw wasm bytes, instantiate the module and return
 * the backend object ({ render, compile, _raw }).  Pure WebAssembly -- no node
 * builtins.  This is the single source of truth for the boundary logic; the
 * single-file browser bundle (scripts/build_browser_bundle.mjs) embeds this
 * exact function plus the wasm bytes.
 */
export async function instantiateBackend(bytes) {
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
 * Resolve a `source` argument to wasm bytes.
 *  - `null`/omitted: Node only -- the built module in `js/dist/` (scripts/
 *    build_wasm.sh copies it there); in a browser you must pass a URL or bytes.
 *  - string: file path in Node unless it is a URL (http/https/data/blob),
 *    which is always fetched; in a browser every string is a URL.
 *  - ArrayBuffer / TypedArray: used as-is anywhere.
 */
async function resolveBytes(source) {
  if (source == null) {
    if (!isNode)
      throw new Error(
        "loadWasmBackend(): no default module location in a browser -- " +
        "pass a URL or raw wasm bytes");
    const [fs, urlMod, pathMod] = await Promise.all([
      import("node:fs/promises"),
      import("node:url"),
      import("node:path"),
    ]);
    const here = pathMod.dirname(urlMod.fileURLToPath(import.meta.url));
    return fs.readFile(pathMod.join(here, "..", "dist", "jutsu_wasm.wasm"));
  }
  if (typeof source === "string") {
    // In Node a bare string is a file path; URL schemes are always fetched
    // (this also lets the fetch code path -- exactly what browsers run -- be
    // exercised from Node's tests).  In a browser every string is a URL.
    const isUrl = /^(https?:|data:|blob:)/i.test(source);
    if (isNode && !isUrl) {
      const fs = await import("node:fs/promises");
      return fs.readFile(source);
    }
    const res = await fetch(source);
    if (!res.ok)
      throw new Error(`loadWasmBackend(): GET ${source} -> HTTP ${res.status}`);
    return new Uint8Array(await res.arrayBuffer());
  }
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
    return source instanceof ArrayBuffer
      ? new Uint8Array(source)
      : new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
  }
  throw new TypeError(
    "loadWasmBackend(): expected a path/URL string or wasm bytes (ArrayBuffer/TypedArray)");
}

/**
 * Instantiate the WASM engine.  `source` (optional) selects where the module
 * comes from -- see `resolveBytes`.  Returns a backend object with `render`
 * and `compile`.
 */
export async function loadWasmBackend(source = null) {
  const bytes = await resolveBytes(source);
  return instantiateBackend(bytes);
}

/**
 * Convenience: load the default backend (module-level memoized promise).
 */
let _defaultPromise = null;
export function jutsuWasmBackend() {
  if (!_defaultPromise) _defaultPromise = loadWasmBackend();
  return _defaultPromise;
}
