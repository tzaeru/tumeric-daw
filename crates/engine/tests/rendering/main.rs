//! The engine measured on rendered audio from the `test-plugins` fixture. One test binary;
//! `realtime.rs` is its own, for its process-wide counter.

#[path = "../common/mod.rs"]
mod common;
mod effects;
mod exports;
mod latency;
mod mixing;
mod timing;
mod wiring;
