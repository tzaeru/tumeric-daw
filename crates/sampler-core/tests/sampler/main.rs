//! Tumeric Sampler's DSP measured through the public API: decoding and the real-time path. One
//! test binary, so it links once; `realtime`'s counting allocator only counts on the thread that
//! asks it to.

mod common;

mod decoding;
mod realtime;
