//! Minimal recursive-descent JSON -> `RValue` decoder for the non-pyo3 (WASM)
//! target.  The WASM boundary receives template variables as a JSON string
//! from JavaScript; this maps them onto native [`RValue`] with no external
//! dependency (no serde) since the build is offline.
//!
//! Supported: objects, arrays, strings (with `\\` escapes incl. `\\uXXXX`
//! and surrogate pairs), integers (`Int`, falling back to `Float` beyond i128),
//! floats, booleans and `null`.  Anything malformed is a typed error.

use crate::values::RValue;

/// Parse a JSON document into an `RValue`.
pub fn parse(s: &str) -> Result<RValue, String> {
    let mut p = Parser { c: s.chars().collect(), i: 0 };
    let v = p.value()?;
    p.ws();
    if p.i != p.c.len() {
        return Err(format!("trailing characters after JSON value at byte {}", p.i));
    }
    Ok(v)
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn next(&mut self) -> Option<char> {
        let x = self.peek();
        if x.is_some() {
            self.i += 1;
        }
        x
    }
    fn ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn value(&mut self) -> Result<RValue, String> {
        self.ws();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => Ok(RValue::Str(self.string()?)),
            Some('t') => self.lit("true").map(|_| RValue::Bool(true)),
            Some('f') => self.lit("false").map(|_| RValue::Bool(false)),
            Some('n') => self.lit("null").map(|_| RValue::None),
            Some(c) if c == '-' || (c >= '0' && c <= '9') => self.number(),
            _ => Err(format!("unexpected character {:?} in JSON value", self.peek())),
        }
    }

    fn lit(&mut self, s: &str) -> Result<(), String> {
        for ch in s.chars() {
            if self.next() != Some(ch) {
                return Err(format!("invalid literal near char {}", self.i));
            }
        }
        Ok(())
    }

    fn object(&mut self) -> Result<RValue, String> {
        self.next(); // consume '{'
        let mut out = Vec::new();
        self.ws();
        if self.peek() == Some('}') {
            self.next();
            return Ok(RValue::Dict(out));
        }
        loop {
            self.ws();
            if self.peek() != Some('"') {
                return Err("object keys must be strings".into());
            }
            let key = self.string()?;
            self.ws();
            if self.next() != Some(':') {
                return Err("expected ':' after object key".into());
            }
            let val = self.value()?;
            out.push((RValue::Str(key), val));
            self.ws();
            match self.next() {
                Some(',') => continue,
                Some('}') => break,
                _ => return Err("expected ',' or '}' in object".into()),
            }
        }
        Ok(RValue::Dict(out))
    }

    fn array(&mut self) -> Result<RValue, String> {
        self.next(); // consume '['
        let mut out = Vec::new();
        self.ws();
        if self.peek() == Some(']') {
            self.next();
            return Ok(RValue::List(out));
        }
        loop {
            let val = self.value()?;
            out.push(val);
            self.ws();
            match self.next() {
                Some(',') => continue,
                Some(']') => break,
                _ => return Err("expected ',' or ']' in array".into()),
            }
        }
        Ok(RValue::List(out))
    }

    fn string(&mut self) -> Result<String, String> {
        // consume the opening quote
        if self.next() != Some('"') {
            return Err("expected '\''".into());
        }
        let mut out = String::new();
        loop {
            let c = match self.next() {
                Some(c) => c,
                None => return Err("unterminated string".into()),
            };
            match c {
                '"' => break,
                '\\' => {
                    let e = self.next().ok_or("trailing backslash in string")?;
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'u' => {
                            let hi = self.hex4()?;
                            // combine a UTF-16 surrogate pair into one char if present
                            let cp = if (0xD800..=0xDBFF).contains(&hi) {
                                if self.peek() == Some('\\') && self.c.get(self.i + 1) == Some(&'u') {
                                    self.next(); // backslash
                                    self.next(); // u
                                    let lo = self.hex4()?;
                                    let combined = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                    char::from_u32(combined).ok_or("invalid surrogate pair")?
                                } else {
                                    return Err("lone high surrogate in \\u escape".into());
                                }
                            } else if (0xDC00..=0xDFFF).contains(&hi) {
                                return Err("lone low surrogate in \\u escape".into());
                            } else {
                                char::from_u32(hi).ok_or("invalid \\u escape")?
                            };
                            out.push(cp);
                        }
                        other => return Err(format!("invalid escape sequence '\\{}'", other)),
                    }
                }
                _ => out.push(c),
            }
        }
        Ok(out)
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.next().ok_or("truncated \\u escape")?;
            let d = c.to_digit(16).ok_or("invalid hex digit in \\u escape")?;
            v = v * 16 + d;
        }
        Ok(v)
    }

    fn number(&mut self) -> Result<RValue, String> {
        let start = self.i;
        while let Some(c) = self.peek() {
            if c == '-' || c == '+' || c == '.' || c == 'e' || c == 'E' || (c >= '0' && c <= '9') {
                self.i += 1;
            } else {
                break;
            }
        }
        let txt: String = self.c[start..self.i].iter().collect();
        if txt.contains('.') || txt.contains('e') || txt.contains('E') {
            return Ok(RValue::Float(
                txt.parse::<f64>().map_err(|_| format!("invalid number '{}'", txt))?,
            ));
        }
        match txt.parse::<i128>() {
            Ok(i) => Ok(RValue::Int(i)),
            // beyond i128: keep as a float (the native engine scopes ints to i128)
            Err(_) => Ok(RValue::Float(
                txt.parse::<f64>().map_err(|_| format!("invalid number '{}'", txt))?,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        assert_eq!(parse("1").unwrap(), RValue::Int(1));
        assert_eq!(parse("-7").unwrap(), RValue::Int(-7));
        assert_eq!(parse("3.5").unwrap(), RValue::Float(3.5));
        assert_eq!(parse("true").unwrap(), RValue::Bool(true));
        assert_eq!(parse("false").unwrap(), RValue::Bool(false));
        assert_eq!(parse("null").unwrap(), RValue::None);
        assert_eq!(parse("\"hi\"").unwrap(), RValue::Str("hi".into()));
    }

    #[test]
    fn strings_escapes() {
        assert_eq!(parse(r#""a\nb\tc\"""#).unwrap(), RValue::Str("a\nb\tc\"".into()));
        // non-ASCII characters pass through verbatim
        assert_eq!(parse(r#""café ☃ Aé""#).unwrap(), RValue::Str("café ☃ Aé".into()));
        // surrogate pair -> single char (snowman)
        assert_eq!(parse("\"\\u2603\"").unwrap(), RValue::Str("☃".into()));
    }

    #[test]
    fn containers() {
        let v = parse(r#"{"a": [1, 2, "x"], "b": {"c": null}, "d": true}"#).unwrap();
        match &v {
            RValue::Dict(d) => {
                assert_eq!(d.len(), 3);
                let (_, listval) = &d[0];
                match listval {
                    RValue::List(items) => {
                        assert_eq!(items, &vec![RValue::Int(1), RValue::Int(2), RValue::Str("x".into())]);
                    }
                    other => panic!("expected list, got {:?}", other),
                }
            }
            other => panic!("expected dict, got {:?}", other),
        }
    }

    #[test]
    fn big_int_falls_to_float() {
        // beyond i128 max (~3.4e38, 39 digits) -> float (native engine scopes ints to i128)
        let v = parse("9999999999999999999999999999999999999999").unwrap(); // 40 digits
        assert!(matches!(v, RValue::Float(_)));
    }

    #[test]
    fn errors() {
        assert!(parse("{").is_err());
        assert!(parse("[1, 2").is_err());
        assert!(parse("1 2").is_err(), "trailing chars");
        assert!(parse(r#""abc"#).is_err(), "unterminated string");
    }
}