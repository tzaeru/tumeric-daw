//! The importer's contract table against Bit SFX: every parameter the importer writes
//! exists with the same kind, range and knob curve, so states load and automation lands where
//! it should. Run with `cargo test -p als-import --features verify-plugins`.
#![cfg(feature = "verify-bit-sfx")]

mod common;

use als_import::contract;
use common::check;

#[test]
fn bit_sfx_matches_the_contract() {
    // Parameters the importer never writes.
    check(
        contract::BIT_SFX,
        &bit_sfx::BitSfxParams::default(),
        &["norm_mode", "norm_breadth"],
    );
}
