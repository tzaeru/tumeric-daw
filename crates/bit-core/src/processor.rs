use crate::bittify;
use crate::history::History;
use crate::normalize::{Window, WindowClock};
use crate::rate::{Hold, RateClock};
use crate::tone::{Tone, ToneCoefficients};
use crate::{INPUT_LIMIT, LATENCY, MAX_CHANNELS, Settings, UNIT_RANGE, blend};

/// The whole effect for up to [`MAX_CHANNELS`] channels: Normalize, Rate, Bittify, Tone, then
/// the dry/wet mix and output gain. Output lags input by [`LATENCY`] frames on both paths.
///
/// Nothing here allocates, locks or panics, so it is safe to call from an audio thread.
pub struct BitSfx {
    sample_rate: f32,
    clock: WindowClock,
    rate_clock: RateClock,
    channels: [Channel; MAX_CHANNELS],
    tone_coefficients: ToneCoefficients,
}

#[derive(Clone)]
struct Channel {
    history: History,
    window: Window,
    hold: Hold,
    tone: Tone,
}

impl Channel {
    fn new() -> Self {
        Self {
            history: History::new(),
            window: Window::default(),
            hold: Hold::default(),
            tone: Tone::default(),
        }
    }
}

impl BitSfx {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            clock: WindowClock::new(),
            rate_clock: RateClock::default(),
            channels: [Channel::new(), Channel::new()],
            tone_coefficients: ToneCoefficients::new(&Settings::default().tone, sample_rate),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    /// Clears all history and filter state, as after a transport jump.
    pub fn reset(&mut self) {
        self.clock = WindowClock::new();
        self.rate_clock = RateClock::default();
        self.channels = [Channel::new(), Channel::new()];
    }

    /// Processes one frame in place: one sample per channel, at most [`MAX_CHANNELS`] of them.
    pub fn process_frame(&mut self, frame: &mut [f32], settings: &Settings) {
        let tick = self.clock.tick(settings.normalize.breadth);
        let normalize = settings.normalize;
        let normalize_strength = UNIT_RANGE.clamp(normalize.strength);
        // The clock runs even while Rate is off, so switching it on holds a recent sample.
        let take = self
            .rate_clock
            .tick(settings.rate.rate_hz, self.sample_rate);
        let bittify = settings.bittify;
        let bittify_strength = UNIT_RANGE.clamp(bittify.strength);
        let levels_per_unit = bittify::levels_per_unit(bittify.bits);
        self.tone_coefficients
            .update(&settings.tone, self.sample_rate);
        let mix = UNIT_RANGE.clamp(settings.mix);
        let gain = if settings.output_gain.is_finite() {
            settings.output_gain
        } else {
            0.0
        };

        for (sample, channel) in frame.iter_mut().zip(&mut self.channels) {
            let input = if sample.is_finite() {
                sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
            } else {
                0.0
            };
            channel.history.push(input);
            if let Some(len) = tick.new_window {
                channel.window = Window::measure(&channel.history, len);
            }

            let dry = channel.history.get(LATENCY);
            let mut wet = dry;
            if normalize.enabled {
                wet = channel
                    .window
                    .apply(normalize.mode, wet, tick.position, normalize_strength);
            }
            let held = channel.hold.process(wet, take);
            if settings.rate.enabled {
                wet = held;
            }
            if bittify.enabled {
                wet = bittify::apply(wet, levels_per_unit, bittify_strength);
            }
            // The filters run even while Tone is off so switching it on does not click.
            let toned = channel.tone.process(wet, &self.tone_coefficients);
            if settings.tone.enabled {
                wet = toned;
            }
            *sample = blend(dry, wet, mix) * gain;
        }
    }

    /// Processes non-interleaved channels in place with constant settings.
    pub fn process(&mut self, channels: &mut [&mut [f32]], settings: &Settings) {
        let count = channels.len().min(MAX_CHANNELS);
        let frames = channels[..count].iter().map(|c| c.len()).min().unwrap_or(0);
        let mut frame = [0.0; MAX_CHANNELS];
        for index in 0..frames {
            for (slot, channel) in frame.iter_mut().zip(channels.iter()) {
                *slot = channel[index];
            }
            self.process_frame(&mut frame[..count], settings);
            for (value, channel) in frame.iter().zip(channels.iter_mut()) {
                channel[index] = *value;
            }
        }
    }
}
