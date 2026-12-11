//! The importer's contract table against Tumeric Effects: every parameter the importer writes
//! exists with the same kind, range and knob curve, so states load and automation lands where
//! it should. Run with `cargo test -p als-import --features verify-plugins`.
#![cfg(feature = "verify-effects")]

mod common;

use als_import::contract;
use common::check;

#[test]
fn tumeric_effects_match_the_contract() {
    use fx_plugins::*;
    check(contract::FILTER, &filter::FilterParams::default(), &[]);
    check(contract::DELAY, &delay::DelayParams::default(), &[]);
    check(contract::REVERB, &reverb::ReverbParams::default(), &[]);
    check(contract::CHORUS, &chorus::ChorusParams::default(), &[]);
    check(contract::DRIVE, &drive::DriveParams::default(), &[]);
    check(
        contract::COMPRESSOR,
        &compressor::CompressorParams::default(),
        &[],
    );
    check(contract::EQ, &eq::EqParams::default(), &[]);
    check(contract::UTILITY, &utility::UtilityParams::default(), &[]);
    check(contract::PITCH, &pitch::PitchParams::default(), &[]);
}
