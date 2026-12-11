//! Arrangement clips as patterns: one pattern per distinct played content. A clip that loops
//! its content a whole number of times from its loop start becomes one pattern with repeats;
//! any other clip gets a pattern of exactly what it plays; back-to-back clips of one pattern
//! then join into one clip with repeats. Audio clips become Sampler zones and one note per
//! clip.

use super::instrument::Samples;
use super::units::{db, ticks};
use crate::als::{AudioClip, MidiClip, MidiNote, Track, file_stem};
use crate::kit::{LoopRange, Mode, Zone};
use anyhow::Result;
use song::{Note, Pattern, PatternId, Tick};
use std::collections::HashMap;

/// A pattern placed in the arrangement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub pattern: PatternId,
    pub start: Tick,
    pub repeats: u32,
}

/// A pattern's content: its length and its notes as `(start, length, key, velocity bits)`.
type Content = (Tick, Vec<(Tick, Tick, u8, u32)>);

/// The patterns of one track, deduplicated by content. Patterns take their clip's name when
/// Live's clip has one of its own, else letters: "A", "B", "C"...
pub struct PatternBank {
    pub patterns: Vec<Pattern>,
    by_content: HashMap<Content, PatternId>,
    /// Names Live gives clips by default (the track's), which say nothing about the clip.
    default_names: Vec<String>,
    lettered: usize,
}

impl PatternBank {
    pub fn new(track_names: &[&str]) -> Self {
        PatternBank {
            patterns: Vec::new(),
            by_content: HashMap::new(),
            default_names: track_names
                .iter()
                .map(|n| n.trim().to_lowercase())
                .collect(),
            lettered: 0,
        }
    }

    /// The pattern with this content, made if new and named after `clip_name` unless that
    /// is one of the track's default names (or `also_default`, an audio clip's file name).
    pub fn add(
        &mut self,
        length: Tick,
        notes: Vec<Note>,
        clip_name: &str,
        also_default: &str,
    ) -> PatternId {
        let key = (
            length,
            notes
                .iter()
                .map(|n| (n.start, n.length, n.key, n.velocity.to_bits()))
                .collect::<Vec<_>>(),
        );
        if let Some(&id) = self.by_content.get(&key) {
            return id;
        }
        let id = PatternId(self.patterns.len() as u32 + 1);
        let name = self.name_for(clip_name, also_default);
        let mut pattern = Pattern::new(id, name, length);
        pattern.notes = notes;
        self.patterns.push(pattern);
        self.by_content.insert(key, id);
        id
    }

    fn name_for(&mut self, clip_name: &str, also_default: &str) -> String {
        let clip_name = clip_name.trim();
        let lower = clip_name.to_lowercase();
        let own = !clip_name.is_empty()
            && !self.default_names.contains(&lower)
            && lower != also_default.trim().to_lowercase();
        let base = if own {
            clip_name.to_string()
        } else {
            loop {
                let name = letter(self.lettered);
                self.lettered += 1;
                if !self.taken(&name) {
                    break name;
                }
            }
        };
        unique_name(&base, |name| self.taken(name))
    }

    fn taken(&self, name: &str) -> bool {
        self.patterns.iter().any(|p| p.name == name)
    }
}

/// Joins placements of one pattern that follow each other with no gap into one clip with
/// repeats: the same notes at the same times, fewer clips in the arrangement.
pub fn merge_back_to_back(placed: &mut Vec<Placed>, patterns: &[Pattern]) {
    let length = |id: PatternId| patterns.iter().find(|p| p.id == id).map_or(0, |p| p.length);
    let max_repeats = *song::limits::REPEATS.end();
    placed.sort_by_key(|p| p.start);
    let mut merged: Vec<Placed> = Vec::with_capacity(placed.len());
    for next in placed.drain(..) {
        if let Some(last) = merged.last_mut() {
            let pattern_length = length(last.pattern);
            let end = last.start + pattern_length * last.repeats as u64;
            if last.pattern == next.pattern
                && pattern_length > 0
                && next.start == end
                && last.repeats + next.repeats <= max_repeats
            {
                last.repeats += next.repeats;
                continue;
            }
        }
        merged.push(next);
    }
    *placed = merged;
}

/// `base`, else `"<base> 2"`, `"<base> 3"`... whichever is not taken yet.
fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                base.to_string()
            } else {
                format!("{base} {n}")
            }
        })
        .find(|name| !taken(name))
        .expect("an endless sequence of candidates")
}

/// "A", "B", ..., "Z", "AA", ...
fn letter(index: usize) -> String {
    let mut n = index;
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).expect("ASCII letters")
}

#[derive(Clone, Debug, Default)]
pub struct ClipStats {
    pub clips: usize,
    pub disabled: usize,
    /// Clips that became one loop with repeats.
    pub repeated: usize,
    /// Notes the song plays.
    pub song_notes: usize,
    pub chance_notes: usize,
}

fn to_notes(played: &[MidiNote], length: Tick) -> Vec<Note> {
    played
        .iter()
        .filter_map(|n| {
            let start = ticks(n.time).min(length.saturating_sub(1));
            let end = ticks(n.time + n.duration).clamp(start + 1, length.max(start + 1));
            (start < length).then(|| Note {
                start,
                length: end - start,
                key: n.key,
                velocity: (n.velocity / 127.0).clamp(0.0, 1.0) as f32,
            })
        })
        .collect()
}

/// A MIDI clip as a pattern and its placement.
pub fn place_midi(
    clip: &MidiClip,
    bank: &mut PatternBank,
    stats: &mut ClipStats,
) -> Option<Placed> {
    stats.clips += 1;
    if clip.disabled {
        stats.disabled += 1;
        return None;
    }
    let played = clip.played_notes();
    stats.chance_notes += played.iter().filter(|n| n.probability < 1.0).count();
    let span = clip.end - clip.start;
    let lp = clip.looping;
    let loop_length = lp.end - lp.start;
    let passes = if loop_length > 0.0 {
        span / loop_length
    } else {
        0.0
    };
    let whole = passes.round();
    let start = ticks(clip.start);
    let repeatable = lp.on
        && lp.start_relative.abs() < 1e-9
        && whole >= 1.0
        && (passes - whole).abs() < 1e-6
        && ticks(loop_length) >= 1;
    let (length, notes, repeats) = if repeatable {
        let first: Vec<MidiNote> = played
            .iter()
            .filter(|n| n.time < loop_length - 1e-9)
            .copied()
            .collect();
        let length = ticks(loop_length);
        (length, to_notes(&first, length), whole as u32)
    } else {
        let length = (ticks(clip.end) - start).max(1);
        (length, to_notes(&played, length), 1)
    };
    if repeats > 1 {
        stats.repeated += 1;
    }
    stats.song_notes += notes.len() * repeats as usize;
    Some(Placed {
        pattern: bank.add(length, notes, &clip.name, ""),
        start,
        repeats,
    })
}

/// What a track's audio clips became: zones (one per file and start point, from key 60 up)
/// and one note per clip.
#[derive(Default)]
pub struct AudioKit {
    pub zones: Vec<Zone>,
    pub placed: Vec<Placed>,
    pub notes: Vec<String>,
    pub stats: ClipStats,
}

/// The first key audio clips are placed on (C4, middle C).
pub const FIRST_AUDIO_KEY: u8 = 60;

pub fn place_audio(
    track: &Track,
    bank: &mut PatternBank,
    samples: &mut Samples,
    owner: &str,
) -> Result<AudioKit> {
    let mut kit = AudioKit::default();
    let mut keys: HashMap<String, u8> = HashMap::new();
    for clip in &track.audio_clips {
        kit.stats.clips += 1;
        if clip.disabled {
            kit.stats.disabled += 1;
            continue;
        }
        let stem = file_stem(clip.file.file_name());
        let mut zone = audio_zone(clip, &mut kit.notes);
        let name = audio_zone_name(stem, zone.start);
        let sample = samples.file(&clip.file, &|stand_in| {
            format!(
                "{owner}: \"{}\"",
                super::instrument::zone_name(&name, stand_in)
            )
        })?;
        zone.file = sample.path;
        zone.name = super::instrument::zone_name(&name, sample.stand_in.is_some());
        if sample.stand_in.is_some() {
            // Another sound than the clip's: it plays whole and at its own speed, as the
            // stand-ins of instruments do.
            zone.start = 0.0;
            zone.looping = None;
            zone.sample_bpm = None;
        }
        let identity = format!(
            "{}|{:.6}|{:?}|{:?}|{:.4}|{:.4}",
            zone.file, zone.start, zone.looping, zone.sample_bpm, zone.tune, zone.gain_db
        );
        let key = match keys.get(&identity) {
            Some(&key) => key,
            None => {
                let key = (FIRST_AUDIO_KEY as usize + keys.len()).min(127) as u8;
                if keys.len() == (127 - FIRST_AUDIO_KEY) as usize + 1 {
                    kit.notes.push(format!(
                        "more than {} different audio clips: the rest share the top key and play together",
                        keys.len()
                    ));
                }
                keys.insert(identity, key);
                zone.key_lo = key;
                zone.key_hi = key;
                zone.root = key;
                zone.name =
                    unique_name(&zone.name, |name| kit.zones.iter().any(|z| z.name == name));
                kit.zones.push(zone.sanitized());
                key
            }
        };
        let start = ticks(clip.start);
        let length = (ticks(clip.end) - start).max(1);
        let note = Note {
            start: 0,
            length,
            key,
            velocity: 1.0,
        };
        kit.stats.song_notes += 1;
        kit.placed.push(Placed {
            pattern: bank.add(length, vec![note], &clip.name, stem),
            start,
            repeats: 1,
        });
    }
    Ok(kit)
}

/// "skittasample @ 10.3 s" for a zone that starts 10.3 s into its file, "skittasample (start)"
/// for one that plays it from the start.
fn audio_zone_name(stem: &str, start_seconds: f64) -> String {
    if start_seconds < 0.05 {
        format!("{stem} (start)")
    } else {
        format!("{stem} @ {start_seconds:.1} s")
    }
}

/// A clip's zone, its file and name still to be set.
fn audio_zone(clip: &AudioClip, notes: &mut Vec<String>) -> Zone {
    let content_start = clip.content_beat(0.0);
    let span = clip.end - clip.start;
    let mut zone = Zone::new("", "", FIRST_AUDIO_KEY);
    zone.mode = Mode::Gate;
    zone.release = 0.01;
    zone.velocity = 0.0;
    zone.tune = clip.transpose;
    zone.gain_db = db(clip.gain);
    if !clip.warped {
        // Unwarped clips play at the file's own speed; their markers are in seconds.
        zone.start = content_start;
        notes.push(format!(
            "clip \"{}\" is not warped: it plays at its own speed",
            clip.name
        ));
        return zone;
    }
    zone.start = clip.seconds_at(content_start).max(0.0);
    zone.sample_bpm = clip.tempo_at(content_start);
    let lp = clip.looping;
    let wraps = lp.on && span > lp.end - content_start + 1e-6;
    if wraps {
        zone.looping = Some(LoopRange {
            start: clip.seconds_at(lp.start).max(0.0),
            end: clip.seconds_at(lp.end),
        });
        if clip.length_seconds() > 0.0 && clip.seconds_at(lp.end) > clip.length_seconds() + 0.01 {
            notes.push(format!(
                "clip \"{}\" loops past the end of its file",
                clip.name
            ));
        }
    }
    let content_end = if wraps { lp.end } else { content_start + span };
    let tempos: Vec<f64> = clip
        .segment_tempos()
        .into_iter()
        .filter(|(_, from, to)| *to > content_start && *from < content_end)
        .filter(|(_, from, _)| {
            clip.length_seconds() <= 0.0 || clip.seconds_at(*from) < clip.length_seconds()
        })
        .map(|(bpm, _, _)| bpm)
        .collect();
    if tempos.iter().any(|t| (t - tempos[0]).abs() > 0.05) {
        notes.push(format!(
            "clip \"{}\" is warped at several tempos ({}); it follows the first",
            clip.name,
            tempos
                .iter()
                .map(|t| format!("{t:.1}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    zone
}
