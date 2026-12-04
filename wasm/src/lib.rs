//! WASM bindings for the jutsu template engine (pure-Rust, no pyo3).
//!
//! This crate re-exports the *same* pure-Rust core (`jutsu-core` built without
//! the `pyo3` feature) that the Python extension uses, so the browser/Node
//! target runs one engine, not a second interpreter (decision D-E6).  The
//! actual boundary is a hand-written FFI surface in [`ffi`] exposing
//! `render(source, vars) -> String`; see that module for the ABI and why it is
//! hand-written rather than wasm-bindgen-generated (no wasm-bindgen CLI / no
//! network at build time -- decision D-E1).

mod ffi;
pub use ffi::*;
