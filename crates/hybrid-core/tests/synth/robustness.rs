//! Extreme and broken settings stay finite and bounded.

use crate::common::*;
use analysis::{all_finite, peak};
use hybrid_core::{FilterRoute, LfoWaveform, Patch, Waveform, limits};

/// Everything at its most: feedback, depths, stacks, unison, drive, resonance, filter FM and
/// every LFO depth, on all three chains.
fn everything_at_max() -> Patch {
    let mut patch = Patch::default();
    for (index, chain) in patch.chains.iter_mut().enumerate() {
        chain.enabled = true;
        chain.route = [
            FilterRoute::Filter1,
            FilterRoute::Filter2,
            FilterRoute::Direct,
        ][index];
        chain.osc.unison.voices = limits::MAX_UNISON;
        chain.osc.unison.width = 1.0;
        chain.osc.sources = [true; 3];
        chain.osc.depths.phase = limits::PHASE_DEPTH.max;
        chain.osc.depths.frequency = limits::FREQUENCY_DEPTH.max;
        chain.osc.depths.amplitude = limits::AMPLITUDE_DEPTH.max;
        chain.osc.depths.shape = limits::SHAPE_DEPTH.max;
        chain.osc.operator.feedback = limits::FEEDBACK.max;
        chain.modulator.enabled = true;
        chain.modulator.operator.feedback = limits::FEEDBACK.max;
        chain.modulator.operator.waveform = Waveform::Square;
        chain.modulator.sources = [true; 3];
        chain.modulator.stack = limits::STACK.max;
    }
    for filter in &mut patch.filters {
        filter.resonance = 1.0;
        filter.drive = 1.0;
        filter.sources = [true; 3];
        filter.cutoff_depth = limits::CUTOFF_DEPTH_OCTAVES.max;
        filter.resonance_depth = 1.0;
        filter.envelope_octaves = limits::FILTER_ENVELOPE_OCTAVES.max;
    }
    let lfo = &mut patch.voice.lfo;
    lfo.waveform = LfoWaveform::SampleHold;
    lfo.rate_hz = limits::LFO_HZ.max;
    lfo.pitch_cents = limits::LFO_PITCH_CENTS.max;
    lfo.amplitude = 1.0;
    lfo.index = 1.0;
    lfo.cutoff_octaves = limits::LFO_CUTOFF_OCTAVES.max;
    patch.master_gain = limits::MASTER_GAIN.max;
    patch
}

#[test]
fn everything_at_its_most_stays_bounded_and_nonsense_is_clamped() {
    let mut synth = synth_with(&everything_at_max());
    for key in [24, 60, 96, 127] {
        synth.note_on(key, 1.0);
    }
    let take = render(&mut synth, 1.0);
    for channel in [&take.left, &take.right] {
        assert!(all_finite(channel));
        // Full drive limits each filter's input to full scale and full resonance lifts it by
        // up to about 24×; two such filters and a direct chain per note, four notes, the
        // master at +6 dB. Anything past that would be a filter running away.
        assert!(peak(channel) < 250.0, "peak {}", peak(channel));
    }

    // NaN and out-of-range settings are clamped.
    let mut patch = everything_at_max();
    patch.filters[0].ratio = f32::NAN;
    patch.filters[1].cutoff_hz = -5.0;
    patch.chains[0].osc.unison.voices = 200;
    patch.chains[1].octave = 40;
    patch.chains[2].fine_cents = f32::INFINITY;
    patch.voice.glide = f32::NAN;
    patch.master_gain = 0.2;
    let mut synth = synth_with(&patch);
    synth.note_on(60, 1.0);
    synth.pitch_bend(f32::NAN);
    let take = render(&mut synth, 0.3);
    assert!(all_finite(&take.left) && all_finite(&take.right));
    assert!(peak(&take.left) > 0.0);
}
