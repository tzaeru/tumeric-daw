//! Vintage: the era's converter on the synth's output, faded in by one amount.
//!
//! Three stages in the order a late-80s module had them:
//! 1. [`InternalRate`]: the signal is taken at a lower internal rate, from 48 kHz (or the host's
//!    rate, if lower) at amount 0 down to `VINTAGE_RATE_HZ` (32 kHz) at 1, so the amount means
//!    the same at every host rate. Nothing filters it first, so content above the internal
//!    Nyquist frequency folds back as on a synth that computed at 32 kHz.
//! 2. [`Quantizer`]: each internal sample is rounded to fewer bits, 16 just above amount 0 down
//!    to 12 at 1, without dither, as the DAC would.
//! 3. Back at the host's rate, the internal samples are interpolated without images and
//!    filtered by [`ReconstructionFilter`], a 12 dB/octave Butterworth low-pass from 20 kHz
//!    down to 10 kHz: the analog output stage.
//!
//! Both conversions read past the sample they make, so the converted signal runs
//! [`Vintage::latency`] samples behind the input (23 at 48 kHz, half a millisecond). The
//! unconverted signal is the input delayed by the same whole number of samples, read straight
//! from its history: at amount 0 the output is the input exactly, that much later, whatever
//! the amount was before. The converted signal crossfades in over the first 5 % of the amount.
//!
//! After enough silence that every stage holds only zeros, the converter outputs zeros without
//! running until the input sounds again.

use fx_core::smoothing::Smoother;
use fx_core::svf::{Svf, SvfCoefficients};

use crate::interpolation::{self, Interpolator, LOOKAHEAD};
use crate::limits;

/// The amount over which the converted signal crossfades in from the exact one.
const FADE_IN: f32 = 0.05;
/// The internal rate at amount 0 (or the host's rate, if lower).
const TOP_RATE_HZ: f32 = 48_000.0;

/// The converter for a stereo output.
pub struct Vintage {
    sample_rate: f32,
    amount: Smoother,
    /// The amount the stage settings were derived for.
    derived_for: f32,
    rate: InternalRate,
    quantizer: Quantizer,
    filter: ReconstructionFilter,
    /// Frames of exact silence in a row, and how many it takes until every stage is silent.
    quiet: u32,
    quiet_after: u32,
}

impl Vintage {
    pub fn new(sample_rate: f32) -> Self {
        let rate = InternalRate::new(Self::rate_hz(0.0, sample_rate), sample_rate);
        Self {
            sample_rate,
            amount: Smoother::new(0.0, sample_rate).with_time(10.0, sample_rate),
            derived_for: 0.0,
            quiet_after: rate.memory() as u32,
            rate,
            quantizer: Quantizer::new(Self::bits(0.0)),
            filter: ReconstructionFilter::new(Self::cutoff_hz(0.0), sample_rate),
            quiet: 0,
        }
    }

    /// `amount` 0..1 glides there unless `snap`.
    pub fn set_amount(&mut self, amount: f32, snap: bool) {
        self.amount.set(limits::VINTAGE.clamp(amount), snap);
    }

    /// How many samples the output runs behind the input, at every amount.
    pub fn latency(sample_rate: f32) -> usize {
        InternalRate::delay_for(sample_rate)
    }

    /// The internal rate in hertz at `amount`: from 48 kHz down to 32 kHz, never above the
    /// host's rate.
    pub fn rate_hz(amount: f32, sample_rate: f32) -> f32 {
        let top = TOP_RATE_HZ.min(sample_rate);
        let bottom = limits::VINTAGE_RATE_HZ.min(sample_rate);
        top + (bottom - top) * amount
    }

    /// The converter resolution at `amount`.
    pub fn bits(amount: f32) -> f32 {
        let bits = limits::VINTAGE_BITS;
        bits.max + (bits.min - bits.max) * amount
    }

    /// The output low-pass cutoff at `amount`, falling evenly in octaves.
    pub fn cutoff_hz(amount: f32) -> f32 {
        let cutoff = limits::VINTAGE_CUTOFF_HZ;
        cutoff.max * (cutoff.min / cutoff.max).powf(amount)
    }

    /// Whether the input has been silent long enough that the output is silent too, so the
    /// caller may skip `process` while the input stays silent.
    pub fn is_quiet(&self) -> bool {
        self.quiet >= self.quiet_after
    }

    /// Every stage runs at every amount, so bringing the amount in finds them warm.
    pub fn process(&mut self, frame: [f32; 2]) -> [f32; 2] {
        if frame == [0.0; 2] {
            if self.is_quiet() {
                self.amount.snap(self.amount.target());
                return [0.0; 2];
            }
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        let amount = self.amount.next();
        if amount != self.derived_for {
            self.derived_for = amount;
            let sample_rate = self.sample_rate;
            self.rate
                .set_rate(Self::rate_hz(amount, sample_rate), sample_rate);
            self.quantizer = Quantizer::new(Self::bits(amount));
            self.filter.set_cutoff(Self::cutoff_hz(amount), sample_rate);
        }
        let quantizer = self.quantizer;
        let [exact, joined] = self.rate.process(frame, |sample| quantizer.process(sample));
        let converted = self.filter.process(joined);
        let wet = (amount / FADE_IN).min(1.0);
        if wet <= 0.0 {
            exact
        } else {
            [0, 1].map(|channel| exact[channel] + wet * (converted[channel] - exact[channel]))
        }
    }
}

/// Input samples kept per channel: the delay plus the sinc's reach, at host rates up to 26
/// times the 32 kHz internal rate (832 kHz).
const INPUT_HISTORY: usize = 256;
/// Internal samples kept per channel.
const INTERNAL_HISTORY: usize = 64;

/// The latest `N` samples of one signal, readable as one slice, oldest first: each sample is
/// written twice, `N` apart.
#[derive(Clone, Copy, Debug)]
struct Stream<const N: usize, const TWICE: usize> {
    samples: [f32; TWICE],
    next: usize,
}

impl<const N: usize, const TWICE: usize> Stream<N, TWICE> {
    const SILENT: Self = Self {
        samples: [0.0; TWICE],
        next: 0,
    };

    fn push(&mut self, sample: f32) {
        self.samples[self.next] = sample;
        self.samples[self.next + N] = sample;
        self.next = (self.next + 1) % N;
    }

    /// The newest sample last.
    fn window(&self) -> &[f32] {
        &self.samples[self.next..self.next + N]
    }
}

type InputStream = Stream<INPUT_HISTORY, { 2 * INPUT_HISTORY }>;
type InternalStream = Stream<INTERNAL_HISTORY, { 2 * INTERNAL_HISTORY }>;

/// A signal taken at a lower internal rate and brought back to the host's rate.
///
/// Each internal sample is read from the input with a windowed sinc as soon as the input up to
/// the sinc's reach past it has arrived. Nothing filters the input first, so content above the
/// internal Nyquist frequency folds back. The output, a fixed delay behind the input, is read
/// from the internal samples with the same sinc, which leaves no images of the internal rate.
#[derive(Clone, Copy, Debug)]
pub struct InternalRate {
    /// Host samples per internal sample, between 1 and `max_period`.
    period: f64,
    max_period: f64,
    delay: usize,
    /// When the next internal sample is due, in host samples from the newest input.
    next_tick: f64,
    inputs: [InputStream; 2],
    /// The internal samples per channel, as `convert` changed them.
    internal: [InternalStream; 2],
    /// The internal samples' times from the newest input, by count modulo the history.
    times: [f64; INTERNAL_HISTORY],
    /// Internal samples made so far, and the count of the newest one at or before the output
    /// time.
    made: u64,
    cursor: u64,
    interpolator: &'static Interpolator,
}

impl InternalRate {
    pub fn new(rate_hz: f32, sample_rate: f32) -> Self {
        let max_period = Self::max_period(sample_rate);
        // As if the internal rate had always been the slowest: oldest first.
        let mut times = [0.0; INTERNAL_HISTORY];
        for (index, time) in times.iter_mut().enumerate() {
            let age = (INTERNAL_HISTORY - 1 - index) as f64;
            *time = -(LOOKAHEAD as f64) - 1.0 - age * max_period;
        }
        let mut rate = Self {
            period: max_period,
            max_period,
            delay: Self::delay_for(sample_rate),
            next_tick: -(LOOKAHEAD as f64),
            inputs: [InputStream::SILENT; 2],
            internal: [InternalStream::SILENT; 2],
            times,
            made: INTERNAL_HISTORY as u64,
            cursor: 0,
            interpolator: interpolation::shared(),
        };
        rate.set_rate(rate_hz, sample_rate);
        rate
    }

    /// Host samples per internal sample at the lowest internal rate, limited to what the
    /// input history can serve.
    fn max_period(sample_rate: f32) -> f64 {
        let lookahead = LOOKAHEAD as f64;
        let most = (INPUT_HISTORY as f64 - 2.0 * lookahead - 2.0) / (lookahead + 1.0);
        (sample_rate as f64 / limits::VINTAGE_RATE_HZ as f64).clamp(1.0, most)
    }

    /// An internal sample is read once the input reaches `LOOKAHEAD` past it; the output needs
    /// the internal samples up to `LOOKAHEAD` past it, one internal period apart.
    fn delay_for(sample_rate: f32) -> usize {
        let lookahead = LOOKAHEAD as f64;
        (lookahead + (lookahead + 1.0) * Self::max_period(sample_rate)).ceil() as usize + 1
    }

    /// Host samples the stages take to forget the input: after this much silence they hold
    /// only zeros.
    fn memory(&self) -> usize {
        // The input history, the internal history at the slowest rate, and the output filter's
        // tail down to its flush.
        INPUT_HISTORY + (INTERNAL_HISTORY as f64 * self.max_period).ceil() as usize + 2048
    }

    /// The internal rate, between 32 kHz and the host's rate.
    pub fn set_rate(&mut self, rate_hz: f32, sample_rate: f32) {
        let period = sample_rate as f64 / rate_hz as f64;
        self.period = period.clamp(1.0, self.max_period);
    }

    fn time(&self, count: u64) -> f64 {
        self.times[(count % INTERNAL_HISTORY as u64) as usize]
    }

    /// Takes the next input frame and returns the output `delay` samples behind it twice: the
    /// input itself, and the input through the internal rate as `convert` changes each internal
    /// sample.
    pub fn process(&mut self, frame: [f32; 2], convert: impl Fn(f32) -> f32) -> [[f32; 2]; 2] {
        for (input, sample) in self.inputs.iter_mut().zip(frame) {
            input.push(sample);
        }
        self.next_tick -= 1.0;
        for time in &mut self.times {
            *time -= 1.0;
        }
        let newest_input = (INPUT_HISTORY - 1) as f64;
        while self.next_tick <= -(LOOKAHEAD as f64) {
            for (input, internal) in self.inputs.iter().zip(&mut self.internal) {
                let sample =
                    self.interpolator
                        .read(input.window(), newest_input + self.next_tick, false);
                internal.push(convert(sample));
            }
            self.times[(self.made % INTERNAL_HISTORY as u64) as usize] = self.next_tick;
            self.made += 1;
            self.next_tick += self.period;
        }

        let at = -(self.delay as f64);
        let oldest_kept = self.made - INTERNAL_HISTORY as u64;
        self.cursor = self.cursor.max(oldest_kept);
        while self.cursor + 1 < self.made && self.time(self.cursor + 1) <= at {
            self.cursor += 1;
        }
        let (before, after) = (self.time(self.cursor), self.time(self.cursor + 1));
        let fraction = if self.cursor + 1 < self.made && after > before {
            ((at - before) / (after - before)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let position = (INTERNAL_HISTORY as u64 - (self.made - self.cursor)) as f64 + fraction;
        let exact_index = INPUT_HISTORY - 1 - self.delay;
        let exact = [0, 1].map(|channel| self.inputs[channel].window()[exact_index]);
        let converted = [0, 1].map(|channel| {
            self.interpolator
                .read(self.internal[channel].window(), position, false)
        });
        [exact, converted]
    }
}

/// Rounds to the nearest of `2^bits` levels over -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Quantizer {
    step: f32,
}

impl Quantizer {
    /// `bits` may be fractional.
    pub fn new(bits: f32) -> Self {
        Self {
            step: (1.0 - bits).exp2(),
        }
    }

    pub fn process(&self, sample: f32) -> f32 {
        (sample / self.step).round() * self.step
    }
}

/// A 12 dB/octave Butterworth low-pass per channel.
#[derive(Clone, Copy, Debug)]
pub struct ReconstructionFilter {
    coefficients: SvfCoefficients,
    filters: [Svf; 2],
}

impl ReconstructionFilter {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        Self {
            coefficients: SvfCoefficients::butterworth(cutoff_hz, sample_rate),
            filters: [Svf::default(); 2],
        }
    }

    pub fn set_cutoff(&mut self, cutoff_hz: f32, sample_rate: f32) {
        self.coefficients = SvfCoefficients::butterworth(cutoff_hz, sample_rate);
    }

    pub fn process(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let coefficients = &self.coefficients;
        [0, 1].map(|channel| {
            let filter = &mut self.filters[channel];
            let out = filter.process(frame[channel], coefficients);
            // A silent tail is flushed to zero before it turns denormal.
            if frame[channel] == 0.0 && out.low.abs() < 1e-20 && out.band.abs() < 1e-20 {
                filter.reset();
            }
            out.low
        })
    }
}
