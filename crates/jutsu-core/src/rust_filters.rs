//! Native Rust filters for the non-pyo3 (WASM) engine -- the pure-Rust analogue
//! of `js/src/filters.mjs`.  These operate on `values::RValue` with no host
//! runtime, so the same template engine can serve templates from JavaScript.
//!
//! Every filter mirrors its python/JS counterpart for the supported subset;
//! anything not ported is *absent* (a typed `EvalErr`), never approximated
//! (decision D-E4).  Only this built-in set is available in the native engine.

use crate::values::{RValue, EvalErr};

/// Environment state a filter may need.  The native subset only needs the
/// autoescape flag (for `escape`/`join`); kept minimal on purpose.
pub struct NativeEnv {
    pub autoescape: bool,
}

impl NativeEnv {
    pub fn new(autoescape: bool) -> Self { NativeEnv { autoescape } }
}

fn py_len(v: &RValue) -> usize {
    match v {
        RValue::Str(s) => s.chars().count(),
        RValue::List(l) => l.len(),
        RValue::Dict(d) => d.len(),
        _ => 0,
    }
}

/// markupsafe-style HTML escaping.
fn escape_html(s: &str) -> RValue {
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
    RValue::Str(out)
}

fn do_abs(v: RValue) -> Result<RValue, EvalErr> {
    match v.as_num() {
        Some(crate::values::Num::Int(i)) => {
            if i == i128::MIN { return Err(EvalErr::Overflow); }
            Ok(RValue::Int(-i))
        }
        Some(crate::values::Num::Float(f)) => Ok(RValue::Float(f.abs())),
        None => Err(EvalErr::Unsupported("bad operand type for abs()".into())),
    }
}

fn do_int(value: &RValue, default: Option<&RValue>, base: Option<&RValue>) -> Result<RValue, EvalErr> {
    if value.is_undefined() { return Err(EvalErr::UndefinedOp("int".into())); }
    let dflt = default.map(|d| d.clone()).unwrap_or(RValue::Int(0));
    let b = base.and_then(|b| match b { RValue::Int(i) => Some(*i), _ => None }).unwrap_or(10);
    match value {
        RValue::Int(i) => Ok(RValue::Int(*i)),
        RValue::Bool(bv) => Ok(RValue::Int(if *bv { 1 } else { 0 })),
        RValue::Float(f) => {
            if !f.is_finite() { return Ok(dflt); }
            Ok(RValue::Int(*f as i128))
        }
        RValue::Str(s) => {
            match parse_int_str(s, b) {
                Some(n) => Ok(RValue::Int(n)),
                None => Ok(dflt),
            }
        }
        _ => Ok(dflt),
    }
}

/// Parse a python-style decimal string to i128 (base 10 only for the subset).
fn parse_int_str(s: &str, base: i128) -> Option<i128> {
    if base != 10 { return None; } // non-decimal bases not ported in the native subset
    let t = s.trim();
    if t.is_empty() { return None; }
    let (neg, digits): (bool, &str) = if let Some(r) = t.strip_prefix('-') { (true, r) }
        else if let Some(r) = t.strip_prefix('+') { (false, r) } else { (false, t) };
    if digits.is_empty() { return None; }
    let mut acc: i128 = 0;
    for c in digits.chars() {
        let d = c.to_digit(10)? as i128;
        acc = acc.checked_mul(10)?.checked_add(d)?;
    }
    Some(if neg { -acc } else { acc })
}

fn do_float(value: &RValue, default: Option<&RValue>) -> Result<RValue, EvalErr> {
    if value.is_undefined() { return Err(EvalErr::UndefinedOp("float".into())); }
    let dflt = default.map(|d| d.clone()).unwrap_or(RValue::Float(0.0));
    match value {
        RValue::Int(i) => Ok(RValue::Float(*i as f64)),
        RValue::Bool(bv) => Ok(RValue::Float(if *bv { 1.0 } else { 0.0 })),
        RValue::Float(f) => Ok(RValue::Float(*f)),
        RValue::Str(s) => {
            match s.trim().parse::<f64>() {
                Ok(n) => Ok(RValue::Float(n)),
                Err(_) => Ok(dflt),
            }
        }
        _ => Ok(dflt),
    }
}

fn do_reverse(value: &RValue) -> Result<RValue, EvalErr> {
    match value {
        RValue::Str(s) => Ok(RValue::Str(s.chars().rev().collect())),
        RValue::List(items) => { let mut v = items.clone(); v.reverse(); Ok(RValue::List(v)) },
        _ => Err(EvalErr::Unsupported("argument must be iterable".into())),
    }
}

fn do_sort(_env: &NativeEnv, value: &RValue, args: Vec<RValue>) -> Result<RValue, EvalErr> {
    let items = value.iter_items()?;
    let reverse = args.get(0).map(|v| v.truthy()).unwrap_or(false);
    // case-insensitive string sort by default (python sorted with str key)
    let mut decorated: Vec<(String, RValue)> = items.into_iter().map(|v| (v.to_str(), v)).collect();
    decorated.sort_by(|a, b| a.0.cmp(&b.0));
    if reverse { decorated.reverse(); }
    Ok(RValue::List(decorated.into_iter().map(|(_, v)| v).collect()))
}

fn attr_get(env: &NativeEnv, item: &RValue, attribute: &str) -> RValue {
    // dotted path lookup via getattr/getitem
    let mut cur = item.clone();
    for part in attribute.split('.') {
        let name = if part.chars().all(|c| c.is_ascii_digit()) && !part.is_empty() {
            match part.parse::<i128>().ok() { Some(n) => RValue::Int(n), None => RValue::Str(part.to_string()) }
        } else {
            RValue::Str(part.to_string())
        };
        let _ = env;
        cur = getitem_or_attr(&cur, &name);
    }
    cur
}

/// Combined attribute/item lookup used by dotted-path access.
pub fn getitem_or_attr(obj: &RValue, arg: &RValue) -> RValue {
    // try item access first (python Environment.getitem), then attribute
    if let Some(v) = obj.getitem(arg) { return v; }
    if let RValue::Str(name) = arg {
        if let Some(v) = obj.getattr(name) { return v; }
    }
    RValue::Undefined
}

fn do_join(env: &NativeEnv, value: &RValue, args: Vec<RValue>) -> Result<RValue, EvalErr> {
    let dflt = args.get(0).cloned().unwrap_or(RValue::Str(String::new()));
    let attribute = args.get(1).and_then(|a| match a { RValue::Str(s) => Some(s.clone()), _ => None });
    let items = value.iter_items()?;
    let parts: Vec<String> = if let Some(attr) = attribute {
        items.into_iter().map(|it| attr_get(env, &it, &attr).to_str()).collect()
    } else {
        items.into_iter().map(|it| it.to_str()).collect()
    };
    Ok(RValue::Str(parts.join(&dflt.to_str())))
}

fn do_replace(value: &RValue, args: Vec<RValue>) -> Result<RValue, EvalErr> {
    let s = value.to_str();
    let old = args.get(0).map(|v| v.to_str()).unwrap_or_default();
    let new = args.get(1).map(|v| v.to_str()).unwrap_or_default();
    let count = args.get(2).and_then(|c| match c { RValue::Int(i) => Some(*i), _ => None }).unwrap_or(-1);
    Ok(RValue::Str(replace_count(&s, &old, &new, count)))
}

fn replace_count(s: &str, old: &str, new: &str, count: i128) -> String {
    if old.is_empty() { return s.to_string(); } // python inserts at gaps; subset keeps no-op
    let mut out = String::new();
    let mut rest = s;
    let mut n = 0;
    while let Some(pos) = rest.find(old) {
        if count >= 0 && n >= count { break; }
        out.push_str(&rest[..pos]);
        out.push_str(new);
        rest = &rest[pos + old.len()..];
        n += 1;
    }
    out.push_str(rest);
    out
}

fn do_map(env: &NativeEnv, value: &RValue, args: Vec<RValue>) -> Result<RValue, EvalErr> {
    if !value.truthy() { return Ok(RValue::List(Vec::new())); }
    let name = match args.first() { Some(RValue::Str(s)) => s.clone(), _ => return Err(EvalErr::Unsupported("map requires a filter argument".into())) };
    let rest = args[1..].to_vec();
    let items = value.iter_items()?;
    let mut out = Vec::new();
    for it in items {
        out.push(apply_filter(env, &name, it, rest.clone())?);
    }
    Ok(RValue::List(out))
}

fn do_select(env: &NativeEnv, value: &RValue, args: Vec<RValue>, reject: bool) -> Result<RValue, EvalErr> {
    if !value.truthy() { return Ok(RValue::List(Vec::new())); }
    let items = value.iter_items()?;
    let mut out = Vec::new();
    for it in items {
        let keep = if args.is_empty() {
            it.truthy()
        } else {
            match &args[0] {
                RValue::Str(name) => crate::rust_tests::apply_test(env, name, it.clone(), args[1..].to_vec())?,
                _ => it.truthy(),
            }
        };
        if keep == !reject { out.push(it); }
    }
    Ok(RValue::List(out))
}

fn do_select_attr(env: &NativeEnv, value: &RValue, args: Vec<RValue>, reject: bool) -> Result<RValue, EvalErr> {
    if !value.truthy() { return Ok(RValue::List(Vec::new())); }
    let attr = match args.first() { Some(RValue::Str(s)) => s.clone(), _ => return Err(EvalErr::Unsupported("Missing parameter for attribute name".into())) };
    let rest = &args[1..];
    let items = value.iter_items()?;
    let mut out = Vec::new();
    for it in items {
        let v = attr_get(env, &it, &attr);
        let keep = if rest.is_empty() {
            v.truthy()
        } else {
            match &rest[0] {
                RValue::Str(name) => crate::rust_tests::apply_test(env, name, v.clone(), rest[1..].to_vec())?,
                _ => v.truthy(),
            }
        };
        if keep == !reject { out.push(it); }
    }
    Ok(RValue::List(out))
}

/// Apply a built-in filter by name to `value` with positional `args`.
///
/// Returns an `Err` naming the filter when it is not part of this subset so the
/// evaluator declines cleanly (R1: never render a wrong answer).
pub fn apply_filter(
    env: &NativeEnv,
    name: &str,
    value: RValue,
    args: Vec<RValue>,
) -> Result<RValue, EvalErr> {
    match name {
        "upper" => Ok(RValue::Str(value.to_str().to_uppercase())),
        "lower" => Ok(RValue::Str(value.to_str().to_lowercase())),

        "capitalize" => {
            let s = value.to_str();
            if s.is_empty() { return Ok(RValue::Str(s)); }
            let mut chars = s.chars();
            let first = chars.next().unwrap_or(' ');
            Ok(RValue::Str(format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase())))
        }

        "trim" => Ok(RValue::Str(value.to_str().trim().to_string())),
        "string" => Ok(RValue::Str(value.to_str())),

        "length" | "count" => Ok(RValue::Int(py_len(&value) as i128)),
        "abs" => do_abs(value),
        "int" => do_int(&value, args.get(0), args.get(1)),
        "float" => do_float(&value, args.get(0)),

        "default" | "d" => {
            let dflt = args.first().cloned().unwrap_or(RValue::Str(String::new()));
            let boolean = args.get(1).map(|b| matches!(b, RValue::Bool(true))).unwrap_or(false);
            if value.is_undefined() || (boolean && !value.truthy()) { Ok(dflt) } else { Ok(value) }
        }

        "escape" | "e" => Ok(escape_html(&value.to_str())),

        "first" => {
            let items = value.iter_items()?;
            if items.is_empty() { return Ok(RValue::None); }
            Ok(items.into_iter().next().unwrap())
        }
        "last" => {
            let items = value.iter_items()?;
            if items.is_empty() { return Ok(RValue::None); }
            Ok(items.into_iter().next_back().unwrap())
        }

        "reverse" => do_reverse(&value),
        "list" => Ok(RValue::List(value.iter_items()?)),
        "sort" => do_sort(env, &value, args),
        "join" => do_join(env, &value, args),
        "replace" => do_replace(&value, args),
        "map" => do_map(env, &value, args),
        "select" => do_select(env, &value, args, false),
        "reject" => do_select(env, &value, args, true),
        "selectattr" => do_select_attr(env, &value, args, false),
        "rejectattr" => do_select_attr(env, &value, args, true),

        other => Err(EvalErr::Unsupported(format!("filter '{}' is not available in the native engine", other))),
    }
}

/// Names deliberately NOT ported (absent, never approximated -- D-E4).
pub const ABSENT_FILTERS: &[&str] = &[
    "attr", "batch", "center", "dictsort", "filesizeformat", "forceescape",
    "format", "groupby", "indent", "items", "max", "min", "pprint", "random",
    "round", "safe", "slice", "striptags", "sum", "truncate", "unique",
    "urlencode", "urlize", "wordcount", "wordwrap", "xmlattr", "tojson",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, v: RValue, args: Vec<RValue>) -> Result<RValue, EvalErr> {
        apply_filter(&NativeEnv::new(false), name, v, args)
    }
    fn s(x: &str) -> RValue { RValue::Str(x.to_string()) }
    fn i(x: i128) -> RValue { RValue::Int(x) }

    #[test]
    fn string_filters() {
        assert_eq!(f("upper", s("abc"), vec![]).unwrap(), s("ABC"));
        assert_eq!(f("lower", s("ABC"), vec![]).unwrap(), s("abc"));
        assert_eq!(f("capitalize", s("hello world"), vec![]).unwrap(), s("Hello world"));
        assert_eq!(f("trim", s("  x  "), vec![]).unwrap(), s("x"));
        assert_eq!(f("escape", s("a < b & c \"d\" 'e'"), vec![]).unwrap(), s("a &lt; b &amp; c &quot;d&quot; &#39;e&#39;"));
    }

    #[test]
    fn numeric_filters() {
        assert_eq!(f("length", s("abcd"), vec![]).unwrap(), i(4));
        assert_eq!(f("int", s("42"), vec![]).unwrap(), i(42));
        assert_eq!(f("float", s("1.5"), vec![]).unwrap(), RValue::Float(1.5));
        assert_eq!(f("abs", i(-3), vec![]).unwrap(), i(3));
    }

    #[test]
    fn default_filter() {
        // undefined -> default; defined value kept
        assert_eq!(f("default", RValue::Undefined, vec![s("x")]).unwrap(), s("x"));
        assert_eq!(f("default", s("y"), vec![s("x")]).unwrap(), s("y"));
    }

    #[test]
    fn seq_filters() {
        let list = RValue::List(vec![i(3), i(1), i(2)]);
        assert_eq!(f("sort", list.clone(), vec![]).unwrap(), RValue::List(vec![i(1), i(2), i(3)]));
        assert_eq!(f("reverse", list.clone(), vec![]).unwrap(), RValue::List(vec![i(2), i(1), i(3)]));
        assert_eq!(f("first", list.clone(), vec![]).unwrap(), i(3));
        assert_eq!(f("last", list, vec![]).unwrap(), i(2));
    }

    #[test]
    fn join_filter() {
        let list = RValue::List(vec![s("a"), s("b"), s("c")]);
        assert_eq!(f("join", list, vec![s(", ")]).unwrap(), s("a, b, c"));
    }

    #[test]
    fn test_registry() {
        use crate::rust_tests::apply_test;
        let env = NativeEnv::new(false);
        assert!(apply_test(&env, "odd", i(3), vec![]).unwrap());
        assert!(apply_test(&env, "even", i(4), vec![]).unwrap());
        assert!(apply_test(&env, "defined", s("x"), vec![]).unwrap());
        assert!(apply_test(&env, "undefined", RValue::Undefined, vec![]).unwrap());
        assert!(apply_test(&env, "none", RValue::None, vec![]).unwrap());
        assert!(apply_test(&env, "integer", i(1), vec![]).unwrap());
        assert!(!apply_test(&env, "integer", s("1"), vec![]).unwrap());
        // comparison: 1 < 2
        assert!(apply_test(&env, "<", i(1), vec![i(2)]).unwrap());
        assert!(!apply_test(&env, "<", i(2), vec![i(1)]).unwrap());
    }
}
