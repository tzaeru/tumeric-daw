//! The kit: what the plugin stores and the importer writes. Field names, units and defaults are a
//! contract (`ableton-import.md`, "Tumeric Sampler"); a missing field takes its default and
//! unknown fields are ignored.

use serde::{Deserialize, Serialize};

/// Every zone of a sampler instance.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kit {
    pub zones: Vec<Zone>,
}

/// One sample mapped onto a key and velocity range, with its playback settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zone {
    pub name: String,
    /// Path of a wav, flac, mp3, Ogg Vorbis or aiff file; absolute while the plugin runs (song
    /// files may store it relative to the song, see [`crate::state`]). Empty means no sample yet.
    pub file: String,
    pub key_lo: u8,
    pub key_hi: u8,
    /// The key that plays the sample at its own pitch.
    pub root: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    /// Semitones, fractional.
    pub tune: f32,
    pub gain_db: f32,
    /// -1 (left) to 1 (right), a balance like the track pan.
    pub pan: f32,
    /// Seconds into the file where playback starts.
    pub start: f64,
    /// Seconds into the file where playback ends; `None` is the end of the file.
    pub end: Option<f64>,
    #[serde(rename = "loop")]
    pub loop_region: Option<LoopRegion>,
    pub mode: Mode,
    /// Envelope times in seconds; `decay` 0 means no decay stage (the level holds at full).
    pub attack: f32,
    pub decay: f32,
    /// 0..1
    pub sustain: f32,
    pub release: f32,
    /// 0..1: how much velocity scales the level (0 = always full).
    pub velocity: f32,
    /// 0 = none; a zone starting in a group fades out every other sound of that group.
    pub choke: u32,
    /// When set, the zone follows the song tempo without changing pitch.
    pub sample_bpm: Option<f64>,
}

/// Seconds in the file. Playback wraps from `end` back to `start`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoopRegion {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Plays to the end (or until choked) whatever the note length.
    #[default]
    OneShot,
    /// Stops with the release when the note ends.
    Gate,
}

impl Default for Zone {
    fn default() -> Self {
        Self {
            name: String::new(),
            file: String::new(),
            key_lo: 0,
            key_hi: 127,
            root: 60,
            vel_lo: 1,
            vel_hi: 127,
            tune: 0.0,
            gain_db: 0.0,
            pan: 0.0,
            start: 0.0,
            end: None,
            loop_region: None,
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
}

impl Zone {
    /// Whether a note answers this zone. `velocity` is MIDI 1..127.
    pub fn answers(&self, key: u8, velocity: u8) -> bool {
        (self.key_lo..=self.key_hi).contains(&key)
            && (self.vel_lo..=self.vel_hi).contains(&velocity)
    }

    /// The name to show: the zone's own, or the file's name without its folder.
    pub fn display_name(&self) -> &str {
        if !self.name.is_empty() {
            return &self.name;
        }
        let file = self.file_name();
        if file.is_empty() { "(empty)" } else { file }
    }

    /// The file's name without its folder.
    pub fn file_name(&self) -> &str {
        std::path::Path::new(&self.file)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.file)
    }
}

impl Kit {
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a kit always serialises")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT_EXAMPLE: &str = r#"{"zones": [{
      "name": "Kick",
      "file": "/absolute/path/kick.wav",
      "key_lo": 36, "key_hi": 36, "root": 36,
      "vel_lo": 1, "vel_hi": 127,
      "tune": 0.0,
      "gain_db": 0.0, "pan": 0.0,
      "start": 0.0, "end": null,
      "loop": null,
      "mode": "one_shot",
      "attack": 0.0, "decay": 0.0, "sustain": 1.0, "release": 0.005,
      "velocity": 1.0,
      "choke": 0,
      "sample_bpm": null
    }]}"#;

    /// The contract's example reads and writes back the same fields; missing fields take their
    /// defaults and unknown ones are ignored.
    #[test]
    fn kits_read_and_write_the_contract_json() {
        let kit = Kit::from_json(CONTRACT_EXAMPLE).unwrap();
        let zone = &kit.zones[0];
        assert_eq!(zone.name, "Kick");
        assert_eq!((zone.key_lo, zone.key_hi, zone.root), (36, 36, 36));
        assert_eq!(zone.mode, Mode::OneShot);
        assert_eq!(zone.end, None);
        let written: serde_json::Value = serde_json::from_str(&kit.to_json()).unwrap();
        let original: serde_json::Value = serde_json::from_str(CONTRACT_EXAMPLE).unwrap();
        assert_eq!(written, original);

        let kit = Kit::from_json(
            r#"{"zones": [{"file": "/a.wav", "mode": "gate", "loop": {"start": 0.5, "end": 1.5},
                "end": 2.0, "sample_bpm": 120, "future_field": 3}], "other": 1}"#,
        )
        .unwrap();
        let zone = &kit.zones[0];
        assert_eq!(zone.mode, Mode::Gate);
        assert_eq!(
            zone.loop_region,
            Some(LoopRegion {
                start: 0.5,
                end: 1.5
            })
        );
        assert_eq!(zone.end, Some(2.0));
        assert_eq!(zone.sample_bpm, Some(120.0));
        let defaults = Zone::default();
        assert_eq!((zone.key_lo, zone.key_hi, zone.root), (0, 127, 60));
        assert_eq!(zone.release, defaults.release);
        assert_eq!(zone.sustain, 1.0);
        assert_eq!(zone.velocity, 1.0);
        assert_eq!(Kit::from_json("{}").unwrap(), Kit::default());
    }
}
