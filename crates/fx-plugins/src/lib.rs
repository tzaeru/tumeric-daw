//! Tumeric Effects: one CLAP bundle with several effect plugins around `fx-core`.
//!
//! Each effect module implements [`framework::Effect`] and names its plugin type
//! (`pub type FilterPlugin = EffectPlugin<FilterEffect>`); the generic wrapper does the rest.
//! To add an effect: write its module, add `pub mod` below and one line to the export list.

pub mod framework;

pub mod ambience;
pub mod chorus;
pub mod compressor;
pub mod delay;
pub mod drive;
pub mod ducker;
pub mod eq;
pub mod filter;
pub mod pitch;
pub mod reverb;
pub mod tape;
pub mod tremolo;
pub mod utility;
pub mod vintage_reverb;
pub mod voice;

use nih_plug::prelude::*;

/// `nih_export_clap!` with a trailing comma allowed, so every plugin is one line; the `vst3`
/// feature exports the same list as VST3 too.
macro_rules! export_plugins {
    ($($plugin:ty),+ $(,)?) => {
        nih_export_clap!($($plugin),+);
        #[cfg(feature = "vst3")]
        nih_export_vst3!($($plugin),+);
    };
}

export_plugins!(
    filter::FilterPlugin,
    delay::DelayPlugin,
    reverb::ReverbPlugin,
    chorus::ChorusPlugin,
    drive::DrivePlugin,
    compressor::CompressorPlugin,
    eq::EqPlugin,
    utility::UtilityPlugin,
    pitch::PitchPlugin,
    vintage_reverb::VintageReverbPlugin,
    ambience::AmbiencePlugin,
    tremolo::TremoloPlugin,
    tape::TapePlugin,
    ducker::DuckerPlugin,
    voice::VoicePlugin,
);
