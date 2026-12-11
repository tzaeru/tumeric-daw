//! Tumeric Hybrid: the harmonics FM ratios give (measured against what the Harmony readout
//! says), filter FM against a still cutoff, the unison copies, and the editor. Everything plays
//! through `hybrid_core::Synth`.

use std::io;

use analysis::{key_hz, to_db};
use hybrid_synth::hybrid_core::harmony::fm_partials;
use hybrid_synth::hybrid_core::{
    EnvelopePatch, FilterRoute, ModDepths, Patch, PitchMode, Synth, Waveform,
};
use hybrid_synth::{HybridParams, editor, presets};

use crate::chart::{Axis, Frame, Svg, db_ticks, harmonic_ticks};
use crate::instrument::{self, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, harmonic_levels, magnitude_at, window};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("hybrid-fm-harmonics.svg", fm_harmonics())?;
    out.svg("hybrid-filter-fm.svg", filter_fm())?;
    out.svg("hybrid-unison.svg", unison())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        HybridParams::with_defaults(&presets::patch(preset))
    })?;
    out.screenshot("hybrid-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Shows the most at work: two chains through one filter, filter FM, phase modulation, drive,
/// glide and the LFO.
const SCREENSHOT_PRESET: &str = "Growling Bass";

const GATE: EnvelopePatch = EnvelopePatch {
    attack: 0.001,
    decay: 0.0,
    sustain: 1.0,
    release: 0.01,
};

/// Osc 1 alone, straight out, velocity ignored, gate envelopes, the master at unity.
fn plain(waveform: Waveform) -> Patch {
    let mut patch = Patch::default();
    let chain = &mut patch.chains[0];
    chain.route = FilterRoute::Direct;
    chain.osc.operator.waveform = waveform;
    for operator in [&mut chain.osc.operator, &mut chain.modulator.operator] {
        operator.envelope = GATE;
        operator.velocity_sensitivity = 0.0;
    }
    patch.master_gain = 1.0;
    patch
}

/// Holds `key` for `seconds` and returns the mono mix (L + R) / √2, so a centred chain reads at
/// its own level.
fn play(patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    let notes = [(key, 1.0, 0.0, f32::INFINITY)];
    let stereo = instrument::play(&mut synth, &notes, seconds, Some(64));
    mix(stereo, std::f32::consts::FRAC_1_SQRT_2)
}

/// The steady part of a note: one second from 0.1 s.
fn steady(signal: &[f32]) -> &[f32] {
    window(signal, 0.1, 1.0)
}

/// A sine Osc phase-modulated at depth 1.5 by a sine Mod at three ratios: the harmonics
/// measured, and marks where `harmony::fm_partials` says partials go.
fn fm_harmonics() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Harmonics of FM at three ratios, measured against the Harmony readout's prediction",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("output", "measured, A2, Phase 1.5"),
            ("input", "where the readout says partials go"),
        ],
    );
    let width = 190.0;
    for (index, (title, modulator)) in [("1:1", 1u8), ("1:2", 2), ("1:3", 3)]
        .into_iter()
        .enumerate()
    {
        let mut patch = plain(Waveform::Sine);
        let chain = &mut patch.chains[0];
        chain.modulator.enabled = true;
        chain.modulator.operator.pitch_mode = PitchMode::Ratio;
        chain.modulator.operator.coarse = modulator;
        chain.osc.depths = ModDepths {
            phase: 1.5,
            ..ModDepths::default()
        };
        let signal = play(&patch, 45, 1.2);
        let measured = harmonic_levels(steady(&signal), 110.0, 12);
        let predicted: Vec<(f32, f32)> = fm_partials(1.0, modulator as f32)
            .harmonics(12)
            .into_iter()
            .map(|k| (k as f32, -60.0))
            .collect();
        let frame = Frame::new(56.0 + index as f32 * (width + 40.0), 62.0, width, 130.0);
        let x = Axis::linear(0.4, 12.6)
            .ticks(harmonic_ticks(12, 4))
            .title("harmonic");
        let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.stems_from(-60.0, &measured, "output");
        plot.marks(&predicted, "input", 6.0);
        plot.dots(measured.iter().copied(), "output", 2.5);
    }
    svg
}

/// A saw through a resonant 24 dB low-pass at twice the note, still and with its cutoff
/// moved three octaves either way by a Mod at the note's frequency.
fn filter_fm() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Harmonics of a saw through a low-pass, with the cutoff still and with filter FM",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("input", "cutoff still at 2× the note"),
            ("output", "filter FM: Mod 1 at 1×, Cutoff depth 3 oct"),
        ],
    );
    let mut patch = plain(Waveform::Saw);
    patch.chains[0].route = FilterRoute::Filter1;
    patch.chains[0].modulator.enabled = true;
    patch.chains[0].osc.depths = ModDepths::default();
    let filter = &mut patch.filters[0];
    filter.ratio = 2.0;
    filter.resonance = 0.6;
    filter.cutoff_depth = 3.0;
    let mut still = patch;
    still.filters[0].sources = [false; 3];
    patch.filters[0].sources = [true, false, false];
    let frame = Frame::new(56.0, 62.0, 620.0, 130.0);
    let x = Axis::linear(0.4, 32.6)
        .ticks(harmonic_ticks(32, 4))
        .title("harmonic of A2");
    let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
    let mut plot = svg.plot(frame, x, y);
    for (patch, class, offset) in [(still, "input", -0.15), (patch, "output", 0.15)] {
        let levels = harmonic_levels(steady(&play(&patch, 45, 1.2)), 110.0, 32);
        for &(n, db) in &levels {
            plot.line([(n + offset, -60.0), (n + offset, db)], class);
        }
    }
    svg
}

/// One, three and seven copies of a sine on A4 with 60 cents of detune: where the copies land.
fn unison() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "The spectrum around A4 for one, three and seven unison copies 60 cents wide",
    );
    svg.legend(
        56.0,
        22.0,
        &[("r0", "1 copy"), ("r1", "3 copies"), ("r3", "7 copies")],
    );
    let frame = Frame::new(56.0, 62.0, 620.0, 130.0);
    let x = Axis::linear(-40.0, 40.0)
        .ticks([
            (-40.0, "-40"),
            (-30.0, "-30"),
            (-15.0, ""),
            (0.0, "0"),
            (15.0, ""),
            (30.0, "30"),
            (40.0, "40"),
        ])
        .title("cents from A4");
    let y = Axis::linear(-40.0, 0.0).ticks(db_ticks(&[-40.0, -20.0, 0.0]));
    let mut plot = svg.plot(frame, x, y);
    let note = key_hz(69.0);
    for (voices, class) in [(1u8, "r0"), (3, "r1"), (7, "r3")] {
        let mut patch = plain(Waveform::Sine);
        let unison = &mut patch.chains[0].osc.unison;
        unison.voices = voices;
        unison.detune_cents = 60.0;
        unison.width = 0.0;
        // Four seconds for a resolution finer than the copies' spacing.
        let signal = play(&patch, 69, 4.2);
        let held = &signal[(0.1 * SR) as usize..(4.1 * SR) as usize];
        let points: Vec<(f32, f32)> = (-160..=160)
            .map(|step| {
                let cents = step as f32 / 4.0;
                let hz = note * (cents / 1200.0).exp2();
                let level = to_db(magnitude_at(held, hz as f64) as f32).max(-40.0);
                (cents, level)
            })
            .collect();
        plot.line(points, class);
    }
    svg
}
