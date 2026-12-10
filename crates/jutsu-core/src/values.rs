//! Native value representation (`RValue`) for the non-pyo3 (WASM) build of
//! jutsu-core.
//!
//! This is the pure-Rust analogue of the JS value bridge (`js/src/values.mjs`):
//! every semantic that the python-backed evaluator gets from CPython
//! (truthiness, `str()`, comparison, item/attribute lookup, arithmetic) is an
//! explicit rule here so the same template engine can run with no host runtime.
//! The pyo3 path converts to/from this type at its single boundary
//! (`RValue::from_py` / `RValue::to_py`) so the python wheel stays byte-exact
//! while the WASM target needs no CPython at all (decisions D-E5/D-E7).
//!
//! Integer width: `Int(i128)` covers the native path; `IntBig(String)` carries
//! arbitrary-precision integers only on the pyo3 round-trip so python values
//! beyond i128 survive unchanged.

use std::cmp::Ordering;

/// A value flowing through the pure-Rust evaluator. Mirrors the JS bridge's
/// type mapping (values.mjs) and python object categories.
///
/// `PartialEq` is derived for test assertions; note float equality is bitwise
/// (NaN != NaN), so engine logic uses `compare`/`eq` rather than `==`.
#[derive(Clone, Debug, PartialEq)]
pub enum RValue {
    Str(String),
    Bool(bool),
    None,
    /// An undefined name (default `Undefined` semantics: renders as the empty
    /// string, falsy, and errors on arithmetic/comparison).
    Undefined,
    Int(i128),
    /// Arbitrary-precision integer stored as a decimal string. Populated only
    /// by `from_py` (pyo3 path) for values outside the i128 range; the native
    /// evaluator treats it as a number but scopes arithmetic to i128.
    IntBig(String),
    Float(f64),
    List(Vec<RValue>),
    /// Ordered key/value pairs, like a python dict (insertion order kept). Keys
    /// are usually `Str`.
    Dict(Vec<(RValue, RValue)>),
}

impl RValue {
    /// Parse a numeric literal string by its lexer token type (the wrap step on
    /// the non-pyo3 path). Integer overflow is preserved as `IntBig`.
    pub fn from_str_num(s: &str, ttype: &str) -> RValue {
        if ttype == "float" {
            RValue::Float(s.parse().unwrap_or(0.0))
        } else {
            match s.parse::<i128>() {
                Ok(i) => RValue::Int(i),
                Err(_) => RValue::IntBig(s.to_string()),
            }
        }
    }

    // ------------------------------------------------------------------ truthy

    /// Python `bool(value)` rules. Floats: NaN is falsy (CPython), -inf truthy.
    pub fn truthy(&self) -> bool {
        match self {
            RValue::None => false,
            RValue::Undefined => false,
            RValue::Bool(b) => *b,
            RValue::Int(i) => *i != 0,
            RValue::IntBig(s) => !is_decimal_zero(s),
            RValue::Float(f) => !f.is_nan() && *f != 0.0,
            RValue::Str(s) => !s.is_empty(),
            RValue::List(v) => !v.is_empty(),
            RValue::Dict(d) => !d.is_empty(),
        }
    }

    /// Is this value an undefined name?
    pub fn is_undefined(&self) -> bool {
        matches!(self, RValue::Undefined)
    }

    /// Materialise the sequence items for iteration filters (`first`, `last`,
    /// `reverse`, `list`, `sort`, `join`, `select`...).  A list yields its
    /// elements; a string yields single-character strings (python `list(str)`);
    /// undefined iterates empty; anything else is an error.
    pub fn iter_items(&self) -> Result<Vec<RValue>, EvalErr> {
        match self {
            RValue::List(items) => Ok(items.clone()),
            RValue::Str(s) => Ok(s.chars().map(|c| RValue::Str(c.to_string())).collect()),
            RValue::Undefined => Ok(Vec::new()),
            _ => Err(EvalErr::Unsupported("not iterable".into())),
        }
    }

    // -------------------------------------------------------------------- str()

    /// Python `str(value)` for the supported categories. Float formatting is a
    /// documented approximation (shortest-round-trip parity needs a Ryū port);
    /// integer and string/bool/none forms are exact.
    pub fn to_str(&self) -> String {
        match self {
            RValue::None => "None".into(),
            RValue::Undefined => String::new(),
            RValue::Bool(b) => if *b { "True".into() } else { "False".into() },
            RValue::Int(i) => i.to_string(),
            RValue::IntBig(s) => s.clone(),
            RValue::Float(f) => py_float_repr(*f),
            RValue::Str(s) => s.clone(),
            RValue::List(v) => {
                let items: Vec<String> = v.iter().map(|x| x.to_str()).collect();
                format!("[{}]", items.join(", "))
            }
            RValue::Dict(d) => {
                let items: Vec<String> = d
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.to_str(), v.to_str()))
                    .collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }

    // ------------------------------------------------------------------ compare

    /// Python comparison outcome. `Unordered` means the pair is incomparable
    /// (e.g. int vs str) so ordering operators evaluate False and `==`/`!=`
    /// fall back to identity rules handled by the caller.
    pub fn compare(&self, other: &RValue) -> Cmp {
        // Normalise booleans into their integer values (bool is an int subclass
        // in python: True == 1, False == 0).
        let a = bool_as_int(self);
        let b = bool_as_int(other);
        match (&a, &b) {
            (RValue::Int(x), RValue::Int(y)) => Cmp::from(x.cmp(y)),
            (RValue::Int(_), RValue::Float(_)) | (RValue::Float(_), RValue::Int(_)) => {
                cmp_f64(num_to_f64(&a), num_to_f64(&b))
            }
            (RValue::Float(x), RValue::Float(y)) => cmp_f64(*x, *y),
            (RValue::Str(x), RValue::Str(y)) => Cmp::from(x.cmp(y)),
            // numeric vs non-numeric, or big-int involved -> incomparable
            _ => Cmp::Unordered,
        }
    }

    /// Python `==` semantics (always defined; mixed types are just unequal).
    #[allow(clippy::should_implement_trait)]
    pub fn eq(&self, other: &RValue) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        match self.compare(other) {
            Cmp::Unordered => false,
            c => c == Cmp::Equal,
        }
    }

    // ------------------------------------------------------------- item / attr

    /// Python `value[argument]` for the supported container shapes. Returns
    /// `None` when the probe misses (the caller decides undefined vs KeyError).
    pub fn getitem(&self, arg: &RValue) -> Option<RValue> {
        match self {
            RValue::Str(s) => {
                // python str[int] works; negative wraps. Only integer args.
                if let RValue::Int(i) = arg {
                    let n = *i as usize;
                    if n < s.len() { return Some(RValue::Str(s[n..].to_string())); }
                }
                None
            }
            RValue::List(v) => {
                let n = match arg {
                    RValue::Int(i) => *i as isize,
                    _ => return None,
                };
                // python negative subscripts wrap against the length
                let idx = if n < 0 { v.len() as isize + n } else { n };
                (idx >= 0 && (idx as usize) < v.len()).then(|| v[idx as usize].clone())
            }
            RValue::Dict(d) => d.iter().find(|(k, _)| k.eq(arg)).map(|(_, v)| v.clone()),
            _ => None,
        }
    }

    /// Python `getattr(value, name)` for the supported shapes. Built-in types
    /// expose no attributes (matching python list/dict/str having none); only
    /// dicts resolve string keys here.
    pub fn getattr(&self, name: &str) -> Option<RValue> {
        match self {
            RValue::Dict(d) => d.iter().find(|(k, _)| matches!(k, RValue::Str(s) if s == name)).map(|(_, v)| v.clone()),
            _ => None,
        }
    }

    // ---------------------------------------------------------------- arithmetic

    /// Python `+`. Strings concat; numbers add (int + int stays int); lists extend.
    pub fn add(&self, other: &RValue) -> Result<RValue, EvalErr> {
        match (self, other) {
            (RValue::Str(a), RValue::Str(b)) => Ok(RValue::Str(format!("{}{}", a, b))),
            (RValue::List(a), RValue::List(b)) => {
                let mut out = a.clone();
                out.extend(b.iter().cloned());
                Ok(RValue::List(out))
            }
            _ => self.num_op(other, BinOp::Add),
        }
    }

    /// Python `-`.
    pub fn sub(&self, other: &RValue) -> Result<RValue, EvalErr> {
        self.num_op(other, BinOp::Sub)
    }

    /// Python `*` (number multiply or string/sequence repeat).
    pub fn mul(&self, other: &RValue) -> Result<RValue, EvalErr> {
        match (self, other) {
            (RValue::Str(a), RValue::Int(n)) | (RValue::Int(n), RValue::Str(a)) => {
                repeat_str(a, *n)
            }
            _ => self.num_op(other, BinOp::Mul),
        }
    }

    /// Python `/` true division (always float).
    pub fn div(&self, other: &RValue) -> Result<RValue, EvalErr> {
        self.num_op(other, BinOp::TrueDiv)
    }

    /// Python `//` floor division.
    pub fn floordiv(&self, other: &RValue) -> Result<RValue, EvalErr> {
        self.num_op(other, BinOp::FloorDiv)
    }

    /// Python `%` modulo (result sign follows the divisor).
    pub fn modulo(&self, other: &RValue) -> Result<RValue, EvalErr> {
        self.num_op(other, BinOp::Modulo)
    }

    // ------------------------------------------------------ numeric dispatch

    /// Classify a value as a number for arithmetic (bools are ints in python).
    pub fn as_num(&self) -> Option<Num> {
        match self {
            RValue::Int(i) => Some(Num::Int(*i)),
            RValue::Bool(b) => Some(Num::Int(if *b { 1 } else { 0 })),
            RValue::Float(f) => Some(Num::Float(*f)),
            _ => None,
        }
    }

    /// Apply a binary numeric op with python integer-preserving semantics:
    /// int op int stays int for + - * (and // and %); any float -> float; true
    /// division always float.  Overflow / zero-division raise, never wrap.
    fn num_op(&self, other: &RValue, op: BinOp) -> Result<RValue, EvalErr> {
        let (na, nb) = match (self.as_num(), other.as_num()) {
            (Some(a), Some(b)) => (a, b),
            _ => return Err(EvalErr::Unsupported("unsupported operand type(s)".into())),
        };
        if let (Num::Int(x), Num::Int(y)) = (na, nb) {
            match op {
                BinOp::Add => return x.checked_add(y).map(RValue::Int).ok_or(EvalErr::Overflow),
                BinOp::Sub => return x.checked_sub(y).map(RValue::Int).ok_or(EvalErr::Overflow),
                BinOp::Mul => return x.checked_mul(y).map(RValue::Int).ok_or(EvalErr::Overflow),
                BinOp::TrueDiv => {
                    if y == 0 { return Err(EvalErr::ZeroDivision); }
                    return Ok(RValue::Float(x as f64 / y as f64));
                }
                BinOp::FloorDiv => {
                    if y == 0 { return Err(EvalErr::ZeroDivision); }
                    let q = x / y;
                    let r = x % y;
                    let adj = if r != 0 && (r < 0) != (y < 0) { -1 } else { 0 };
                    return Ok(RValue::Int(q + adj));
                }
                BinOp::Modulo => {
                    if y == 0 { return Err(EvalErr::ZeroDivision); }
                    let r = x.rem_euclid(y);
                    return Ok(RValue::Int(if y < 0 { -r } else { r }));
                }
            }
        }
        let fa = f64_of(na);
        let fb = f64_of(nb);
        if fa.is_nan() || fb.is_nan() {
            return Err(EvalErr::Unsupported("non-numeric operand".into()));
        }
        match op {
            BinOp::Add => Ok(RValue::Float(fa + fb)),
            BinOp::Sub => Ok(RValue::Float(fa - fb)),
            BinOp::Mul => Ok(RValue::Float(fa * fb)),
            BinOp::TrueDiv => {
                if fb == 0.0 { return Err(EvalErr::ZeroDivision); }
                Ok(RValue::Float(fa / fb))
            }
            BinOp::FloorDiv => {
                if fb == 0.0 { return Err(EvalErr::ZeroDivision); }
                Ok(RValue::Float((fa / fb).floor()))
            }
            BinOp::Modulo => {
                if fb == 0.0 { return Err(EvalErr::ZeroDivision); }
                Ok(RValue::Float(py_mod(fa, fb)))
            }
        }
    }

    /// Python `**`. int ** non-negative-int stays int (overflow raises); anything
    /// else is float. Non-numeric operands are unsupported.
    pub fn pow(&self, other: &RValue) -> Result<RValue, EvalErr> {
        let (a, b) = match (self.as_num(), other.as_num()) {
            (Some(x), Some(y)) => (x, y),
            _ => return Err(EvalErr::Unsupported("power of a non-number".into())),
        };
        if let (Num::Int(bi), Num::Int(ei)) = (a, b) {
            if ei >= 0 {
                return bi.checked_pow(ei as u32).map(RValue::Int).ok_or(EvalErr::Overflow);
            }
        }
        Ok(RValue::Float(f64_of(a).powf(f64_of(b))))
    }

    /// Python unary `-`.
    pub fn neg(&self) -> Result<RValue, EvalErr> {
        match self {
            RValue::Int(i) => i.checked_neg().map(RValue::Int).ok_or(EvalErr::Overflow),
            RValue::Float(f) => Ok(RValue::Float(-f)),
            RValue::Bool(b) => Ok(RValue::Int(if *b { -1 } else { 0 })),
            _ => Err(EvalErr::Unsupported("unary minus".into())),
        }
    }
}

// ================================================================== helpers

fn is_decimal_zero(s: &str) -> bool {
    let t = s.trim();
    let t = t.strip_prefix('+').unwrap_or(t);
    let t = t.strip_prefix('-').unwrap_or(t);
    t.chars().all(|c| c == '0' || c == '.')
}

/// Collapse a boolean into its integer value for numeric comparison.
fn bool_as_int(v: &RValue) -> RValue {
    match v {
        RValue::Bool(b) => RValue::Int(if *b { 1 } else { 0 }),
        _ => v.clone(),
    }
}

/// Best-effort numeric widening to f64 for mixed int/float arithmetic.
fn num_to_f64(v: &RValue) -> f64 {
    match v {
        RValue::Int(i) => *i as f64,
        RValue::Float(f) => *f,
        RValue::Bool(b) => if *b { 1.0 } else { 0.0 },
        _ => f64::NAN,
    }
}

fn cmp_f64(a: f64, b: f64) -> Cmp {
    if a.is_nan() || b.is_nan() { return Cmp::Unordered; }
    Cmp::from(a.partial_cmp(&b).unwrap_or(Ordering::Equal))
}

/// Python `%`: result takes the divisor's sign family (e.g. -3 % 2 == 1).
fn py_mod(a: f64, b: f64) -> f64 {
    let r = a.rem_euclid(b.signum() * b.abs());
    // rem_euclid already yields [0, |b|); python wants sign of divisor
    if b < 0.0 { -r } else { r }
}

/// Shortest-round-trip-ish float formatting approximating CPython `repr(float)`.
fn py_float_repr(f: f64) -> String {
    if f.is_nan() { return "nan".into(); }
    if f.is_infinite() { return if f < 0.0 { "-inf".into() } else { "inf".into() }; }
    if f == 0.0 { return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() }; }
    let s = format!("{:?}", f);
    // python always shows a decimal point or exponent for floats
    if !s.contains('.') && !s.to_ascii_lowercase().contains('e') {
        format!("{}.0", s)
    } else {
        s
    }
}

/// Internal numeric classification for arithmetic.
#[derive(Clone, Copy)]
pub enum Num {
    Int(i128),
    Float(f64),
}

/// Binary numeric operations (python semantics).
#[derive(Clone, Copy)]
enum BinOp {
    Add,
    Sub,
    Mul,
    TrueDiv,
    FloorDiv,
    Modulo,
}

fn f64_of(n: Num) -> f64 {
    match n {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    }
}

fn repeat_str(s: &str, n: i128) -> Result<RValue, EvalErr> {
    if n < 0 { return Ok(RValue::Str(String::new())); }
    let mut out = String::new();
    for _ in 0..n as u64 { out.push_str(s); }
    Ok(RValue::Str(out))
}


/// Comparison outcome for python ordering operators.  Derives `Ord` in
/// declaration order (Less < Equal < Greater < Unordered); callers guard on
/// `!= Unordered` before using the ordering comparisons.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Cmp {
    Less,
    Equal,
    Greater,
    Unordered,
}

impl From<Ordering> for Cmp {
    fn from(o: Ordering) -> Self {
        match o {
            Ordering::Less => Cmp::Less,
            Ordering::Equal => Cmp::Equal,
            Ordering::Greater => Cmp::Greater,
        }
    }
}

/// Errors raised by value-level operations in the pure-Rust evaluator.
#[derive(Clone, Debug)]
pub enum EvalErr {
    ZeroDivision,
    Overflow,
    /// An operation on an undefined name (default `Undefined` raises).
    UndefinedOp(String),
    /// A node/feature outside the native subset -- the evaluator declines.
    Unsupported(String),
}

impl std::fmt::Display for EvalErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvalErr::ZeroDivision => write!(f, "division by zero"),
            EvalErr::Overflow => write!(f, "integer overflow"),
            EvalErr::UndefinedOp(s) => write!(f, "'{}' on an undefined value", s),
            EvalErr::Unsupported(s) => write!(f, "unsupported: {}", s),
        }
    }
}

// ============================================================ pyo3 boundary

#[cfg(feature = "pyo3")]
use pyo3::{prelude::*, IntoPyObjectExt, types::{PyInt, PyString, PyList, PyDict}};

#[cfg(feature = "pyo3")]
impl RValue {
    /// Convert a python numeric/literal object into an `RValue`.  Integers are
    /// detected via `downcast_exact::<PyInt>` *before* the float check (python
    /// ints widen to f64, so a float probe would misclassify them); values
    /// beyond i128 range are kept as `IntBig` for lossless round-trip.
    pub fn from_py(py: Python<'_>, obj: &Py<PyAny>) -> RValue {
        let b = obj.bind(py);
        if let Ok(v) = b.extract::<bool>() { return RValue::Bool(v); }
        if b.is_none() { return RValue::None; }
        if b.is_instance_of::<PyInt>() {
            if let Ok(i) = b.extract::<i128>() { return RValue::Int(i); }
            // beyond i128 range: keep the decimal string, rebuild via int()
            return RValue::IntBig(b.str().map(|s| s.to_string()).unwrap_or_default());
        }
        if let Ok(f) = b.extract::<f64>() { return RValue::Float(f); }
        if let Ok(s) = b.extract::<String>() { return RValue::Str(s); }
        // fallback: treat as its string form
        RValue::Str(b.str().map(|s| s.to_string()).unwrap_or_default())
    }

    /// Rebuild the python object from an `RValue` (the reverse of `from_py`).
    pub fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            RValue::None => Ok(py.None().bind(py).clone()),
            // Unreachable on the pyo3 path (literals are always concrete values);
            // mapped so the match stays exhaustive.
            RValue::Undefined => Ok(py.None().bind(py).clone()),
            RValue::Bool(b) => Ok((*b).into_bound_py_any(py)?),
            RValue::Int(i) => match i64::try_from(*i) {
                // fast path for the i64 range; beyond that, via int(str)
                Ok(v) => Ok(v.into_bound_py_any(py)?),
                Err(_) => Self::py_int_from_str(py, &i.to_string()),
            },
            RValue::IntBig(s) => Self::py_int_from_str(py, s),
            RValue::Float(f) => Ok((*f).into_bound_py_any(py)?),
            RValue::Str(s) => Ok(PyString::new(py, s).into_any()),
            RValue::List(items) => {
                let l = PyList::empty(py);
                for it in items { l.append(it.to_py(py)?)?; }
                Ok(l.into_any())
            }
            RValue::Dict(d) => {
                let m = PyDict::new(py);
                for (k, v) in d { m.set_item(k.to_py(py)?, v.to_py(py)?)?; }
                Ok(m.into_any())
            }
        }
    }

    /// Reconstruct an arbitrary-precision python int from a decimal string via
    /// CPython's `int()` (for `Int`/`IntBig` values beyond the i64 range).
    fn py_int_from_str<'py>(py: Python<'py>, s: &str) -> PyResult<Bound<'py, PyAny>> {
        let builtins = py.import("builtins")?;
        let int_fn = builtins.getattr("int")?;
        int_fn.call((PyString::new(py, s),), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthy_rules() {
        assert!(!RValue::None.truthy());
        assert!(!RValue::Bool(false).truthy());
        assert!(RValue::Bool(true).truthy());
        assert!(!RValue::Int(0).truthy());
        assert!(RValue::Int(-1).truthy());
        assert!(!RValue::Float(0.0).truthy());
        assert!(!RValue::Float(f64::NAN).truthy());
        assert!(RValue::Float(f64::NEG_INFINITY).truthy());
        assert!(!RValue::Str("".to_string()).truthy());
        assert!(RValue::Str("a".to_string()).truthy());
        assert!(!RValue::List(vec![]).truthy());
        assert!(RValue::List(vec![RValue::Int(1)]).truthy());
    }

    #[test]
    fn to_str_basic() {
        assert_eq!(RValue::None.to_str(), "None");
        assert_eq!(RValue::Bool(true).to_str(), "True");
        assert_eq!(RValue::Int(42).to_str(), "42");
        assert_eq!(RValue::Str("hi".to_string()).to_str(), "hi");
    }

    #[test]
    fn compare_rules() {
        assert_eq!(RValue::Int(1).compare(&RValue::Int(2)), Cmp::Less);
        assert_eq!(RValue::Int(2).compare(&RValue::Int(2)), Cmp::Equal);
        // bool is an int: True == 1
        assert!(RValue::Bool(true).eq(&RValue::Int(1)));
        assert!(!RValue::Int(1).eq(&RValue::Str("1".to_string())));
    }

    #[test]
    fn arithmetic() {
        assert_eq!(RValue::Int(2).add(&RValue::Int(3)).unwrap(), RValue::Int(5));
        assert_eq!(RValue::Str("a".to_string()).add(&RValue::Str("b".to_string())).unwrap(), RValue::Str("ab".to_string()));
        assert!(RValue::Int(1).div(&RValue::Int(0)).is_err());
    }
}
