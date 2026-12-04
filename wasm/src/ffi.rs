//! Hand-written WASM FFI boundary for the jutsu pure-Rust engine.
//!
//! Exposes `render(source, vars) -> String` across the WASM boundary with a
//! small, explicit `extern "C"` pointer/length ABI.  The build environment has
//! no `wasm-bindgen`/`wasm-pack` binary and no network at build time, so this
//! is hand-written (decision D-E1: the bridge is written by hand, never
//! code-generated) rather than generated glue -- functionally identical to what
//! wasm-bindgen would emit.  A matching hand-written Node/browser loader
//! (`js/src/wasm-backend.mjs`) instantiates the module directly against
//! `WebAssembly.Instance` and calls these exports.
//!
//! ABI (all strings are UTF-8, passed as pointer + byte length):
//!   * `jutsu_alloc(len) -> *mut u8`      zeroed input buffer for JS to fill
//!   * `jutsu_render(src,len,vars,vlen,autoescape) -> u32`  result ptr
//!   * `jutsu_result_len() -> usize`      byte length of the last result
//!   * `jutsu_ok() -> u32`                1 = success, 0 = error
//!   * `jutsu_free_last()`                drop the last result buffer
//!
//! Input buffers from `jutsu_alloc` are intentionally leaked (the loader keeps a
//! couple of persistent, grow-once buffers); the per-render output is owned by
//! Rust and released with `jutsu_free_last`.

use std::cell::RefCell;
use std::collections::HashMap;

use _jutsu::rust_eval;
use _jutsu::values::RValue;

thread_local! {
    /// The most recent render output (owned by Rust; replaced on the next render).
    static LAST_RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// Whether the most recent render succeeded.
    static LAST_OK: RefCell<bool> = const { RefCell::new(true) };
}

/// Allocate a zeroed buffer of `len` bytes for the loader to write an input
/// (source or vars JSON) into.  Leaked by design; the loader reuses/grows these.
#[no_mangle]
pub extern "C" fn jutsu_alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Render `source` with the variables encoded in `vars_json` (a JSON object,
/// empty string for none).  On success sets `LAST_OK = true` and stores the
/// rendered text in `LAST_RESULT`; on failure sets `LAST_OK = false` and stores
/// a human-readable error message there.  Returns the output pointer either way.
#[no_mangle]
pub extern "C" fn jutsu_render(
    src: *const u8,
    src_len: usize,
    vars: *const u8,
    vars_len: usize,
    autoescape: u32,
) -> u32 {
    LAST_RESULT.with(|cell| {
        let mut c = cell.borrow_mut();
        *c = match do_render(src, src_len, vars, vars_len, autoescape != 0) {
            Ok(s) => {
                LAST_OK.with(|o| *o.borrow_mut() = true);
                s.into_bytes()
            }
            Err(e) => {
                LAST_OK.with(|o| *o.borrow_mut() = false);
                e.into_bytes()
            }
        };
        c.as_ptr() as u32
    })
}

/// Length in bytes of the last render result (success text or error message).
#[no_mangle]
pub extern "C" fn jutsu_result_len() -> usize {
    LAST_RESULT.with(|c| c.borrow().len())
}

/// 1 if the last render succeeded, 0 if it failed.
#[no_mangle]
pub extern "C" fn jutsu_ok() -> u32 {
    LAST_OK.with(|o| if *o.borrow() { 1 } else { 0 })
}

/// Release the last result buffer (frees the memory; call when done with it).
#[no_mangle]
pub extern "C" fn jutsu_free_last() {
    LAST_RESULT.with(|c| c.borrow_mut().clear());
}

// --------------------------------------------------------------------------- core

fn do_render(
    src: *const u8,
    src_len: usize,
    vars: *const u8,
    vars_len: usize,
    autoescape: bool,
) -> Result<String, String> {
    let source = unsafe { std::slice::from_raw_parts(src, src_len) };
    let source = std::str::from_utf8(source).map_err(|_| "source is not valid UTF-8".to_string())?;

    let mut map: HashMap<String, RValue> = HashMap::new();
    if vars_len > 0 {
        let raw = unsafe { std::slice::from_raw_parts(vars, vars_len) };
        let json = std::str::from_utf8(raw).map_err(|_| "vars is not valid UTF-8".to_string())?;
        let rv = _jutsu::json::parse(json).map_err(|e| format!("bad vars JSON: {}", e))?;
        match &rv {
            RValue::Dict(d) => {
                for (k, v) in d {
                    map.insert(k.to_str(), v.clone());
                }
            }
            _ => return Err("vars must be a JSON object".to_string()),
        }
    }

    rust_eval::render(source, &map, autoescape).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(src: &str, vars_json: &str) -> Result<String, String> {
        do_render(
            src.as_ptr(),
            src.len(),
            vars_json.as_ptr(),
            vars_json.len(),
            false,
        )
    }

    #[test]
    fn renders_text_and_vars() {
        assert_eq!(render("Hi {{ name }}!", r#"{"name":"world"}"#).unwrap(), "Hi world!");
    }

    #[test]
    fn empty_vars() {
        assert_eq!(render("{{ 1 + 2 }}", "").unwrap(), "3");
    }

    #[test]
    fn list_var_and_filter() {
        let out = render(r#"{{ xs | join(", ") }}"#, r#"{"xs":["a","b","c"]}"#).unwrap();
        assert_eq!(out, "a, b, c");
    }

    #[test]
    fn error_is_reported_not_panic() {
        // A cross-template node is declined -> an error string, not a panic.
        let res = render("{% extends 'x' %}", "");
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("not supported"));
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(render("{{ x }}", "{not json").is_err());
    }
}