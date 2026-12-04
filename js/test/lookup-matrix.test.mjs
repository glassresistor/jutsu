// Lookup-matrix rule suites (Phase E): pin Environment.getitem / getattr's
// probe order and per-type behavior, mirroring python's `obj[argument]` then
// `getattr(obj, name)` fallback.  These are the named JS rules that replace
// CPython's item/attribute lookup; every cell of the matrix is asserted so a
// future change cannot silently leak built-in properties (array.length,
// map.size) or Object.prototype members (constructor) into templates.

import test from "node:test";
import assert from "node:assert/strict";
import * as V from "../src/index.mjs";

const env = new V.Environment();
const isUndef = (v) => v instanceof V.Undefined;

// ------------------------------------------------------------------ getitem

test("getitem: array indexing", () => {
  const a = [10, 20, 30];
  assert.equal(env.getitem(a, 1), 20);
  assert.equal(env.getitem(a, -1), 30, "negative subscript wraps");
  assert.ok(isUndef(env.getitem(a, 5)), "out of bounds -> undefined");
  assert.ok(isUndef(env.getitem(a, "0")), "string index is not an integer (gi-list-str)");
});

test("getitem: map / plain object keys", () => {
  const m = new Map([["k", 9]]);
  assert.equal(env.getitem(m, "k"), 9);
  assert.ok(isUndef(env.getitem(m, "nope")), "missing key -> undefined");
  assert.equal(env.getitem({ a: 1 }, "a"), 1);
  assert.ok(isUndef(env.getitem({ a: 1 }, "b")));
});

test("getitem: set / null / primitives are never item-accessible", () => {
  assert.ok(isUndef(env.getitem(new Set([1]), 1)), "Set has no getitem");
  assert.ok(isUndef(env.getitem(null, 0)));
  assert.ok(isUndef(env.getitem(undefined, 0)));
});

test("getitem: Undefined value raises (base class)", () => {
  const u = new V.Undefined(null, V.missing, "x");
  assert.throws(() => env.getitem(u, 0), V.UndefinedError);
});

// ------------------------------------------------------------------ getattr

test("getattr: plain object own properties", () => {
  assert.equal(env.getattr({ a: 1 }, "a"), 1);
  assert.ok(isUndef(env.getattr({ a: 1 }, "b")));
  // a plain-object property literally named 'length' is NOT reserved (python dict)
  assert.equal(env.getattr({ length: 5 }, "length"), 5);
});

test("getattr: built-ins expose no attributes (no .length/.size leak)", () => {
  assert.ok(isUndef(env.getattr([1, 2], "length")), "array.length must not leak");
  assert.ok(isUndef(env.getattr(new Map(), "size")), "map.size must not leak");
  assert.ok(isUndef(env.getattr("abc", "length")), "string.length must not leak");
  assert.ok(isUndef(env.getattr(42, "toString")));
});

test("getattr: array custom own property resolves, positional index does not", () => {
  const a = [1, 2];
  a.custom = 7;
  assert.equal(env.getattr(a, "custom"), 7, "explicitly assigned prop resolves");
  assert.ok(isUndef(env.getattr(a, "0")), "positional index is not an attribute");
});

test("getattr: class instance walks own then prototype chain", () => {
  class A { base() { return "A"; } }
  class B extends A { constructor() { super(); this.own = 1; } hi() { return "B"; } }
  const inst = new B();
  assert.equal(env.getattr(inst, "own"), 1, "own property");
  assert.equal(typeof env.getattr(inst, "hi"), "function", "prototype method");
  assert.equal(typeof env.getattr(inst, "base"), "function", "inherited (superclass) method");
});

test("getattr: Object.prototype members are reserved and never resolve", () => {
  class Thing {}
  const inst = new Thing();
  for (const name of ["constructor", "toString", "valueOf", "hasOwnProperty",
    "__proto__", "prototype"])
    assert.ok(isUndef(env.getattr(inst, name)), `${name} must be reserved`);
});

test("getattr: a user method named 'size'/'length' resolves (not reserved on instances)", () => {
  class Widget { size() { return 3; } }
  assert.equal(typeof env.getattr(new Widget(), "size"), "function");
});

test("getattr: Undefined value raises (base class)", () => {
  const u = new V.Undefined(null, V.missing, "x");
  assert.throws(() => env.getattr(u, "a"), V.UndefinedError);
});

// ------------------------------------------------- fallback order (python rule)

test("getattr falls back to item lookup for string names", () => {
  // getattr first tries attribute; on a plain object both probes agree, but the
  // contract is attr-then-item. A Map key reached via getattr uses item probe.
  const m = new Map([["k", 42]]);
  assert.equal(env.getattr(m, "k"), 42, "attribute miss falls back to item[ 'k' ]");
});