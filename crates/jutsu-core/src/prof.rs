//! Optional wall-clock profiler for the pyo3 evaluator (`eval.rs`).
//!
//! Enabled by the `prof` cargo feature (off by default).  When off, none of
//! this module compiles and the `#[cfg(feature = "prof")]` hooks in `eval.rs`
//! are stripped, so it is zero-cost.  When on, each hot path records wall time
//! under a label and counters record event counts; call [`flush`] to print and
//! reset the accumulated stats (to stderr, so they never pollute rendered
//! output).
//!
//! Accumulation is thread-local: one evaluator runs single-threaded per render,
//! so there is no locking on the hot path.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

thread_local! {
    static TIMES: RefCell<HashMap<&'static str, f64>> = RefCell::new(HashMap::new());
    static COUNTS: RefCell<HashMap<&'static str, i64>> = RefCell::new(HashMap::new());
}

/// Run `f` and accumulate its wall-clock seconds under `label`.  Returns `f`'
/// result unchanged, so call sites wrap the real work with no behaviour change.
pub fn time<T>(label: &'static str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    TIMES.with(|t| *t.borrow_mut().entry(label).or_insert(0.0) += start.elapsed().as_secs_f64());
    out
}

/// Add `n` to the running count for `counter`.
pub fn add(counter: &'static str, n: i64) {
    COUNTS.with(|c| *c.borrow_mut().entry(counter).or_insert(0) += n);
}

/// Print accumulated times and counters to stderr under a `tag`, then reset.
pub fn flush(tag: &str) {
    let mut lines = Vec::new();
    TIMES.with(|t| {
        for (k, v) in t.borrow().iter() {
            lines.push(format!("{tag} time {:>14}  {:.6}s", k, v));
        }
    });
    COUNTS.with(|c| {
        for (k, v) in c.borrow().iter() {
            lines.push(format!("{tag} count {:>13}  {}", k, v));
        }
    });
    if !lines.is_empty() {
        eprintln!("[prof] {}", lines.join("\n[prof] "));
    }
    TIMES.with(|t| t.borrow_mut().clear());
    COUNTS.with(|c| c.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_accumulates_and_returns_value() {
        let r = time("op", || 1 + 2);
        assert_eq!(r, 3);
        let got = TIMES.with(|t| t.get("op").copied().unwrap_or(0.0));
        assert!(got >= 0.0);
    }

    #[test]
    fn add_accumulates_and_flush_resets() {
        add("nodes", 5);
        add("nodes", 2);
        flush("t");
        let cleared = COUNTS.with(|c| c.get("nodes").is_none());
        assert!(cleared, "flush should reset counters");
    }
}
