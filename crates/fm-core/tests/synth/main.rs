//! Tumeric FM's DSP measured through the public API: the modulation targets, voice handling
//! (shared with Tumeric Hybrid and Sub through `fm_core::parts`) and robustness. One test
//! binary, so it links once.

mod common;

mod modulation;
mod robustness;
mod voices;
