//! Native Rust tests for the non-pyo3 (WASM) engine -- the pure-Rust analogue of
//! `js/src/tests.mjs`.  Mirrors `src/jutsu/tests.py` semantics for the supported
//! subset; unported semantics are absent, not approximated (D-E4).

use crate::values::{RValue, EvalErr, Cmp};
use crate::rust_filters::NativeEnv;

fn num_mod(v: &RValue, m: i128) -> Option<i128> {
    match v.as_num() {
        // python-style modulo: result takes the sign of the divisor
        Some(crate::values::Num::Int(i)) => Some(((i % m) + m) % m),
        _ => None,
    }
}

fn is_lower(s: &str) -> bool {
    let mut cased = false;
    for ch in s.chars() {
        if ch.is_ascii_alphabetic() {
            cased = true;
            if ch != ch.to_lowercase().next().unwrap() { return false; }
        }
    }
    cased
}

fn is_upper(s: &str) -> bool {
    let mut cased = false;
    for ch in s.chars() {
        if ch.is_ascii_alphabetic() {
            cased = true;
            if ch != ch.to_uppercase().next().unwrap() { return false; }
        }
    }
    cased
}

fn contains(seq: &RValue, item: &RValue) -> bool {
    match seq {
        RValue::List(items) => items.iter().any(|x| x == item),
        RValue::Str(s) => match item {
            RValue::Str(sub) => s.contains(sub.as_str()),
            _ => false,
        },
        RValue::Dict(d) => d.iter().any(|(k, _)| k == item),
        _ => false,
    }
}

/// Apply a built-in test by name to `value` with positional `args`.
pub fn apply_test(env: &NativeEnv, name: &str, value: RValue, args: Vec<RValue>) -> Result<bool, EvalErr> {
    let _ = env;
    Ok(match name {
        "defined" => !value.is_undefined(),
        "undefined" => value.is_undefined(),
        "none" => matches!(value, RValue::None),
        "boolean" => matches!(value, RValue::Bool(_)),
        "false" => matches!(value, RValue::Bool(false)),
        "true" => matches!(value, RValue::Bool(true)),
        "string" => matches!(value, RValue::Str(_)),
        "integer" => matches!(value.as_num(), Some(crate::values::Num::Int(_))) && !matches!(value, RValue::Bool(_)),
        "float" => matches!(value, RValue::Float(_)),
        "number" => value.as_num().is_some(),
        "mapping" => matches!(value, RValue::Dict(_)),
        "sequence" => matches!(value, RValue::List(_) | RValue::Str(_)),
        "iterable" => matches!(value, RValue::List(_) | RValue::Str(_)),
        "lower" => is_lower(&value.to_str()),
        "upper" => is_upper(&value.to_str()),
        // native engine has no Markup objects flowing through, so nothing is escaped.
        "escaped" => false,
        "sameas" => { let other = &args[0]; value == *other },
        "in" => contains(&args[0], &value),
        "odd" => num_mod(&value, 2) == Some(1),
        "even" => num_mod(&value, 2) == Some(0),
        "divisibleby" => match args.first() {
            Some(RValue::Int(n)) => num_mod(&value, *n) == Some(0),
            _ => false,
        },
        // equality is always defined; ordering raises (Unordered -> false) on incomparable.
        "==" | "eq" | "equalto" => value.eq(&args[0]),
        "!=" | "ne" => !value.eq(&args[0]),
        ">" | "gt" | "greaterthan" => { let c = value.compare(&args[0]); c != Cmp::Unordered && c > Cmp::Equal }
        ">=" | "ge" => { let c = value.compare(&args[0]); c != Cmp::Unordered && c >= Cmp::Equal }
        "<" | "lt" | "lessthan" => { let c = value.compare(&args[0]); c != Cmp::Unordered && c < Cmp::Equal }
        "<=" | "le" => { let c = value.compare(&args[0]); c != Cmp::Unordered && c <= Cmp::Equal }
        other => return Err(EvalErr::Unsupported(format!("test '{}' is not available in the native engine", other))),
    })
}

/// Names deliberately NOT ported (absent, never approximated -- D-E4).
pub const ABSENT_TESTS: &[&str] = &["callable"];
