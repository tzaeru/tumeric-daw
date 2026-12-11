//! Tempo following without a pitch change: WSOLA (waveform-similarity overlap-add) with
//! transient takeovers.
//!
//! The output is a chain of grains that crossfade into each other with sin²/cos² (Hann)
//! curves `GRAIN_SECONDS / 2` long. Every grain reads the sample at the voice's playback speed,
//! which sets the pitch, while the *nominal* position, where the next grain should start,
//! advances at the tempo ratio, so the content runs faster or slower than the pitch implies.
//! Before a grain starts, a small search moves it up to `SEARCH_SECONDS` either way to where the
//! file best matches the continuation of the grain it fades in over (normalised
//! cross-correlation, coarse then fine), which keeps waveforms in phase across the splice.
//!
//! Plain WSOLA smears drums: slowing down repeats attacks, speeding up skips into them. So
//! when the nominal position reaches one of the sample's transients (found at load time), a
//! fresh grain takes over in `TAKEOVER_SECONDS`, starting just before the transient, and
//! plays it whole and on time. Regular grains are placed so that they never reach back into
//! that attack nor run ahead into the next one before its takeover.
//!
//! The state is a handful of numbers and the grains read straight from the sample, so a voice
//! stretches without buffers or allocation.

use std::f64::consts::FRAC_PI_2;

use crate::reader::Reader;

const GRAIN_SECONDS: f64 = 0.040;
const SEARCH_SECONDS: f64 = 0.008;
/// How fast a grain takes over at a transient...
const TAKEOVER_SECONDS: f64 = 0.003;
/// ...and how long it has played at full weight when the transient arrives.
const LEAD_SECONDS: f64 = 0.001;
/// Correlation points per candidate in the coarse and the fine search.
const COARSE_POINTS: usize = 48;
const FINE_POINTS: usize = 96;
/// The coarse search tries every `COARSE_STEP`th offset; the fine one refines around the best.
const COARSE_STEP: i64 = 3;

#[derive(Debug, Clone, Copy)]
pub struct Stretcher {
    /// Where the next grain nominally starts in the file.
    nominal: f64,
    /// The grain fading out and the one fading in (or playing alone): read positions.
    fading: Option<f64>,
    rising: Option<f64>,
    /// sin and cos of the crossfade phase, rotated each sample: the rising grain's weight is
    /// sin², the fading one's cos².
    phase: (f64, f64),
    rotation: (f64, f64),
    /// Output samples into the current crossfade, up to `hop`.
    step: u32,
    hop: u32,
    /// While above 0, the rising grain plays alone for this many more samples.
    hold: u32,
    /// A grain fading in at a transient over both of the others.
    takeover: Option<Takeover>,
    takeover_length: u32,
    /// The next transient ahead of the nominal position, once the first frame has looked.
    next_transient: Option<f64>,
    primed: bool,
    /// Whether the transients ahead were found for a looping voice.
    looping: bool,
    /// Regular grains start no earlier than this: just after the last transient.
    floor: f64,
    /// Largest offset the splice search tries, in file frames.
    search: i64,
    host_rate: f64,
}

#[derive(Debug, Clone, Copy)]
struct Takeover {
    position: f64,
    step: u32,
}

impl Stretcher {
    pub fn new(start: f64, host_rate: f32, file_rate: u32) -> Self {
        let hop = ((GRAIN_SECONDS / 2.0 * host_rate as f64).round() as u32).max(16);
        let angle = FRAC_PI_2 / hop as f64;
        Self {
            nominal: start,
            fading: None,
            rising: Some(start),
            phase: (1.0, 0.0),
            rotation: angle.sin_cos(),
            step: hop,
            hop,
            hold: hop,
            takeover: None,
            takeover_length: ((TAKEOVER_SECONDS * host_rate as f64) as u32).max(1),
            next_transient: None,
            primed: false,
            looping: false,
            floor: f64::NEG_INFINITY,
            search: ((SEARCH_SECONDS * file_rate as f64) as i64).max(1),
            host_rate: host_rate as f64,
        }
    }

    /// Whether every grain has played out.
    pub fn is_finished(&self) -> bool {
        self.fading.is_none() && self.rising.is_none() && self.takeover.is_none()
    }

    /// Whether any grain reads a position for which `test` holds.
    pub fn reads_any(&self, test: impl Fn(f64) -> bool) -> bool {
        [self.fading, self.rising, self.takeover.map(|t| t.position)]
            .into_iter()
            .flatten()
            .any(test)
    }

    /// The next output frame. `speed` is file frames per output sample within a grain (the
    /// pitch); `advance` is how far the content moves per output sample (the tempo).
    pub fn next(&mut self, reader: &Reader, speed: f64, advance: f64) -> [f32; 2] {
        if !self.primed {
            // Transients right at the start play from the first grain.
            self.next_transient = reader.transient_after(self.nominal + self.preroll(speed));
            self.primed = true;
            self.looping = reader.is_looping();
        } else if self.looping != reader.is_looping() {
            // Left the loop: the way ahead runs on to the end instead of round the loop.
            self.looping = reader.is_looping();
            if self.takeover.is_none() {
                self.next_transient = reader.transient_after(self.nominal);
            }
        }
        let out = self.mix(reader);

        let next = |p: Option<f64>| p.map(|p| reader.wrap(p + speed));
        self.fading = next(self.fading);
        self.rising = next(self.rising);
        if let Some(takeover) = &mut self.takeover {
            takeover.position = reader.wrap(takeover.position + speed);
        }
        let unwrapped = self.nominal + advance;
        self.nominal = reader.wrap(unwrapped);
        // Positions ahead were measured past the loop end: bring them round with the wrap.
        let wrapped_by = unwrapped - self.nominal;
        if wrapped_by > 0.0 {
            self.floor -= wrapped_by;
            self.next_transient = self.next_transient.map(|t| t - wrapped_by);
        }

        self.advance_grains(reader, speed, advance);
        if self.takeover.is_none() {
            self.watch_for_transient(reader, speed, advance);
        }
        out
    }

    fn mix(&self, reader: &Reader) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        let mut add = |position: Option<f64>, weight: f32| {
            if let Some(position) = position
                && weight > 0.0
            {
                let frame = reader.read(position);
                out[0] += frame[0] * weight;
                out[1] += frame[1] * weight;
            }
        };
        let rising_weight = if self.hold > 0 {
            1.0
        } else {
            (self.phase.0 * self.phase.0) as f32
        };
        let takeover_weight = self.takeover.map_or(0.0, |t| {
            let x = (FRAC_PI_2 * t.step as f64 / self.takeover_length as f64).sin();
            (x * x) as f32
        });
        let rest = 1.0 - takeover_weight;
        add(self.fading, (1.0 - rising_weight) * rest);
        add(self.rising, rising_weight * rest);
        add(self.takeover.map(|t| t.position), takeover_weight);
        out
    }

    fn advance_grains(&mut self, reader: &Reader, speed: f64, advance: f64) {
        if let Some(takeover) = &mut self.takeover {
            takeover.step += 1;
            if takeover.step >= self.takeover_length {
                self.fading = None;
                self.rising = Some(takeover.position);
                self.takeover = None;
                self.hold = self.hop;
            }
            return;
        }
        if self.hold > 0 {
            self.hold -= 1;
            if self.hold == 0 {
                self.splice(reader, speed, advance);
            }
            return;
        }
        let (sin, cos) = self.phase;
        let (r_sin, r_cos) = self.rotation;
        self.phase = (sin * r_cos + cos * r_sin, cos * r_cos - sin * r_sin);
        self.step += 1;
        if self.step >= self.hop {
            self.splice(reader, speed, advance);
        }
    }

    /// File frames covered in the time from a takeover's start to its transient, at `rate`
    /// frames per output sample: `speed` for the takeover grain, `advance` for the nominal
    /// position.
    fn preroll(&self, rate: f64) -> f64 {
        (TAKEOVER_SECONDS + LEAD_SECONDS) * self.host_rate * rate
    }

    /// Starts a takeover so that its grain plays the next transient exactly when the nominal
    /// position gets there.
    fn watch_for_transient(&mut self, reader: &Reader, speed: f64, advance: f64) {
        let Some(transient) = self.next_transient else {
            return;
        };
        if self.nominal >= transient - self.preroll(advance) {
            self.takeover = Some(Takeover {
                position: reader.wrap((transient - self.preroll(speed)).max(0.0)),
                step: 0,
            });
            self.floor = transient + self.preroll(speed);
            self.next_transient = reader.transient_after(self.floor);
        }
    }

    /// The rising grain reached full weight: it starts fading and a new one rises.
    fn splice(&mut self, reader: &Reader, speed: f64, advance: f64) {
        self.step = 0;
        self.phase = (0.0, 1.0);
        self.fading = self.rising;
        self.rising = match self.fading {
            Some(continuation) if !reader.is_past_end(self.nominal) => {
                let overlap = (self.hop as f64 * speed).max(1.0) as i64;
                let after_attack = (self.floor - self.nominal).ceil().max(-1e9) as i64;
                let low = (-self.search).max(after_attack);
                let high = self.search.min(self.latest_start(speed, advance));
                let offset = if low <= high {
                    best_offset(reader, continuation, self.nominal, overlap, low, high)
                } else {
                    // Tightly packed transients: rather repeat some of the last one's tail than
                    // play the next one early.
                    high.max(after_attack)
                };
                Some(reader.wrap((self.nominal + offset as f64).max(0.0)))
            }
            _ => None,
        };
    }

    /// The largest offset from the nominal position at which a new grain, reading at `speed`
    /// for its whole life (two hops), still reaches the next transient's preroll no sooner
    /// than the nominal position does. Slowing down, that is behind the nominal position.
    fn latest_start(&self, speed: f64, advance: f64) -> i64 {
        let Some(transient) = self.next_transient else {
            return i64::MAX;
        };
        let trigger = transient - self.preroll(advance);
        let until_takeover = ((trigger - self.nominal) / advance.max(1e-9)).max(0.0);
        let reach = speed * until_takeover.min(2.0 * self.hop as f64);
        let takeover_start = transient - self.preroll(speed);
        (takeover_start - reach - self.nominal)
            .floor()
            .clamp(-1e9, 1e9) as i64
    }
}

/// The offset from `nominal`, within `low..=high`, where `overlap` frames of the file best
/// match the ones from `continuation`.
fn best_offset(
    reader: &Reader,
    continuation: f64,
    nominal: f64,
    overlap: i64,
    low: i64,
    high: i64,
) -> i64 {
    let reference = continuation.floor() as i64;
    let candidate = nominal.floor() as i64;
    let in_range = |offset: &i64| (low..=high).contains(offset);
    let scored_with = |points| {
        let pattern = Pattern::new(reader, reference, overlap, points);
        move |offset: i64| pattern.score(reader, candidate + offset)
    };
    // Outward from the centre, so ties (silence, steady tones) keep the nominal position.
    let centre = 0.clamp(low, high);
    let outward = (COARSE_STEP..=high - low)
        .step_by(COARSE_STEP as usize)
        .flat_map(|distance| [centre + distance, centre - distance]);
    let centre = best_scoring(scored_with(COARSE_POINTS), centre, outward.filter(in_range));
    let around = (centre - COARSE_STEP + 1..centre + COARSE_STEP).filter(|&o| o != centre);
    best_scoring(scored_with(FINE_POINTS), centre, around.filter(in_range))
}

/// Whichever of `first` and `others` scores highest; the earliest tried wins a tie.
fn best_scoring(score: impl Fn(i64) -> f32, first: i64, others: impl Iterator<Item = i64>) -> i64 {
    let mut best = (first, score(first));
    for offset in others {
        let score = score(offset);
        if score > best.1 {
            best = (offset, score);
        }
    }
    best.0
}

/// Evenly spaced mono samples from the reference, kept on the stack.
struct Pattern {
    values: [f32; FINE_POINTS],
    count: usize,
    stride: i64,
}

impl Pattern {
    fn new(reader: &Reader, start: i64, overlap: i64, points: usize) -> Self {
        let stride = (overlap / points as i64).max(1);
        let count = ((overlap / stride) as usize).clamp(1, points);
        let mut values = [0.0; FINE_POINTS];
        for (k, value) in values.iter_mut().take(count).enumerate() {
            *value = reader.mono(start + k as i64 * stride);
        }
        Self {
            values,
            count,
            stride,
        }
    }

    /// Correlation with the file from `start`, normalised by the candidate's energy so loud
    /// passages do not win just for being loud.
    fn score(&self, reader: &Reader, start: i64) -> f32 {
        let (mut cross, mut energy) = (0.0f32, 0.0f32);
        for (k, &value) in self.values[..self.count].iter().enumerate() {
            let sample = reader.mono(start + k as i64 * self.stride);
            cross += value * sample;
            energy += sample * sample;
        }
        if energy > 1e-12 {
            cross / energy.sqrt()
        } else {
            0.0
        }
    }
}
