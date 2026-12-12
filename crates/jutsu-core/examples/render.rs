//! Minimal pure-Rust render demo (no CPython).  Run with:
//!
//!     cargo run --no-default-features -p jutsu-core --example render
//!
use std::collections::HashMap;

use _jutsu::rust_eval::render;
use _jutsu::values::RValue;

fn main() {
    let mut vars = HashMap::new();
    vars.insert("name".to_string(), RValue::Str("world".into()));
    vars.insert(
        "items".to_string(),
        RValue::List(vec![RValue::Int(1), RValue::Int(2), RValue::Int(3)]),
    );

    let out = render(
        "Hello {{ name }}!\n{% for i in items %}  - item {{ i }}\n{% endfor %}",
        &vars,
        false,
    )
    .expect("render failed");

    print!("{out}");
}
