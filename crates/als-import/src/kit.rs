//! Tumeric Sampler kits: the `"kit"` field of the sampler's state (see the contract).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kit {
    pub zones: Vec<Zone>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    /// Relative to the song's folder (`samples/kick.wav`), or absolute.
    pub file: String,
    pub key_lo: u8,
    pub key_hi: u8,
    pub root: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    /// Semitones, fractional.
    pub tune: f64,
    pub gain_db: f64,
    pub pan: f64,
    /// Seconds in the file.
    pub start: f64,
    pub end: Option<f64>,
    #[serde(rename = "loop")]
    pub looping: Option<LoopRange>,
    pub mode: Mode,
    pub attack: f64,
    pub decay: f64,
    pub sustain: f64,
    pub release: f64,
    /// How much velocity scales the level, 0..1.
    pub velocity: f64,
    pub choke: u32,
    /// When set, the zone follows the song tempo, time-stretched.
    pub sample_bpm: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoopRange {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    OneShot,
    Gate,
}

impl Zone {
    /// A one-shot zone on one key, playing the whole file at its own pitch.
    pub fn new(name: impl Into<String>, file: impl Into<String>, key: u8) -> Zone {
        Zone {
            name: name.into(),
            file: file.into(),
            key_lo: key,
            key_hi: key,
            root: key,
            vel_lo: 1,
            vel_hi: 127,
            tune: 0.0,
            gain_db: 0.0,
            pan: 0.0,
            start: 0.0,
            end: None,
            looping: None,
            mode: Mode::OneShot,
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.005,
            velocity: 1.0,
            choke: 0,
            sample_bpm: None,
        }
    }

    /// Keeps every number within the sampler's documented ranges.
    pub fn sanitized(mut self) -> Zone {
        let finite = |v: f64, default: f64| if v.is_finite() { v } else { default };
        self.key_hi = self.key_hi.max(self.key_lo).min(127);
        self.vel_lo = self.vel_lo.clamp(1, 127);
        self.vel_hi = self.vel_hi.clamp(self.vel_lo, 127);
        self.tune = finite(self.tune, 0.0);
        self.gain_db = finite(self.gain_db, 0.0).clamp(-96.0, 24.0);
        self.pan = finite(self.pan, 0.0).clamp(-1.0, 1.0);
        self.start = finite(self.start, 0.0).max(0.0);
        self.end = self.end.filter(|e| e.is_finite() && *e > self.start);
        self.looping = self.looping.filter(|l| {
            l.start.is_finite() && l.end.is_finite() && l.end > l.start && l.start >= 0.0
        });
        self.attack = finite(self.attack, 0.0).clamp(0.0, 30.0);
        self.decay = finite(self.decay, 0.0).clamp(0.0, 60.0);
        self.sustain = finite(self.sustain, 1.0).clamp(0.0, 1.0);
        self.release = finite(self.release, 0.005).clamp(0.0, 60.0);
        self.velocity = finite(self.velocity, 1.0).clamp(0.0, 1.0);
        self.sample_bpm = self.sample_bpm.filter(|b| b.is_finite() && *b > 0.0);
        self
    }
}

impl Kit {
    /// Zones in key order, as the Sampler lists them; layers on one key keep their order.
    pub fn sort_by_key(&mut self) {
        self.zones.sort_by_key(|zone| (zone.key_lo, zone.key_hi));
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("kits are plain data")
    }
}
