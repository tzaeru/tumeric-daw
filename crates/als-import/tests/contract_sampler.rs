//! The importer's contract table against Tumeric Sampler: every parameter the importer writes
//! exists with the same kind, range and knob curve, so states load and automation lands where
//! it should. Run with `cargo test -p als-import --features verify-plugins`.
#![cfg(feature = "verify-sampler")]

mod common;

use als_import::contract;
use common::check;

#[test]
fn sampler_matches_the_contract() {
    check(contract::SAMPLER, &sampler::SamplerParams::default(), &[]);
}
