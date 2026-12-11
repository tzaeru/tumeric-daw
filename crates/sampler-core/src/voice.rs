//! One sounding zone.
//!
//! Loop rule: a zone with a loop wraps from `loop.end` to `loop.start` while its key is held.
//! In gate mode it also keeps wrapping through the release, so a pad fades out on its loop.
//! In one-shot mode the note-off only ends the looping: the sample then plays on to `end`. A
//! note-off while the loop's seam crossfades first finishes that pass, so the crossfade is never
//! cut off halfway.

use crate::envelope::{Envelope, EnvelopeSettings};
use crate::kit::{Mode, Zone};
use crate::loader::{LoadedZone, Region};
use crate::reader::Reader;
use crate::sample::SampleData;
use crate::stretch::Stretcher;

/// Fade for choked and stolen voices.
const CHOKE_SECONDS: f32 = 0.005;
/// Fade-in when playback starts inside the file rather than at its first frame.
const START_FADE_SECONDS: f32 = 0.001;
/// Level and pan changes reach a sounding voice over about this long.
const GAIN_GLIDE_SECONDS: f32 = 0.005;
/// Tempo following stays within these speed-ups, so a wrong BPM cannot run away.
const STRETCH_RANGE: (f64, f64) = (0.25, 4.0);

/// What every voice needs to know about the current block.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    /// Global tune in semitones.
    pub tune: f32,
    /// The song tempo, when the host reports one.
    pub tempo: Option<f64>,
}

/// The note a voice answers.
#[derive(Debug, Clone, Copy)]
pub struct Note {
    pub key: u8,
    /// 0..1
    pub velocity: f32,
    /// Note-on order, for stealing the oldest voice.
    pub order: u64,
}

#[derive(Debug, Clone, Copy)]
enum Playhead {
    /// Plain resampling: the position in the file.
    Direct(f64),
    /// Tempo following.
    Stretched(Stretcher),
}

#[derive(Debug, Clone, Copy)]
pub struct Voice {
    pub key: u8,
    velocity: f32,
    /// Whether the key is still down.
    pub held: bool,
    /// Note-on order, for stealing the oldest voice.
    pub order: u64,
    /// The zone it plays, as an index into the kit's zones, while that index still names it.
    pub zone: Option<usize>,
    /// Index into the kit's samples.
    pub sample: usize,
    /// The voice plays from the kit that was just replaced and is fading out.
    pub on_previous_kit: bool,
    pub choke_group: u32,
    region: Region,
    mode: Mode,
    /// Pitch relative to the file before the global tune.
    semitones: f64,
    /// File frames per output sample at the file's own pitch.
    rate_ratio: f64,
    sample_bpm: Option<f64>,
    /// Channel gains, gliding by `glide` per sample towards `target_gain` after an edit.
    gain: [f32; 2],
    target_gain: [f32; 2],
    glide: f32,
    envelope: Envelope,
    /// 1 until the voice is choked, then falling to 0 by `fade_step` per sample.
    fade: f32,
    fade_step: f32,
    start_ramp: f32,
    start_ramp_step: f32,
    playhead: Playhead,
    /// Released while reading the loop's seam: loops on until no read is in the seam.
    leaving_loop: bool,
    finished: bool,
}

/// Left and right gain: level, velocity and balance.
fn channel_gains(zone: &Zone, velocity: f32) -> [f32; 2] {
    let level = 10f32.powf(zone.gain_db / 20.0)
        * (1.0 - zone.velocity.clamp(0.0, 1.0) * (1.0 - velocity.clamp(0.0, 1.0)));
    let pan = zone.pan.clamp(-1.0, 1.0);
    [level * (1.0 - pan.max(0.0)), level * (1.0 + pan.min(0.0))]
}

fn envelope_settings(zone: &Zone) -> EnvelopeSettings {
    EnvelopeSettings {
        attack: zone.attack,
        decay: zone.decay,
        sustain: zone.sustain,
        release: zone.release,
    }
}

impl Voice {
    /// A voice for `zone` (number `zone_index` in its kit, which must have a sample) playing
    /// `note`.
    pub fn new(
        zone: &LoadedZone,
        zone_index: usize,
        sample_index: usize,
        sample: &SampleData,
        note: Note,
        host_rate: f32,
    ) -> Self {
        let settings = &zone.zone;
        let region = zone.region;
        let gain = channel_gains(settings, note.velocity);
        let sample_bpm = settings
            .sample_bpm
            .filter(|bpm| bpm.is_finite() && *bpm > 0.0);
        let start = region.start as f64;
        let playhead = match sample_bpm {
            Some(_) => Playhead::Stretched(Stretcher::new(start, host_rate, sample.sample_rate)),
            None => Playhead::Direct(start),
        };
        let (start_ramp, start_ramp_step) = if region.start > 0 {
            (0.0, 1.0 / (START_FADE_SECONDS * host_rate).max(1.0))
        } else {
            (1.0, 0.0)
        };
        Self {
            key: note.key,
            velocity: note.velocity,
            held: true,
            order: note.order,
            zone: Some(zone_index),
            sample: sample_index,
            on_previous_kit: false,
            choke_group: settings.choke,
            region,
            mode: settings.mode,
            semitones: (note.key as f64 - settings.root as f64) + settings.tune as f64,
            rate_ratio: sample.sample_rate as f64 / host_rate as f64,
            sample_bpm,
            gain,
            target_gain: gain,
            glide: 1.0 - (-1.0 / (GAIN_GLIDE_SECONDS * host_rate).max(1.0)).exp(),
            envelope: Envelope::new(envelope_settings(settings), host_rate),
            fade: 1.0,
            fade_step: 0.0,
            start_ramp,
            start_ramp_step,
            playhead,
            leaving_loop: false,
            finished: false,
        }
    }

    /// Takes on an edited zone's level, pan, pitch, envelope and choke group while sounding.
    /// Where it plays in the file, its mode and its tempo following stay as they started.
    pub fn update(&mut self, zone: &Zone, host_rate: f32) {
        self.target_gain = channel_gains(zone, self.velocity);
        self.semitones = (self.key as f64 - zone.root as f64) + zone.tune as f64;
        self.envelope.update(envelope_settings(zone), host_rate);
        self.choke_group = zone.choke;
    }

    pub fn note_off(&mut self) {
        // Only once: a one-shot that already left its loop must not start leaving it again.
        if !self.held {
            return;
        }
        self.held = false;
        match self.mode {
            Mode::Gate => self.envelope.release(),
            Mode::OneShot => self.leaving_loop = self.region.looped.is_some(),
        }
    }

    /// Fades out over `CHOKE_SECONDS`.
    pub fn choke(&mut self, host_rate: f32) {
        if self.fade_step == 0.0 {
            self.fade_step = 1.0 / (CHOKE_SECONDS * host_rate).max(1.0);
        }
    }

    pub fn is_choked(&self) -> bool {
        self.fade_step > 0.0
    }

    /// Releasing or choked: the first candidates for stealing.
    pub fn is_ending(&self) -> bool {
        self.is_choked() || self.envelope.is_releasing()
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Current loudness, roughly, for picking which ending voice to cut.
    pub fn level(&self) -> f32 {
        self.envelope.level() * self.fade
    }

    fn looping(&self) -> bool {
        self.held || self.mode == Mode::Gate || self.leaving_loop
    }

    /// Whether the voice reads inside the loop's seam crossfade.
    fn in_seam(&self, reader: &Reader) -> bool {
        match &self.playhead {
            Playhead::Direct(position) => reader.in_seam(*position),
            Playhead::Stretched(stretcher) => stretcher.reads_any(|p| reader.in_seam(p)),
        }
    }

    /// Adds this voice's sound to the buffers.
    pub fn render(
        &mut self,
        sample: &SampleData,
        block: &Block,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let pitch = 2f64.powf((self.semitones + block.tune as f64) / 12.0);
        let speed = pitch * self.rate_ratio;
        let mut reader = Reader::new(sample, self.region, self.looping(), speed);
        let advance = self.sample_bpm.map_or(speed, |bpm| {
            let tempo = block
                .tempo
                .filter(|t| t.is_finite() && *t > 0.0)
                .unwrap_or(bpm);
            (tempo / bpm).clamp(STRETCH_RANGE.0, STRETCH_RANGE.1) * self.rate_ratio
        });

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.leaving_loop && !self.in_seam(&reader) {
                self.leaving_loop = false;
                reader.leave_loop();
            }
            let frame = match &mut self.playhead {
                Playhead::Direct(position) => {
                    if reader.is_past_end(*position) {
                        self.finished = true;
                        return;
                    }
                    let frame = reader.read(*position);
                    *position = reader.wrap(*position + speed);
                    frame
                }
                Playhead::Stretched(stretcher) => {
                    if stretcher.is_finished() {
                        self.finished = true;
                        return;
                    }
                    stretcher.next(&reader, speed, advance)
                }
            };
            for (gain, target) in self.gain.iter_mut().zip(self.target_gain) {
                *gain += (target - *gain) * self.glide;
            }
            let level = self.envelope.next_level() * self.fade * self.start_ramp;
            *l += frame[0] * self.gain[0] * level;
            *r += frame[1] * self.gain[1] * level;

            self.start_ramp = (self.start_ramp + self.start_ramp_step).min(1.0);
            if self.fade_step > 0.0 {
                self.fade -= self.fade_step;
                if self.fade <= 0.0 {
                    self.finished = true;
                    return;
                }
            }
            if self.envelope.is_done() {
                self.finished = true;
                return;
            }
        }
    }
}
