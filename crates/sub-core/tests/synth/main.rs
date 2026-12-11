//! Tumeric Sub measured through the public API: robustness and the real-time path. Note handling
//! (poly, mono, legato, glide, the pedal) is fm-core's and tested there. One test binary, so it
//! links once; `realtime`'s counting allocator only counts on the thread that asks it to.

mod common;

mod realtime;
mod robustness;
