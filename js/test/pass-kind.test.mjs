// Pass-kind rule suites (Phase E): pin how Environment.callFilter / callTest
// inject the first argument for each `pass` mode, mirroring Python's
// @pass_environment / @pass_eval_context / @pass_context decorators and the
// "without context" refusal. The registry entries carry `pass` metadata
// (filters.mjs / tests.mjs); this suite drives _callCommon directly through a
// registered spy so each injection path is asserted in isolation.

import test from "node:test";
import assert from "node:assert/strict";
import * as V from "../src/index.mjs";

const env = new V.Environment();

function expectRaises(fn, message) {
  return assert.throws(fn, (e) => {
    if (!(e instanceof V.TemplateError)) throw new Error("wrong error type");
    if (message !== undefined && e.message !== message) {
      throw new Error(`got '${e.message}' want '${message}'`);
    }
    return true;
  });
}

// ------------------------------------------------------------------ filters

test("pass '' injects nothing: fn(value, ...args)", () => {
  let seen;
  env.registerFilter("spy", (value, a) => { seen = [value, a]; return value; }, "");
  const out = env.callFilter("spy", "v", ["a1"]);
  assert.deepEqual(seen, ["v", "a1"]);
  assert.equal(out, "v");
});

test("pass 'env' injects the Environment as the first arg", () => {
  let seen;
  env.registerFilter("spyEnv", (e, value) => { seen = e; return value; }, "env");
  const out = env.callFilter("spyEnv", "v");
  assert.equal(seen, env, "first arg is the Environment instance");
  assert.equal(out, "v");
});

test("pass 'evalCtx' injects {autoescape, environment}", () => {
  const aeEnv = new V.Environment({ autoescape: true });
  let seen;
  aeEnv.registerFilter("spyCtx", (ctx, value) => { seen = ctx; return value; }, "evalCtx");
  aeEnv.callFilter("spyCtx", "v");
  assert.equal(seen.environment, aeEnv);
  assert.equal(typeof seen.autoescape, "boolean");
  assert.equal(seen.autoescape, true, "reflects the environment's autoescape");
});

test("pass 'ctx' injects the caller context; refuses without one", () => {
  let seen;
  env.registerFilter("spyC", (context, value) => { seen = context; return value; }, "ctx");
  const ctxObj = { environment: env };
  assert.equal(env.callFilter("spyC", "v", [], ctxObj), "v");
  assert.equal(seen, ctxObj, "first arg is the passed context");
  // without a context it must refuse (never silently pass undefined)
  expectRaises(() => env.callFilter("spyC", "v"),
    "Attempted to invoke a context filter without context.");
});

// -------------------------------------------------------------------- tests

test("test pass 'env' injects the Environment", () => {
  let seen;
  env.registerTest("spyEnvT", (e, value) => { seen = e; return true; }, "env");
  assert.equal(env.callTest("spyEnvT", 1), true);
  assert.equal(seen, env);
});

test("test pass 'ctx' refuses without a context", () => {
  env.registerTest("spyCT", (context, value) => true, "ctx");
  expectRaises(() => env.callTest("spyCT", 1),
    "Attempted to invoke a context test without context.");
});

// ------------------------------------------------- registry integrity by pass kind

test("every registered filter/test declares a valid pass mode", () => {
  // `pass` is optional and defaults to "" (no injection) -- the registry
  // convention mirrors python's @pass_* decorators being absent by default.
  const ok = ["", "env", "evalCtx", "ctx"];
  for (const [name, entry] of Object.entries(V.FILTERS)) {
    assert.ok(ok.includes(entry.pass ?? ""), `filter ${name} has invalid pass '${entry.pass}'`);
  }
  for (const [name, entry] of Object.entries(V.TESTS)) {
    assert.ok(ok.includes(entry.pass ?? ""), `test ${name} has invalid pass '${entry.pass}'`);
  }
});

test("builtin pass modes are wired as documented", () => {
  // env-passed
  assert.equal(V.FILTERS.sort.pass, "env");
  assert.equal(V.FILTERS.first.pass, "env");
  // evalCtx-passed (autoescape-sensitive)
  assert.equal(V.FILTERS.join.pass, "evalCtx");
  assert.equal(V.FILTERS.replace.pass, "evalCtx");
  // context-passed
  assert.equal(V.FILTERS.map.pass, "ctx");
  assert.equal(V.FILTERS.select.pass, "ctx");
  assert.equal(V.TESTS.filter.pass, "env");
  assert.equal(V.TESTS.test.pass, "env");
});