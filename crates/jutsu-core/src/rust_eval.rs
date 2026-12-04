//! Pure-Rust tree-walking evaluator over the `Av` AST and native `RValue`
//! (no pyo3, no host runtime) -- the "Rust layer" core of Phase E.
//!
//! This is the non-pyo3 counterpart of `eval.rs`: it shares the same lexer,
//! parser and `Av` tree, but instead of reaching into CPython it evaluates
//! purely over [`values::RValue`] using the native filters/tests
//! (`rust_filters` / `rust_tests`).  That is what lets the template engine run
//! in a WASM target with no host runtime at all (decisions D-E5/D-E6).
//!
//! # Supported subset (R1: never render a wrong answer)
//! Anything outside this set raises [`RenderErr::Unsupported`] so callers can
//! decline cleanly and fall back -- the native engine never approximates.
//!
//! **Expressions** -- `Const`, `Name` (undefined name -> empty string), the
//! arithmetic operators (`+ - * / // % **`), unary `- + not`, short-circuit
//! `or`/`and`, comparisons (`== != < <= > >= in not in`), the ternary
//! `a if b else c`, `~` concatenation, list/dict literals, attribute access
//! (`.name`) and item access (`[key]`, simple slices), native filters
//! (`|filter`) and tests (`is test`).  Global function calls: `range`.
//!
//! **Statements** -- template text output with interpolation, `{% set %}`
//! (plain-name and tuple targets) and `{% if / elif / else %}`, plus
//! `{% for x in seq %} ... {% else %} ... {% endfor %}` loops over lists,
//! strings and `range` (with a per-item `if` test and an `else` branch).
//!
//! **Declined** -- every cross-template node (`extends`, `include`, `import`,
//! `from ... import`), block inheritance (`block`), `{% macro %}` / call
//! blocks, `{% with %}`, `{% autoescape %}` scoping, `{% set x | filter %}
//! ... {% endset %}` blocks, recursive loops, dotted/nested assignment
//! targets, keyword/dynamic (`*`) call arguments and arbitrary (non-global)
//! calls.  Tuple *values* (e.g. `{{ (1, 2) }}`) are declined; tuple *targets*
//! (`{% set a, b = ... %}`) are supported.

use std::collections::HashMap;

use crate::parser::{Av, RtParser};
use crate::rust_filters::{apply_filter, NativeEnv};
use crate::rust_tests::apply_test;
use crate::values::{Cmp, RValue};

/// A render failure.  `Unsupported` marks a node/feature outside the
/// supported subset (decline); `Runtime` is a genuine evaluation error; `Parse`
/// is a deterministic lex/parse failure.
pub enum RenderErr {
    Unsupported(String),
    Runtime(String),
    Parse(String),
}

impl std::fmt::Display for RenderErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderErr::Unsupported(m) => write!(f, "unsupported: {}", m),
            RenderErr::Runtime(m) => write!(f, "runtime error: {}", m),
            RenderErr::Parse(m) => write!(f, "parse error: {}", m),
        }
    }
}

impl std::fmt::Debug for RenderErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

type ERes<T> = Result<T, RenderErr>;

fn runtime(msg: impl std::fmt::Display) -> RenderErr {
    RenderErr::Runtime(msg.to_string())
}

fn unsupported(msg: impl std::fmt::Display) -> RenderErr {
    RenderErr::Unsupported(msg.to_string())
}

/// The state of one evaluation run.
struct Eval {
    env: NativeEnv,
    autoescape: bool,
    /// Scope frames, innermost last.  Lookup walks innermost -> outermost;
    /// stores write to the innermost frame (so a `{% set %}` inside a loop
    /// body is loop-local, matching jinja2).
    scopes: Vec<HashMap<String, RValue>>,
    out: String,
}

impl Eval {
    fn new(vars: &HashMap<String, RValue>, autoescape: bool) -> Self {
        let root = vars.clone();
        // Native globals are resolved by name in `call_global`; no need to put
        // them in the scope map (and doing so would leak into lookups).
        Eval {
            env: NativeEnv::new(autoescape),
            autoescape,
            scopes: vec![root],
            out: String::new(),
        }
    }

    fn lookup(&self, name: &str) -> Option<RValue> {
        for frame in self.scopes.iter().rev() {
            if let Some(v) = frame.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    fn store(&mut self, name: &str, value: RValue) {
        self.scopes.last_mut().unwrap().insert(name.to_string(), value);
    }

    // ------------------------------------------------------------- rendering

    /// Render a value the way `{{ ... }}` does: python `str()`, HTML-escaped
    /// when autoescape is on and the value is a plain string (the native
    /// engine has no Markup objects flowing through, so only strings escape).
    fn render_value(&self, v: &RValue) -> String {
        let s = v.to_str();
        if self.autoescape && matches!(v, RValue::Str(_)) {
            html_escape(&s)
        } else {
            s
        }
    }

    fn run_template(&mut self, av: &Av) -> ERes<String> {
        match av {
            Av::Node("Template", _, args) => {
                let body = match &args[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed Template node")),
                };
                self.exec_body(body)?;
                Ok(std::mem::take(&mut self.out))
            }
            _ => Err(runtime("expected a top-level Template node")),
        }
    }

    /// Execute a list of statement/region nodes, emitting into `out`.
    fn exec_body(&mut self, nodes: &[Av]) -> ERes<()> {
        for node in nodes {
            self.exec(node)?;
        }
        Ok(())
    }

    // --------------------------------------------------------- statements

    fn exec(&mut self, node: &Av) -> ERes<()> {
        let (name, args) = match node {
            Av::Node(n, _, a) => (*n, a.as_slice()),
            _ => return Err(runtime("statement position held an expression")),
        };
        match name {
            "Output" => self.exec_output(args),
            "If" => self.exec_if(args),
            "For" => self.exec_for(args),
            "Assign" => self.exec_assign(args),
            // Cross-template / structural nodes are outside the native subset.
            "Extends" | "Include" | "Import" | "FromImport" | "Block" | "Macro"
            | "CallBlock" | "FilterBlock" | "With" | "Scope" | "AssignBlock" => {
                Err(unsupported(format!(
                    "'{{% {} %}}' is not supported by the native engine",
                    name.to_lowercase()
                )))
            }
            other => Err(unsupported(format!(
                "statement '{}' is not supported by the native engine",
                other
            ))),
        }
    }

    fn exec_output(&mut self, args: &[Av]) -> ERes<()> {
        let items = match &args[0] {
            Av::List(v) => v.as_slice(),
            _ => return Err(runtime("malformed Output node")),
        };
        for item in items {
            if let Av::Node("TemplateData", _, a) = item {
                // Literal template text.
                self.out.push_str(&self.literal_text(&a[0])?);
            } else {
                let v = self.eval(item)?;
                self.out.push_str(&self.render_value(&v));
            }
        }
        Ok(())
    }

    fn literal_text(&self, av: &Av) -> ERes<String> {
        match av {
            Av::Str(s) => Ok(self.maybe_escape(s)),
            Av::Join(parts) => {
                let mut s = String::new();
                for p in parts {
                    if let Av::Str(x) = p {
                        s.push_str(x);
                    }
                }
                Ok(self.maybe_escape(&s))
            }
            _ => Err(runtime("malformed TemplateData node")),
        }
    }

    fn maybe_escape(&self, s: &str) -> String {
        if self.autoescape { html_escape(s) } else { s.to_string() }
    }

    fn exec_if(&mut self, args: &[Av]) -> ERes<()> {
        // If = [test1, List(body1), List(elifs), List(else)]
        if self.eval(&args[0])?.truthy() {
            return self.exec_body(list(&args[1]));
        }
        for elif in list(&args[2]) {
            if let Av::Node("If", _, ea) = elif {
                if self.eval(&ea[0])?.truthy() {
                    return self.exec_body(list(&ea[1]));
                }
            }
        }
        self.exec_body(list(&args[3]))
    }

    fn exec_for(&mut self, args: &[Av]) -> ERes<()> {
        // For = [target, iter, List(body), List(else), test(Av), Bool(recursive)]
        if matches!(args[5], Av::Bool(true)) {
            return Err(unsupported("recursive loops are not supported by the native engine"));
        }
        let iterable = self.eval(&args[1])?;
        let items = iterable.iter_items().map_err(runtime)?;
        let body = list(&args[2]);
        let els = list(&args[3]);

        self.scopes.push(HashMap::new()); // loop frame (popped below)
        let mut any = false;
        for item in items {
            // Bind the loop target(s) before evaluating the `if` test, since the
            // test may reference the loop variable.
            self.bind_target(&args[0], &item)?;
            let passes = if matches!(args[4], Av::NoneV) {
                true
            } else {
                self.eval(&args[4])?.truthy()
            };
            if !passes {
                continue;
            }
            any = true;
            self.exec_body(body)?;
        }
        self.scopes.pop();
        if !any {
            self.exec_body(els)?;
        }
        Ok(())
    }

    /// Bind a loop/assign target (a plain name or a tuple of names) to `value`.
    fn bind_target(&mut self, target: &Av, value: &RValue) -> ERes<()> {
        match target {
            Av::Node("Name", _, a) => {
                let n = arg_str(&a[0]).unwrap_or_default().to_string();
                self.store(&n, value.clone());
                Ok(())
            }
            Av::Node("Tuple", _, a) => {
                let names = match &a[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed tuple target")),
                };
                let vals = match value {
                    RValue::List(l) => l.clone(),
                    _ => return Err(runtime("cannot unpack a non-sequence into the loop target")),
                };
                if vals.len() != names.len() {
                    return Err(runtime(format!(
                        "cannot unpack sequence of length {} into {} targets",
                        vals.len(),
                        names.len()
                    )));
                }
                for (name_node, v) in names.iter().zip(vals.iter()) {
                    let n = target_name(name_node)?;
                    self.store(&n, v.clone());
                }
                Ok(())
            }
            other => Err(unsupported(format!(
                "loop target '{}' is not supported by the native engine",
                node_name(other)
            ))),
        }
    }

    fn exec_assign(&mut self, args: &[Av]) -> ERes<()> {
        // Assign = [target, expr]
        let value = self.eval(&args[1])?;
        self.store_target(&args[0], &value)?;
        Ok(())
    }

    /// Store `value` into an assignment target (plain name or tuple).
    fn store_target(&mut self, target: &Av, value: &RValue) -> ERes<()> {
        match target {
            Av::Node("Name", _, a) => {
                let n = arg_str(&a[0]).unwrap_or_default().to_string();
                self.store(&n, value.clone());
                Ok(())
            }
            Av::Node("Tuple", _, a) => {
                let names = match &a[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed tuple target")),
                };
                let vals = match value {
                    RValue::List(l) => l.clone(),
                    _ => return Err(runtime("cannot unpack a non-sequence with `{% set %}`")),
                };
                if vals.len() != names.len() {
                    return Err(runtime(format!(
                        "cannot unpack sequence of length {} into {} targets",
                        vals.len(),
                        names.len()
                    )));
                }
                for (name_node, v) in names.iter().zip(vals.iter()) {
                    let n = target_name(name_node)?;
                    self.store(&n, v.clone());
                }
                Ok(())
            }
            other => Err(unsupported(format!(
                "assignment to '{}' is not supported by the native engine (use a plain name or tuple)",
                node_name(other)
            ))),
        }
    }

    // -------------------------------------------------------- expressions

    fn eval(&self, av: &Av) -> ERes<RValue> {
        let (name, args) = match av {
            Av::Node(n, _, a) => (*n, a.as_slice()),
            _ => return Err(runtime("expression position held a non-node")),
        };
        match name {
            "Const" => Ok(const_value(&args[0])),
            "Name" => {
                let n = arg_str(&args[0]).unwrap_or_default().to_string();
                Ok(self.lookup(&n).unwrap_or(RValue::Undefined))
            }

            // arithmetic (int-preserving; overflow / zero-division raise)
            "Add" => self.eval(&args[0])?.add(&self.eval(&args[1])?).map_err(runtime),
            "Sub" => self.eval(&args[0])?.sub(&self.eval(&args[1])?).map_err(runtime),
            "Mul" => self.eval(&args[0])?.mul(&self.eval(&args[1])?).map_err(runtime),
            "Div" => self.eval(&args[0])?.div(&self.eval(&args[1])?).map_err(runtime),
            "FloorDiv" => self.eval(&args[0])?.floordiv(&self.eval(&args[1])?).map_err(runtime),
            "Mod" => self.eval(&args[0])?.modulo(&self.eval(&args[1])?).map_err(runtime),
            "Pow" => self.eval(&args[0])?.pow(&self.eval(&args[1])?).map_err(runtime),

            // unary
            "Neg" => self.eval(&args[0])?.neg().map_err(runtime),
            "Pos" => {
                let v = self.eval(&args[0])?;
                match v.as_num() {
                    Some(_) => Ok(v),
                    None => Err(runtime(format!(
                        "bad operand type for unary '+': '{}'",
                        type_name(&v)
                    ))),
                }
            }
            "Not" => Ok(RValue::Bool(!self.eval(&args[0])?.truthy())),

            // short-circuit boolean
            "Or" => {
                let l = self.eval(&args[0])?;
                if l.truthy() { Ok(l) } else { self.eval(&args[1]) }
            }
            "And" => {
                let l = self.eval(&args[0])?;
                if !l.truthy() { Ok(l) } else { self.eval(&args[1]) }
            }

            "Compare" => self.eval_compare(&args),
            "CondExpr" => {
                let t = self.eval(&args[0])?;
                if t.truthy() {
                    self.eval(&args[1])
                } else {
                    match &args[2] {
                        // Jinja's omitted-else yields undefined (renders ""), not None.
                        Av::NoneV => Ok(RValue::Undefined),
                        _ => self.eval(&args[2]),
                    }
                }
            }

            // `~` string concatenation (str() each operand, join)
            "Concat" => {
                let items = match &args[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed Concat node")),
                };
                let mut s = String::new();
                for it in items {
                    s.push_str(&self.eval(it)?.to_str());
                }
                Ok(RValue::Str(s))
            }

            "List" => {
                let items = match &args[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed List node")),
                };
                let mut out = Vec::new();
                for it in items {
                    out.push(self.eval(it)?);
                }
                Ok(RValue::List(out))
            }

            "Dict" => {
                let pairs = match &args[0] {
                    Av::List(v) => v.as_slice(),
                    _ => return Err(runtime("malformed Dict node")),
                };
                let mut out = Vec::new();
                for p in pairs {
                    // Pair = [key, value]
                    if !matches!(p, Av::Node("Pair", _, _)) {
                        return Err(runtime("malformed dict pair"));
                    }
                    let (_, pa) = parts(p);
                    out.push((self.eval(&pa[0])?, self.eval(&pa[1])?));
                }
                Ok(RValue::Dict(out))
            }

            "Getattr" => {
                let obj = self.eval(&args[0])?;
                let n = arg_str(&args[1]).unwrap_or_default().to_string();
                Ok(obj.getattr(&n).unwrap_or(RValue::Undefined))
            }

            "Getitem" => {
                let obj = self.eval(&args[0])?;
                if matches!(args[1], Av::Node("Slice", _, _)) {
                    return self.slice_get(&obj, &args[1]);
                }
                let key = self.eval(&args[1])?;
                Ok(obj.getitem(&key).unwrap_or(RValue::Undefined))
            }

            "Filter" => self.eval_filter(&args),
            "Test" => self.eval_test(&args),
            "Call" => self.eval_call(&args),

            // Declined (R1): tuple *values* have no native rendering form.
            "Tuple" => Err(unsupported(
                "tuple values are not supported by the native engine (use a list)",
            )),

            other => Err(unsupported(format!(
                "expression node '{}' is not supported by the native engine",
                other
            ))),
        }
    }

    /// `a op b [op c ...]` -- python chained comparison (each operand feeds the
    /// next).  Strict ordering on incomparable types raises, matching CPython.
    fn eval_compare(&self, args: &[Av]) -> ERes<RValue> {
        let mut cur = self.eval(&args[0])?;
        let ops = match &args[1] {
            Av::List(v) => v.as_slice(),
            _ => return Err(runtime("malformed Compare node")),
        };
        for op in ops {
            // Operand = [Str(opname), rhs]
            let (on, oa) = parts(op);
            if on != "Operand" {
                return Err(runtime("malformed compare operand"));
            }
            let opname = arg_str(&oa[0]).unwrap_or_default().to_string();
            let rhs = self.eval(&oa[1])?;
            if !self.cmp_op(&opname, &cur, &rhs)? {
                return Ok(RValue::Bool(false));
            }
            cur = rhs;
        }
        Ok(RValue::Bool(true))
    }

    fn cmp_op(&self, op: &str, a: &RValue, b: &RValue) -> ERes<bool> {
        match op {
            "eq" => Ok(a.eq(b)),
            "ne" => Ok(!a.eq(b)),
            "lt" | "lteq" | "gt" | "gteq" => {
                let c = a.compare(b);
                if c == Cmp::Unordered {
                    return Err(runtime(format!(
                        "'{}' not supported between instances of '{}' and '{}'",
                        op_symbol(op),
                        type_name(a),
                        type_name(b)
                    )));
                }
                Ok(match (op, c) {
                    ("lt", Cmp::Less) => true,
                    ("lteq", Cmp::Less | Cmp::Equal) => true,
                    ("gt", Cmp::Greater) => true,
                    ("gteq", Cmp::Greater | Cmp::Equal) => true,
                    _ => false,
                })
            }
            "in" => Ok(contains(b, a)),
            "notin" => Ok(!contains(b, a)),
            other => Err(unsupported(format!("compare op '{}' is not supported", other))),
        }
    }

    /// `x[start:stop:step]` for lists and strings (python semantics; step 1 or -1).
    fn slice_get(&self, obj: &RValue, slice: &Av) -> ERes<RValue> {
        let a = match slice {
            Av::Node("Slice", _, a) => a.as_slice(),
            _ => return Err(runtime("malformed Slice node")),
        };
        let s = self.slice_bound(&a[0])?;
        let e = self.slice_bound(&a[1])?;
        let st = self.slice_bound(&a[2])?;
        let step = st.unwrap_or(1);
        if step != 1 && step != -1 {
            return Err(unsupported(format!(
                "slice step {} is not supported by the native engine (use 1 or -1)",
                step
            )));
        }
        match obj {
            RValue::List(items) => Ok(RValue::List(py_slice_list(items, s, e, step))),
            RValue::Str(s_) => Ok(RValue::Str(py_slice_str(s_, s, e, step))),
            _ => Err(runtime(format!("object of type '{}' is not subscriptable with a slice", type_name(obj)))),
        }
    }

    /// Evaluate a slice bound expression: `None` (absent) or an integer.
    fn slice_bound(&self, av: &Av) -> ERes<Option<i128>> {
        match av {
            Av::NoneV => Ok(None),
            _ => {
                let v = self.eval(av)?;
                match v {
                    RValue::Int(i) => Ok(Some(i)),
                    other => Err(runtime(format!("slice bound must be an integer, got '{}'", type_name(&other)))),
                }
            }
        }
    }

    fn eval_filter(&self, args: &[Av]) -> ERes<RValue> {
        // Filter = [node|NoneV, Str(name), List(args), List(kwargs), dyn_args|NoneV, dyn_kwargs|NoneV]
        let inner = if matches!(args[0], Av::NoneV) {
            RValue::Undefined
        } else {
            self.eval(&args[0])?
        };
        let fname = arg_str(&args[1]).unwrap_or_default().to_string();
        let fargs = match &args[2] {
            Av::List(v) => v.as_slice(),
            _ => &[],
        };
        if !list_empty(&args[3]) || !matches!(args[4], Av::NoneV) || !matches!(args[5], Av::NoneV) {
            return Err(unsupported(format!("filter '{}' with keyword/* arguments is not supported", fname)));
        }
        let mut rargs = Vec::new();
        for a in fargs {
            rargs.push(self.eval(a)?);
        }
        apply_filter(&self.env, &fname, inner, rargs).map_err(runtime)
    }

    fn eval_test(&self, args: &[Av]) -> ERes<RValue> {
        // Test = [node, Str(name), List(args), List(kwargs), dyn_args|NoneV, dyn_kwargs|NoneV]
        let inner = self.eval(&args[0])?;
        let tname = arg_str(&args[1]).unwrap_or_default().to_string();
        if !list_empty(&args[3]) || !matches!(args[4], Av::NoneV) || !matches!(args[5], Av::NoneV) {
            return Err(unsupported(format!("test '{}' with keyword/* arguments is not supported", tname)));
        }
        let mut rargs = Vec::new();
        for a in list(&args[2]) {
            rargs.push(self.eval(a)?);
        }
        apply_test(&self.env, &tname, inner, rargs)
            .map(RValue::Bool)
            .map_err(runtime)
    }

    fn eval_call(&self, args: &[Av]) -> ERes<RValue> {
        // Call = [node, List(args), List(kwargs), dyn_args|NoneV, dyn_kwargs|NoneV]
        if !list_empty(&args[2]) || !matches!(args[3], Av::NoneV) || !matches!(args[4], Av::NoneV) {
            return Err(unsupported("calls with keyword/* arguments are not supported by the native engine"));
        }
        match &args[0] {
            Av::Node("Name", _, n) => {
                let name = arg_str(&n[0]).unwrap_or_default().to_string();
                // A user variable that is itself a value has no native
                // callable form; only the small set of native globals works.
                if self.lookup(&name).is_some() {
                    return Err(unsupported(format!("calling '{}' (a template variable) is not supported", name)));
                }
                let arg_av = match &args[1] {
                    Av::List(v) => v.as_slice(),
                    _ => &[],
                };
                let mut a: Vec<RValue> = Vec::new();
                for x in arg_av {
                    a.push(self.eval(x)?);
                }
                self.call_global(&name, &a)
            }
            _ => Err(unsupported("calling methods or non-global expressions is not supported by the native engine")),
        }
    }

    /// Resolve a native global function by name (the only callables in this
    /// subset).  Currently: `range`.
    fn call_global(&self, name: &str, args: &[RValue]) -> ERes<RValue> {
        match name {
            "range" => self.range(args),
            other => Err(unsupported(format!("'{}' is not a supported native global function", other))),
        }
    }

    fn range(&self, args: &[RValue]) -> ERes<RValue> {
        let as_int = |v: &RValue| match v {
            RValue::Int(i) => Ok(*i),
            _ => Err(runtime(format!("range() argument must be an integer, got '{}'", type_name(v)))),
        };
        let (start, stop, step) = match args.len() {
            1 => (0, as_int(&args[0])?, 1),
            2 => (as_int(&args[0])?, as_int(&args[1])?, 1),
            3 => {
                let s = as_int(&args[2])?;
                if s == 0 {
                    return Err(runtime("range step cannot be zero"));
                }
                (as_int(&args[0])?, as_int(&args[1])?, s)
            }
            _ => return Err(runtime(format!("range() takes 1 to 3 arguments, not {}", args.len()))),
        };
        let mut out = Vec::new();
        if step > 0 {
            let mut i = start;
            while i < stop {
                out.push(RValue::Int(i));
                i += step;
            }
        } else {
            let mut i = start;
            while i > stop {
                out.push(RValue::Int(i));
                i += step;
            }
        }
        Ok(RValue::List(out))
    }
}

// ================================================================ helpers

/// `Av::Node` -> (name, args).  Panics only on programmer error (a node that is
/// structurally guaranteed to be a Node was not one).
fn parts(av: &Av) -> (&'static str, &[Av]) {
    match av {
        Av::Node(n, _, a) => (*n, a.as_slice()),
        _ => panic!("expected an Av::Node"),
    }
}

fn arg_str(av: &Av) -> Option<&str> {
    match av {
        Av::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

/// A node's class name, or a generic label for non-nodes (error messages).
fn node_name(av: &Av) -> String {
    match av {
        Av::Node(n, _, _) => (*n).to_string(),
        _ => "expression".to_string(),
    }
}

/// Extract a plain-name from an assignment/loop target element.
fn target_name(node: &Av) -> ERes<String> {
    match node {
        Av::Node("Name", _, a) => Ok(arg_str(&a[0]).unwrap_or_default().to_string()),
        other => Err(unsupported(format!("tuple target element '{}' is not supported", node_name(other)))),
    }
}

/// The `Av::List` payload of a node argument (empty when it is not a list).
fn list(av: &Av) -> &[Av] {
    match av {
        Av::List(v) => v.as_slice(),
        _ => &[],
    }
}

fn list_empty(av: &Av) -> bool {
    matches!(av, Av::List(v) if v.is_empty()) || !matches!(av, Av::List(_))
}

/// A `Const`/value-bearing node argument as an `RValue`.
fn const_value(v: &Av) -> RValue {
    match v {
        Av::Str(s) => RValue::Str(s.clone()),
        Av::Bool(b) => RValue::Bool(*b),
        Av::NoneV => RValue::None,
        Av::Val(r) => r.clone(),
        Av::Join(parts) => {
            let mut s = String::new();
            for p in parts {
                if let Av::Str(x) = p {
                    s.push_str(x);
                }
            }
            RValue::Str(s)
        }
        _ => RValue::None,
    }
}

/// Python `in` membership for the supported container shapes.
fn contains(seq: &RValue, item: &RValue) -> bool {
    match seq {
        RValue::List(items) => items.iter().any(|x| x.eq(item)),
        RValue::Str(s) => match item {
            RValue::Str(sub) => s.contains(sub.as_str()),
            _ => false,
        },
        RValue::Dict(d) => d.iter().any(|(k, _)| k.eq(item)),
        _ => false,
    }
}

/// Python slice index resolution for step 1 / -1 over a sequence of `len`.
/// Returns the concrete inclusive start and exclusive stop indices after
/// negative-index wrap and clamping (python's clamped-slice semantics).
fn resolve_bounds(len: i128, start: Option<i128>, stop: Option<i128>, step: i128) -> (i128, i128) {
    let neg = |v: Option<i128>| v.map(|x| if x < 0 { x + len } else { x });
    // Forward slice: start defaults to 0, stop to len; both clamped to [0, len].
    // Backward slice (step -1): start defaults to len-1, stop to -1; clamped so
    // the walk stays in [-1, len-1] and `i >= 0` guards the actual indexing.
    let s = neg(start).unwrap_or(if step > 0 { 0 } else { len - 1 });
    let e = neg(stop).unwrap_or(if step > 0 { len } else { -1 });
    if step > 0 {
        (s.clamp(0, len), e.clamp(0, len))
    } else {
        (s.clamp(-1, len - 1), e.clamp(-1, len - 1))
    }
}

fn py_slice_list(items: &[RValue], start: Option<i128>, stop: Option<i128>, step: i128) -> Vec<RValue> {
    let (s, e) = resolve_bounds(items.len() as i128, start, stop, step);
    let mut out = Vec::new();
    if step > 0 {
        let mut i = s;
        while i < e { if (i as usize) < items.len() { out.push(items[i as usize].clone()); } i += step; }
    } else {
        let mut i = s;
        while i > e { if i >= 0 && (i as usize) < items.len() { out.push(items[i as usize].clone()); } i += step; }
    }
    out
}

fn py_slice_str(s: &str, start: Option<i128>, stop: Option<i128>, step: i128) -> String {
    let chars: Vec<char> = s.chars().collect();
    let (s_, e) = resolve_bounds(chars.len() as i128, start, stop, step);
    let mut out = String::new();
    if step > 0 {
        let mut i = s_;
        while i < e { if (i as usize) < chars.len() { out.push(chars[i as usize]); } i += step; }
    } else {
        let mut i = s_;
        while i > e { if i >= 0 && (i as usize) < chars.len() { out.push(chars[i as usize]); } i += step; }
    }
    out
}

/// Python `str` type name for error messages (native category).
fn type_name(v: &RValue) -> &'static str {
    match v {
        RValue::None => "NoneType",
        RValue::Undefined => "undefined",
        RValue::Bool(_) => "bool",
        RValue::Int(_) | RValue::IntBig(_) => "int",
        RValue::Float(_) => "float",
        RValue::Str(_) => "str",
        RValue::List(_) => "list",
        RValue::Dict(_) => "dict",
    }
}

/// Python operator symbol for a compare op name (error messages).
fn op_symbol(op: &str) -> &'static str {
    match op {
        "eq" => "==",
        "ne" => "!=",
        "lt" => "<",
        "lteq" => "<=",
        "gt" => ">",
        "gteq" => ">=",
        _ => "?",
    }
}

/// markupsafe-style HTML escaping (shared with the native filters).
pub(crate) fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Top-level entry: tokenize -> parse -> evaluate a template to text.
pub fn render(source: &str, vars: &HashMap<String, RValue>, autoescape: bool) -> Result<String, RenderErr> {
    let toks = crate::lexer::tokenize(&crate::lexer::Config::default(), source, None)
        .map_err(|e| RenderErr::Parse(e.to_string()))?;
    let ptoks = crate::wrap::wrap_tokens(&toks);
    let mut parser = RtParser::new(ptoks, None);
    let av = parser.parse().map_err(|e| RenderErr::Parse(e.message.clone()))?;
    Eval::new(vars, autoescape).run_template(&av)
}

/// Convenience: render with an empty variable set.
pub fn render_str(source: &str) -> Result<String, RenderErr> {
    render(source, &HashMap::new(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a vars map from (name, RValue) pairs.
    fn v(pairs: &[(&str, RValue)]) -> HashMap<String, RValue> {
        pairs.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect()
    }
    fn s(x: &str) -> RValue { RValue::Str(x.to_string()) }
    fn i(x: i128) -> RValue { RValue::Int(x) }

    fn r(src: &str, vars: &[(&str, RValue)]) -> Result<String, RenderErr> {
        render(src, &v(vars), false)
    }

    // ------------------------------------------------------------- text / interp

    #[test]
    fn plain_text() {
        assert_eq!(r("hello", &[]).unwrap(), "hello");
        assert_eq!(r("a\nb", &[]).unwrap(), "a\nb");
    }

    #[test]
    fn interpolation() {
        assert_eq!(r("{{ name }}!", &[("name", s("world"))]).unwrap(), "world!");
        // undefined renders as the empty string (default Undefined semantics)
        assert_eq!(r("[{{ missing }}]", &[]).unwrap(), "[]");
    }

    // ------------------------------------------------------------- arithmetic

    #[test]
    fn arithmetic_int_preserving() {
        assert_eq!(r("{{ 1 + 2 }}", &[]).unwrap(), "3");
        assert_eq!(r("{{ 7 / 2 }}", &[]).unwrap(), "3.5"); // true div -> float
        assert_eq!(r("{{ 7 // 2 }}", &[]).unwrap(), "3");
        assert_eq!(r("{{ -7 // 2 }}", &[]).unwrap(), "-4"); // floor toward -inf
        assert_eq!(r("{{ 7 % 3 }}", &[]).unwrap(), "1");
        assert_eq!(r("{{ -7 % 3 }}", &[]).unwrap(), "2"); // python sign rule
        assert_eq!(r("{{ 2 ** 10 }}", &[]).unwrap(), "1024");
        assert_eq!(r("{{ x * 3 + 1 }}", &[("x", i(4))]).unwrap(), "13");
    }

    #[test]
    fn concat_tilde() {
        assert_eq!(r("{{ 'a' ~ 'b' }}", &[]).unwrap(), "ab");
        assert_eq!(r("{{ 1 ~ '-' ~ 2 }}", &[]).unwrap(), "1-2");
    }

    // ------------------------------------------------------------- comparisons / bools

    #[test]
    fn comparisons() {
        assert_eq!(r("{{ 'yes' if 5 > 3 else 'no' }}", &[]).unwrap(), "yes");
        assert_eq!(r("{{ 'yes' if 3 > 5 else 'no' }}", &[]).unwrap(), "no");
        assert_eq!(r("{{ 1 == 1 and 2 < 3 }}", &[]).unwrap(), "True");
        assert_eq!(r("{{ not false }}", &[]).unwrap(), "True");
        // chained comparison
        assert_eq!(r("{{ 'ok' if 1 < 2 < 3 else 'no' }}", &[]).unwrap(), "ok");
    }

    #[test]
    fn in_membership() {
        let items = RValue::List(vec![i(1), i(2), i(3)]);
        assert_eq!(r("{{ 2 in x }}", &[("x", items)]).unwrap(), "True");
        assert_eq!(r("{{ 9 in x }}", &[("x", RValue::List(vec![i(1)]))]).unwrap(), "False");
        // substring membership
        assert_eq!(r("{{ 'a' in 'banana' }}", &[]).unwrap(), "True");
    }

    #[test]
    fn ternary() {
        assert_eq!(r("{{ big if n > 5 else small }}", &[("n", i(9)), ("big", s("B")), ("small", s("s"))]).unwrap(), "B");
        // no-else form yields None -> empty
        assert_eq!(r("{{ x if false }}", &[]).unwrap(), "");
    }

    // ------------------------------------------------------------- filters / tests

    #[test]
    fn filters() {
        assert_eq!(r("{{ 'hi' | upper }}", &[]).unwrap(), "HI");
        assert_eq!(r("{{ [1,2,3] | join(',') }}", &[]).unwrap(), "1,2,3");
        assert_eq!(r("{{ [3,1,2] | sort | join('-') }}", &[]).unwrap(), "1-2-3");
        assert_eq!(r("{{ '42' | int + 1 }}", &[]).unwrap(), "43");
        // default on undefined
        assert_eq!(r("{{ missing | default('z') }}", &[]).unwrap(), "z");
    }

    #[test]
    fn tests() {
        assert_eq!(r("{{ 'yes' if x is defined else 'no' }}", &[("x", i(1))]).unwrap(), "yes");
        assert_eq!(r("{{ 'yes' if x is undefined else 'no' }}", &[]).unwrap(), "yes");
        assert_eq!(r("{{ 3 is odd }}", &[]).unwrap(), "True");
        assert_eq!(r("{{ 4 is even }}", &[]).unwrap(), "True");
    }

    // ------------------------------------------------------------- set / if / for

    #[test]
    fn set_and_use() {
        assert_eq!(r("{% set y = 2 * 3 %}{{ y }}", &[]).unwrap(), "6");
        assert_eq!(r("{% set a, b = [1, 2] %}{{ a }}-{{ b }}", &[]).unwrap(), "1-2");
    }

    #[test]
    fn if_elif_else() {
        let tpl = "{% if n > 5 %}big{% elif n > 2 %}mid{% else %}small{% endif %}";
        assert_eq!(r(tpl, &[("n", i(9))]).unwrap(), "big");
        assert_eq!(r(tpl, &[("n", i(3))]).unwrap(), "mid");
        assert_eq!(r(tpl, &[("n", i(1))]).unwrap(), "small");
    }

    #[test]
    fn for_loop() {
        let items = RValue::List(vec![s("a"), s("b"), s("c")]);
        assert_eq!(r("{% for x in xs %}{{ x }}{% endfor %}", &[("xs", items)]).unwrap(), "abc");
    }

    #[test]
    fn for_loop_else() {
        // else branch runs when the iterable is empty
        assert_eq!(r("{% for x in xs %}{{ x }}{% else %}none{% endfor %}", &[("xs", RValue::List(vec![]))]).unwrap(), "none");
        let items = RValue::List(vec![i(1), i(2)]);
        assert_eq!(r("{% for x in xs %}{{ x }}{% else %}none{% endfor %}", &[("xs", items)]).unwrap(), "12");
    }

    #[test]
    fn for_loop_with_if() {
        let items = RValue::List(vec![i(1), i(2), i(3), i(4)]);
        assert_eq!(r("{% for x in xs if x > 2 %}{{ x }}{% endfor %}", &[("xs", items)]).unwrap(), "34");
    }

    #[test]
    fn range_global() {
        assert_eq!(r("{% for i in range(3) %}{{ i }}{% endfor %}", &[]).unwrap(), "012");
        assert_eq!(r("{% for i in range(2, 5) %}{{ i }}{% endfor %}", &[]).unwrap(), "234");
    }

    // ------------------------------------------------------------- lookups / literals

    #[test]
    fn list_and_dict_literals() {
        assert_eq!(r("{{ [1, 2, 3] | join(', ') }}", &[]).unwrap(), "1, 2, 3");
        // dict literal with string keys + getattr / getitem access
        assert_eq!(r("{{ {'a': 1}.a }}", &[]).unwrap(), "1");
        assert_eq!(r("{{ {'a': 7}['a'] }}", &[]).unwrap(), "7");
    }

    #[test]
    fn getitem_and_getattr() {
        let items = RValue::List(vec![s("x"), s("y")]);
        assert_eq!(r("{{ xs[0] }}", &[("xs", items)]).unwrap(), "x");
        // negative subscript wraps
        assert_eq!(r("{{ xs[-1] }}", &[("xs", RValue::List(vec![s("a"), s("b")]))]).unwrap(), "b");
    }

    #[test]
    fn slices() {
        let items = RValue::List(vec![i(0), i(1), i(2), i(3), i(4)]);
        assert_eq!(r("{{ xs[1:3] | join('-') }}", &[("xs", items)]).unwrap(), "1-2");
        assert_eq!(r("{{ 'hello'[1:3] }}", &[]).unwrap(), "el");
    }

    // ------------------------------------------------------------- autoescape

    #[test]
    fn autoescape_escapes_interpolation() {
        let toks = crate::lexer::tokenize(&crate::lexer::Config::default(), "{{ x }}", None).unwrap();
        let ptoks = crate::wrap::wrap_tokens(&toks);
        let av = RtParser::new(ptoks, None).parse().unwrap();
        let mut ev = Eval::new(&v(&[("x", s("<a>"))]), true);
        assert_eq!(ev.run_template(&av).unwrap(), "&lt;a&gt;");
    }

    // ------------------------------------------------------------- decline contract (R1)

    #[test]
    fn declines_cross_template_nodes() {
        for src in [
            "{% extends 'base.html' %}",
            "{% include 'other.html' %}",
            "{% import 'mod.html' as m %}",
            "{% from 'mod.html' import f %}",
            "{% block title %}{% endblock %}",
        ] {
            match render(src, &HashMap::new(), false) {
                Err(RenderErr::Unsupported(_)) => {}
                other => panic!("expected Unsupported for {:?}, got {:?}", src, other),
            }
        }
    }

    #[test]
    fn declines_macro_and_with() {
        assert!(matches!(
            render("{% macro f(x) %}{{ x }}{% endmacro %}{{ f(1) }}", &HashMap::new(), false),
            Err(RenderErr::Unsupported(_))
        ));
        assert!(matches!(
            render("{% with a = 1 %}{{ a }}{% endwith %}", &HashMap::new(), false),
            Err(RenderErr::Unsupported(_))
        ));
    }

    #[test]
    fn declines_tuple_values_and_dynamic_calls() {
        assert!(matches!(
            render("{{ (1, 2) }}", &HashMap::new(), false),
            Err(RenderErr::Unsupported(_))
        ));
        // calling a template variable is not supported
        assert!(matches!(
            render("{{ f(1) }}", &v(&[("f", i(0))]), false),
            Err(RenderErr::Unsupported(_))
        ));
    }

    #[test]
    fn declines_keyword_call_args() {
        assert!(matches!(
            render("{{ range(start=2, stop=5) }}", &HashMap::new(), false),
            Err(RenderErr::Unsupported(_))
        ));
    }
}
