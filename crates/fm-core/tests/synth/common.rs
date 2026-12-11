//! Rendering and measuring helpers shared by the integration tests.

use fm_core::{EnvelopePatch, ModDepths, OperatorPatch, Patch, PitchMode, Synth, Waveform};

pub const SR: f32 = 48_000.0;
/// Render in blocks like a host would.
const BLOCK: usize = 64;

/// The init patch reduced to a bare sine carrier on chain 1: Mod A off, near-instant envelopes
/// with full sustain, velocity ignored and the master at unity.
pub fn sine_patch() -> Patch {
    let mut patch = Patch::default();
    let chain = &mut patch.chains[0];
    chain.mod_a.enabled = false;
    chain.carrier.velocity_sensitivity = 0.0;
    for operator in chain.operators_mut() {
        operator.envelope = EnvelopePatch {
            attack: 0.001,
            decay: 0.0,
            sustain: 1.0,
            release: 0.01,
        };
    }
    patch.mixer.master_gain = 1.0;
    patch
}

pub fn ratio(coarse: u8, fine: f32) -> impl Fn(&mut OperatorPatch) {
    move |operator| {
        operator.pitch_mode = PitchMode::Ratio;
        operator.coarse = coarse;
        operator.fine = fine;
    }
}

pub fn fixed(hz: f32) -> impl Fn(&mut OperatorPatch) {
    move |operator| {
        operator.pitch_mode = PitchMode::Fixed;
        operator.fixed_hz = hz;
    }
}

/// The shape that gives a pulse of `width` (0.5 at shape 0 down to 0.01 at shape 1, exponentially).
pub fn shape_for_pulse_width(width: f32) -> f32 {
    (width / 0.5).ln() / (0.01f32 / 0.5).ln()
}

/// A modulator that outputs a constant +1 for its first ten seconds: a 0.05 Hz square.
pub fn constant_modulator(operator: &mut OperatorPatch) {
    fixed(0.05)(operator);
    operator.waveform = Waveform::Square;
    operator.shape = 0.0;
}

pub fn depths(phase: f32, frequency: f32, amplitude: f32, shape: f32) -> ModDepths {
    ModDepths {
        phase,
        frequency,
        amplitude,
        shape,
    }
}

pub struct Take {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Take {
    /// (left + right) / √2: a centred chain reads at its own level.
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(l, r)| (l + r) * std::f32::consts::FRAC_1_SQRT_2)
            .collect()
    }
}

pub fn render(synth: &mut Synth, seconds: f32) -> Take {
    let len = (seconds * synth.sample_rate()).round() as usize;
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

pub fn synth_with(patch: &Patch, sample_rate: f32) -> Synth {
    let mut synth = Synth::new(sample_rate);
    synth.set_patch(patch);
    synth
}

/// Holds `key` at full velocity for the whole take.
pub fn play_take(patch: &Patch, sample_rate: f32, key: u8, seconds: f32) -> Take {
    let mut synth = synth_with(patch, sample_rate);
    synth.note_on(key, 1.0);
    render(&mut synth, seconds)
}

/// `play_take`'s mono mix.
pub fn play_note(patch: &Patch, sample_rate: f32, key: u8, seconds: f32) -> Vec<f32> {
    play_take(patch, sample_rate, key, seconds).mono()
}

/// One second starting at 0.1 s, past the attack: 1 Hz FFT bins.
pub fn steady(signal: &[f32], sample_rate: f32) -> &[f32] {
    let start = (0.1 * sample_rate) as usize;
    &signal[start..start + sample_rate as usize]
}

pub fn steady_spectrum(signal: &[f32], sample_rate: f32) -> analysis::Spectrum {
    analysis::spectrum(steady(signal, sample_rate), sample_rate)
}

pub fn seconds_to_samples(seconds: f32, sample_rate: f32) -> usize {
    (seconds * sample_rate).round() as usize
}

pub fn assert_close(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} is not within {tolerance} of {expected}"
    );
}

/// Bessel sidebands Jₙ(β) at `carrier_hz` ± n · `spacing_hz`, n up to `orders`.
pub fn sidebands(carrier_hz: f32, spacing_hz: f32, beta: f64, orders: i32) -> Vec<(f32, f32)> {
    (-orders..=orders)
        .map(|n| {
            let hz = carrier_hz + n as f32 * spacing_hz;
            (hz, analysis::bessel_j(n, beta).abs() as f32)
        })
        .collect()
}

/// Checks the magnitude at each `(hz, expected)` partial.
pub fn assert_partials(
    spectrum: &analysis::Spectrum,
    partials: &[(f32, f32)],
    tolerance: f32,
    what: &str,
) {
    for &(hz, expected) in partials {
        let measured = spectrum.magnitude_at(hz);
        assert_close(measured, expected, tolerance, &format!("{what}, {hz} Hz"));
    }
}

/// Peak level per window of `window_seconds`.
pub fn envelope(signal: &[f32], sample_rate: f32, window_seconds: f32) -> Vec<f32> {
    let window = seconds_to_samples(window_seconds, sample_rate).max(1);
    signal.chunks(window).map(analysis::peak).collect()
}
