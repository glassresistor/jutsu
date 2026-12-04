//! Native-host benchmark for the pure-Rust evaluator (`rust_eval::render`),
//! isolating the E5 tree-walker from any JS/WASM layer.  Times full
//! tokenize+parse+evaluate per call (the standalone engine's mode) on the same
//! templates the Python/Node benchmarks use.
//!
//!     cargo run --release --no-default-features --example bench_render [N]

use std::collections::HashMap;
use std::time::Instant;

use _jutsu::rust_eval::render;
use _jutsu::values::RValue;

const EXPR: &str = "{{ a ~ b }}";
const STMT: &str = concat!(
    "{% set x = 'X' %}{% for i in [1,2,3] %}",
    "{% if i % 2 %}odd {{ i }}{% else %}even {{ i }}{% endif %}",
    "{% endfor %}|{{ x }}|",
);

fn bench(src: &str, vars: &HashMap<String, RValue>, n: usize) -> f64 {
    for _ in 0..200 { let _ = render(src, vars, false).unwrap(); }
    let t0 = Instant::now();
    for _ in 0..n { let _ = render(src, vars, false).unwrap(); }
    t0.elapsed().as_secs_f64() / n as f64 * 1e6
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(20000);
    let mut expr_vars: HashMap<String, RValue> = HashMap::new();
    expr_vars.insert("a".to_string(), RValue::Str("a".into()));
    expr_vars.insert("b".to_string(), RValue::Str("b".into()));
    let empty: HashMap<String, RValue> = HashMap::new();

    assert_eq!(render(EXPR, &expr_vars, false).unwrap(), "ab");
    assert!(render(STMT, &empty, false).unwrap().contains("odd"));

    let e = bench(EXPR, &expr_vars, n);
    let s = bench(STMT, &empty, n);
    println!("{{\"engine\":\"rust-native-pure\",\"n\":{},\"expr_us\":{:.4},\"stmt_us\":{:.4}}}", n, e, s);
}