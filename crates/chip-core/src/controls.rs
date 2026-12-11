//! The patch as the voices see it: values derived once per patch change, and smoothers for the
//! continuous ones.

use fx_core::smoothing::Smoother;

use crate::decimator::filter_factor;
use crate::envelope::CLOCK_HZ;
use crate::limits;
use crate::patch::{OSCILLATORS, Patch, SOURCES};

/// Knob moves and automation glide over this time.
const SMOOTHING_MS: f32 = 10.0;

pub(crate) struct Controls {
    /// The patch with every synced rate in Hz at the host tempo.
    pub patch: Patch,
    /// The patch as given.
    source: Patch,
    pub sample_rate: f32,
    /// The oscillators' rate.
    pub internal_rate: f32,
    /// The filters' rate.
    pub filter_rate: f32,
    /// Chip clock cycles per host sample, for the envelopes.
    pub cycles_per_sample: f64,
    /// Each oscillator's frequency as a multiple of the note's.
    pub ratios: [f32; OSCILLATORS],
    pub levels: [Smoother; OSCILLATORS],
    pub cutoff: Smoother,
    pub envelope_amount: Smoother,
    pub lfo_depth: Smoother,
    pub volume: Smoother,
    pub velocity: Smoother,
    pub q: f32,
    /// The filter outputs' weights: low, band, high.
    pub mix: [f32; 3],
    /// Whether any enabled oscillator goes through the filter.
    pub any_filtered: bool,
    /// The oscillators that need to run: those heard, and those an oscillator that is heard
    /// takes sync or ring modulation from.
    pub running: [bool; OSCILLATORS],
    /// Pitch bend as a frequency factor.
    pub bend: f32,
    pub tempo_bpm: f32,
}

impl Controls {
    pub fn new(sample_rate: f32, oversampling: usize) -> Self {
        let patch = Patch::default();
        let smoother =
            |value| Smoother::new(value, sample_rate).with_time(SMOOTHING_MS, sample_rate);
        let mut controls = Self {
            patch,
            source: patch,
            sample_rate,
            internal_rate: sample_rate * oversampling as f32,
            filter_rate: sample_rate * filter_factor(oversampling, sample_rate) as f32,
            cycles_per_sample: CLOCK_HZ / sample_rate as f64,
            ratios: [1.0; OSCILLATORS],
            levels: [smoother(0.0); OSCILLATORS],
            cutoff: smoother(0.0),
            envelope_amount: smoother(0.0),
            lfo_depth: smoother(0.0),
            volume: smoother(0.0),
            velocity: smoother(0.0),
            q: 0.707,
            mix: [0.0; 3],
            any_filtered: false,
            running: [true; OSCILLATORS],
            bend: 1.0,
            tempo_bpm: 120.0,
        };
        controls.apply(&patch, true);
        controls
    }

    /// `patch` must be sanitized.
    pub fn apply(&mut self, patch: &Patch, snap: bool) {
        self.source = *patch;
        self.patch = self.timed(patch);
        for (i, oscillator) in patch.oscillators.iter().enumerate() {
            let semitones = oscillator.coarse_semitones as f32 + oscillator.fine_cents / 100.0;
            self.ratios[i] = (semitones / 12.0).exp2();
            self.levels[i].set(oscillator.level, snap);
        }
        let filter = &patch.filter;
        self.cutoff.set(filter.cutoff, snap);
        self.envelope_amount.set(filter.envelope_amount, snap);
        self.lfo_depth.set(filter.lfo_depth, snap);
        self.volume.set(patch.output.volume, snap);
        self.velocity.set(patch.output.velocity, snap);
        self.q = filter.model.q(filter.resonance);
        self.mix = crate::filter::Modes {
            low: filter.low_pass,
            band: filter.band_pass,
            high: filter.high_pass,
        }
        .weights();
        self.any_filtered = patch
            .oscillators
            .iter()
            .any(|oscillator| oscillator.enabled && oscillator.filtered);
        let oscillators = &patch.oscillators;
        self.running = std::array::from_fn(|i| {
            oscillators[i].enabled
                || (0..OSCILLATORS).any(|j| {
                    let target = &oscillators[j];
                    SOURCES[j] == i && target.enabled && (target.sync || target.ring)
                })
        });
    }

    /// `amount` is -1..1 of the bend range.
    pub fn set_pitch_bend(&mut self, amount: f32) {
        let amount = if amount.is_nan() { 0.0 } else { amount };
        let semitones = amount.clamp(-1.0, 1.0) * limits::PITCH_BEND_SEMITONES;
        self.bend = (semitones / 12.0).exp2();
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() {
            let bpm = limits::TEMPO_BPM.clamp(bpm);
            if bpm != self.tempo_bpm {
                self.tempo_bpm = bpm;
                self.patch = self.timed(&self.source);
            }
        }
    }

    /// `patch` with the synced filter LFO, pulse-width sweep and vibrato rates in Hz at the
    /// host tempo, held to the free rates' ranges.
    fn timed(&self, patch: &Patch) -> Patch {
        let hz = |beats: f32, range: limits::Range| range.clamp(self.tempo_bpm / 60.0 / beats);
        let mut timed = *patch;
        let filter = &mut timed.filter;
        if filter.lfo_sync {
            filter.lfo_hz = hz(filter.lfo_beats, limits::LFO_HZ);
        }
        let sweep = &mut timed.tricks.sweep;
        if sweep.sync {
            sweep.hz = hz(sweep.beats, limits::SWEEP_HZ);
        }
        let vibrato = &mut timed.tricks.vibrato;
        if vibrato.sync {
            vibrato.hz = hz(vibrato.beats, limits::VIBRATO_HZ);
        }
        timed
    }

    #[inline]
    pub fn advance(&mut self) {
        for level in &mut self.levels {
            level.next();
        }
        self.cutoff.next();
        self.envelope_amount.next();
        self.lfo_depth.next();
        self.volume.next();
        self.velocity.next();
    }
}
