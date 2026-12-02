//! Pure-Rust port of `Lexer.wrap` (jutsu/lexer.py) -- the step that turns raw
//! lexer tokens into the *wrapped* token form the parser consumes: skip
//! whitespace/comments, map keywords and operators to their canonical names,
//! unescape string literals, and parse base-0 integer / float literals.
//! This is what lets the native (non-pyo3) evaluator feed `RtParser` directly.

use crate::parser::{PToken, PV};
use crate::values::RValue;

/// Unescape a python-style string body (quotes already stripped).
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            None => break,
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            Some('\\') => out.push('\\'),
            Some(c @ ('\'' | '"' | '0')) => out.push(c),
            Some(h @ ('x' | 'u' | 'U')) => {
                let digits = if h == 'x' { 2 } else if h == 'u' { 4 } else { 8 };
                let mut hex = String::new();
                for _ in 0..digits {
                    if let Some(ch) = it.next() { hex.push(ch); }
                }
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => {}
                }
            }
            Some(other) => {
                // unknown escape: keep the backslash and the char (best effort)
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// Parse an integer literal with python `int(value, 0)` semantics (base-0):
/// 0x / 0o / 0b prefixes; values beyond i128 are kept as `IntBig`.
fn parse_int_base0(s: &str) -> RValue {
    let s = s.replace('_', "");
    let (rest, radix): (&str, u32) = if s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        (&s[2..], 16)
    } else if s.len() >= 2 && (s.starts_with("0o") || s.starts_with("0O")) {
        (&s[2..], 8)
    } else if s.len() >= 2 && (s.starts_with("0b") || s.starts_with("0B")) {
        (&s[2..], 2)
    } else {
        (s.as_str(), 10)
    };
    i128::from_str_radix(rest, radix).map(RValue::Int).unwrap_or_else(|_| RValue::IntBig(s))
}


/// Map a raw operator string to its canonical token name (lexer.py `operators`).
fn op_name(op: &str) -> &str {
    match op {
        "+" => "add", "-" => "sub", "/" => "div", "//" => "floordiv", "*" => "mul",
        "%" => "mod", "**" => "pow", "~" => "tilde", "[" => "lbracket", "]" => "rbracket",
        "(" => "lparen", ")" => "rparen", "{" => "lbrace", "}" => "rbrace",
        "==" => "eq", "!=" => "ne", ">" => "gt", ">=" => "gteq", "<" => "lt",
        "<=" => "lteq", "=" => "assign", "." => "dot", ":" => "colon", "|" => "pipe",
        "," => "comma", ";" => "semicolon", _ => op,
    }
}

/// Turn raw lexer tokens into wrapped `PToken`s for the parser.
pub fn wrap_tokens(toks: &[(u32, String, String)]) -> Vec<PToken> {
    let mut out = Vec::new();
    for (lineno, ttype, value) in toks {
        // ignored tokens are dropped entirely
        match ttype.as_str() {
            "comment_begin" | "comment" | "comment_end" | "whitespace"
            | "linecomment_begin" | "linecomment_end" | "linecomment" => continue,
            _ => {}
        }

        let mut tt = ttype.clone();
        let pv = match ttype.as_str() {
            "linestatement_begin" => { tt = "block_begin".into(); PV::Str(value.clone()) }
            "linestatement_end" => { tt = "block_end".into(); PV::Str(value.clone()) }
            "raw_begin" | "raw_end" => continue,
            "data" => PV::Str(normalize_newlines(value)),
            "keyword" => { tt = value.clone(); PV::Str(value.clone()) }
            "name" => PV::Str(value.clone()),
            "string" => {
                let inner = &value[1..value.len().saturating_sub(1)];
                PV::Str(unescape(inner))
            }
            "integer" => PV::Num(parse_int_base0(value)),
            "float" => PV::Num(RValue::Float(value.replace('_', "").parse().unwrap_or(0.0))),
            "operator" => { tt = op_name(value).to_string(); PV::Str(value.clone()) }
            _ => PV::Str(value.clone()),
        };
        out.push(PToken { lineno: *lineno, ttype: tt, pv });
    }
    out
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}
