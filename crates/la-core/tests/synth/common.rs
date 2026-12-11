//! Patches and rendering helpers shared by the tests.

use la_core::{
    AdsrPatch, PartialPatch, Patch, Source, Synth, TvaEnvelopePatch, TvaPatch, TvfPatch, Wave,
    WavePatch,
};

pub const SR: f32 = 48_000.0;
/// Render in blocks like a host would.
const BLOCK: usize = 64;

/// An organ-like envelope: near-instant attack, full sustain, a short release.
pub fn flat_envelope() -> TvaEnvelopePatch {
    TvaEnvelopePatch {
        attack: 0.001,
        decay1: 0.0,
        break_level: 1.0,
        decay2: 0.0,
        sustain: 1.0,
        release: 0.01,
    }
}

/// A partial with the filter wide open, the flat envelope, velocity ignored and centred.
fn plain_partial(wave: WavePatch) -> PartialPatch {
    PartialPatch {
        enabled: true,
        wave,
        pitch: Default::default(),
        tvf: TvfPatch {
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            key_follow: 0.0,
            velocity: 0.0,
            envelope_octaves: 0.0,
            envelope: AdsrPatch {
                attack: 0.0,
                decay: 0.0,
                sustain: 1.0,
                release: 0.0,
            },
        },
        tva: TvaPatch {
            level: 1.0,
            velocity: 0.0,
            pan: 0.0,
            envelope: flat_envelope(),
            time_key_follow: 0.0,
        },
    }
}

pub fn synth_wave(wave: Wave, pulse_width: f32) -> WavePatch {
    WavePatch {
        source: Source::Synth,
        wave,
        pulse_width,
        ..WavePatch::default()
    }
}

/// Partial 1 alone playing `wave` (the others off), at unity master volume, no Vintage.
pub fn solo(wave: WavePatch) -> Patch {
    let mut patch = Patch {
        partials: [plain_partial(wave); 4],
        ..Patch::default()
    };
    for partial in &mut patch.partials[1..] {
        partial.enabled = false;
    }
    patch.common.volume = 1.0;
    patch.common.vintage = 0.0;
    patch.common.lfo_delay = 0.0;
    patch
}

pub fn square() -> Patch {
    solo(synth_wave(Wave::Square, 0.0))
}

pub struct Take {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

pub fn synth_with(patch: &Patch) -> Synth {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    synth
}

pub fn render(synth: &mut Synth, seconds: f32) -> Take {
    let len = seconds_to_samples(seconds);
    let mut left = vec![0.0; len];
    let mut right = vec![0.0; len];
    for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
        synth.render(l, r);
    }
    Take { left, right }
}

/// Appends `seconds` of output to `take`.
pub fn render_more(synth: &mut Synth, take: &mut Take, seconds: f32) {
    let more = render(synth, seconds);
    take.left.extend(more.left);
    take.right.extend(more.right);
}

pub fn seconds_to_samples(seconds: f32) -> usize {
    (seconds * SR).round() as usize
}
