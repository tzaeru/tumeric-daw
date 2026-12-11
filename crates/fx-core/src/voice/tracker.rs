//! Follows the pitch of one voice, after YIN (de Cheveigné and Kawahara, 2002).
//!
//! The voice is band-limited and thinned out to about 24 kHz. Every few milliseconds the last
//! stretch of it is compared with itself one lag later, for every lag a voice's cycle can last:
//! where the two match best, the lag is one cycle. The differences are divided by their running
//! mean, which keeps short lags from winning by default, and the first lag that matches well
//! enough is taken, not the best one, so that two cycles are not mistaken for one. A parabola
//! through the dip's bottom gives the cycle to a fraction of a sample.

use crate::one_pole::OnePole;
use crate::svf::{Svf, SvfCoefficients};

/// The lowest and highest pitch followed. The lowest sets how much signal a reading needs, and
/// with it the effect's latency. The highest is above a soprano's top notes: a voice above it
/// would be read as two cycles, and moving its pitch would add a note an octave down.
pub const LOWEST_HZ: f32 = 75.0;
pub const HIGHEST_HZ: f32 = 1_400.0;

/// The rate the voice is thinned out to, at most: enough to time a cycle of the highest pitch.
const ANALYSIS_RATE: f32 = 24_000.0;
const HOP_SECONDS: f32 = 0.004;
/// The band a reading is made from: below the rumble a microphone picks up, above the
/// fundamentals and first harmonics. Sibilance and hiss would only blur the match.
const BAND_HZ: (f32, f32) = (50.0, 2_000.0);
/// A lag whose normalised difference dips below this is taken as the cycle.
const DIP: f32 = 0.12;
/// How deep the dip must be for the sound to count as voiced, and to stay voiced once it is.
const VOICED_BELOW: f32 = 0.2;
const STAYS_VOICED_BELOW: f32 = 0.35;
/// Quieter than this (-60 dB) is silence, whatever its shape.
const SILENT: f32 = 0.001;
/// A cycle this many times longer or shorter than the last one is a leap: often a real one, a
/// new note, and sometimes an octave error. It is believed when the last pitch no longer fits
/// about as well ([`FAMILIAR`]; for a leap up, not [`CLEARLY`] better) and the leap shows in
/// two readings in a row.
const LEAP: f32 = 1.3;
const FAMILIAR: f32 = 0.1;
const CLEARLY: f32 = 0.05;
/// How far around the last cycle the old pitch is looked for after a leap.
const NEARBY: f32 = 1.12;

/// What the tracker heard in its latest window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    /// A pitched sound whose cycle lasts `period` samples at the full rate.
    Voiced { period: f32 },
    /// Silence, breath, consonants: nothing with a pitch.
    Unvoiced,
}

pub struct Tracker {
    /// Every this many input samples one is kept.
    thinning: usize,
    until_kept: usize,
    lowpass: Svf,
    lowpass_coefficients: SvfCoefficients,
    highpass: OnePole,
    /// The thinned signal, a ring.
    recent: Vec<f32>,
    write: usize,
    hop: usize,
    until_reading: usize,
    /// The newest stretch of `recent` in order: the longest lag, then the window compared.
    frame: Vec<f32>,
    /// The normalised difference at every lag.
    dips: Vec<f32>,
    shortest: usize,
    longest: usize,
    /// The cycle of the last voiced reading, in thinned samples.
    lag: Option<f32>,
    /// A leap seen once, waiting to be seen again.
    leap: Option<f32>,
}

impl Tracker {
    pub fn new(sample_rate: f32) -> Self {
        let thinning = (sample_rate / ANALYSIS_RATE).round().max(1.0) as usize;
        let rate = sample_rate / thinning as f32;
        let longest = (rate / LOWEST_HZ).ceil() as usize;
        let shortest = ((rate / HIGHEST_HZ).floor() as usize).max(2);
        let hop = ((rate * HOP_SECONDS).round() as usize).max(1);
        Self {
            thinning,
            until_kept: thinning,
            lowpass: Svf::default(),
            lowpass_coefficients: SvfCoefficients::butterworth(BAND_HZ.1, sample_rate),
            highpass: OnePole::new(BAND_HZ.0, sample_rate),
            recent: vec![0.0; (2 * longest + 2).next_power_of_two()],
            write: 0,
            hop,
            until_reading: hop,
            frame: vec![0.0; 2 * longest],
            dips: vec![1.0; longest + 2],
            shortest,
            longest,
            lag: None,
            leap: None,
        }
    }

    pub fn reset(&mut self) {
        self.until_kept = self.thinning;
        self.lowpass.reset();
        self.highpass.reset();
        self.recent.fill(0.0);
        self.write = 0;
        self.until_reading = self.hop;
        self.lag = None;
        self.leap = None;
    }

    /// Full-rate samples between two readings.
    pub fn hop_samples(&self) -> usize {
        self.hop * self.thinning
    }

    /// Takes one sample of the voice. Every [`hop_samples`](Self::hop_samples) it returns a
    /// reading of the stretch that just ended.
    #[inline]
    pub fn push(&mut self, sample: f32) -> Option<Reading> {
        let low = self.lowpass.process(sample, &self.lowpass_coefficients).low;
        let band = self.highpass.highpass(low);
        self.until_kept -= 1;
        if self.until_kept > 0 {
            return None;
        }
        self.until_kept = self.thinning;
        let mask = self.recent.len() - 1;
        self.recent[self.write] = band;
        self.write = (self.write + 1) & mask;
        self.until_reading -= 1;
        if self.until_reading > 0 {
            return None;
        }
        self.until_reading = self.hop;
        Some(self.read())
    }

    fn read(&mut self) -> Reading {
        let mask = self.recent.len() - 1;
        let start = self.write + self.recent.len() - self.frame.len();
        for (offset, slot) in self.frame.iter_mut().enumerate() {
            *slot = self.recent[(start + offset) & mask];
        }
        let window = &self.frame[self.longest..];
        let power = window.iter().map(|x| x * x).sum::<f32>() / window.len() as f32;
        if power < SILENT * SILENT {
            return self.unvoiced();
        }

        let mut total = 0.0;
        for lag in 1..=self.longest {
            let earlier = &self.frame[self.longest - lag..2 * self.longest - lag];
            let difference: f32 = window
                .iter()
                .zip(earlier)
                .map(|(now, then)| (now - then) * (now - then))
                .sum();
            total += difference;
            self.dips[lag] = if total > 0.0 {
                difference * lag as f32 / total
            } else {
                1.0
            };
        }

        let mut lag = self.first_dip();
        if let Some(last) = self.lag
            && leapt(lag as f32, last)
        {
            // The pitch seems to have leapt: a new note, or an octave error. A longer cycle
            // is an error if the old one still fits about as well. A shorter one always
            // leaves the old one fitting, being a whole number of the new, so it is an
            // error only if the old one fits clearly better.
            let from = ((last / NEARBY) as usize).max(self.shortest);
            let to = ((last * NEARBY).ceil() as usize).min(self.longest);
            let old = self.deepest(from, to);
            let allowance = if lag as f32 > last {
                FAMILIAR
            } else {
                -CLEARLY
            };
            if old > from && old < to && self.dips[old] < self.dips[lag] + allowance {
                lag = old;
            }
        }

        let (cycle, depth) = self.refined(lag);
        let limit = if self.lag.is_some() {
            STAYS_VOICED_BELOW
        } else {
            VOICED_BELOW
        };
        if depth >= limit {
            return self.unvoiced();
        }
        if let Some(last) = self.lag
            && leapt(cycle, last)
            && !self.leap.is_some_and(|seen| !leapt(cycle, seen))
        {
            // A real leap shows in the next reading too. Until then the last pitch stands.
            self.leap = Some(cycle);
            return Reading::Voiced {
                period: last * self.thinning as f32,
            };
        }
        self.leap = None;
        self.lag = Some(cycle);
        Reading::Voiced {
            period: cycle * self.thinning as f32,
        }
    }

    fn unvoiced(&mut self) -> Reading {
        self.lag = None;
        self.leap = None;
        Reading::Unvoiced
    }

    /// The bottom of the first dip below [`DIP`], or failing that the deepest lag of all.
    fn first_dip(&self) -> usize {
        let mut lag = self.shortest;
        while lag <= self.longest {
            if self.dips[lag] < DIP {
                while lag < self.longest && self.dips[lag + 1] < self.dips[lag] {
                    lag += 1;
                }
                return lag;
            }
            lag += 1;
        }
        self.deepest(self.shortest, self.longest)
    }

    fn deepest(&self, from: usize, to: usize) -> usize {
        (from..=to)
            .min_by(|&a, &b| self.dips[a].total_cmp(&self.dips[b]))
            .unwrap_or(from)
    }

    /// The dip's bottom between the lags, from a parabola through `lag` and its neighbours:
    /// where it is and how deep.
    fn refined(&self, lag: usize) -> (f32, f32) {
        let here = self.dips[lag];
        if lag <= 1 || lag >= self.longest {
            return (lag as f32, here);
        }
        let (before, after) = (self.dips[lag - 1], self.dips[lag + 1]);
        let curve = before - 2.0 * here + after;
        if curve <= 1e-9 {
            return (lag as f32, here);
        }
        let shift = (0.5 * (before - after) / curve).clamp(-0.5, 0.5);
        (lag as f32 + shift, here - 0.25 * (before - after) * shift)
    }
}

fn leapt(lag: f32, last: f32) -> bool {
    lag > last * LEAP || last > lag * LEAP
}
