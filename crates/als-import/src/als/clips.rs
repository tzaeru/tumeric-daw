//! Arrangement clips: MIDI notes, audio file references, warp markers and the loop model.

use crate::xml::{Doc, NodeId, parse_number};

/// A clip's loop settings, in the clip's own content beats.
///
/// Looping on: `[start, end)` is the loop brace, playback begins at `start + start_relative`
/// and wraps at `end`; a start before the brace (`start_relative` below 0) plays the content up
/// to it once. Looping off: `start` and `end` are the start and end markers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipLoop {
    pub on: bool,
    pub start: f64,
    pub end: f64,
    pub start_relative: f64,
}

#[derive(Clone, Debug)]
pub struct MidiClip {
    pub name: String,
    /// Arrangement span in beats.
    pub start: f64,
    pub end: f64,
    pub looping: ClipLoop,
    pub disabled: bool,
    pub notes: Vec<MidiNote>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiNote {
    pub key: u8,
    /// Content beats.
    pub time: f64,
    pub duration: f64,
    /// 0..127, fractional.
    pub velocity: f64,
    pub enabled: bool,
    pub probability: f64,
}

#[derive(Clone, Debug)]
pub struct AudioClip {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub looping: ClipLoop,
    pub disabled: bool,
    pub file: FileRef,
    pub frames: f64,
    pub sample_rate: f64,
    pub warped: bool,
    /// `(seconds in the file, content beat)`, sorted.
    pub warp_markers: Vec<(f64, f64)>,
    /// Semitones (coarse + fine).
    pub transpose: f64,
    /// Linear gain.
    pub gain: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileRef {
    /// Absolute path on the machine that saved the set (often Windows).
    pub path: String,
    pub relative_path: String,
    /// 1: relative to the set's folder, 3: to the project, 5: a Live pack, 6: the User
    /// Library, 7: Live's built-in resources.
    pub relative_path_type: i32,
    pub pack: String,
}

/// The file name at the end of a path, with `/` or `\\` (Windows) separators.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A file name without its extension.
pub fn file_stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

impl FileRef {
    pub fn file_name(&self) -> &str {
        file_name(if self.path.is_empty() {
            &self.relative_path
        } else {
            &self.path
        })
    }

    /// The relative path when the set stores one, else the absolute path: what the report
    /// names and what a stand-in is chosen by.
    pub fn display_path(&self) -> &str {
        if self.relative_path.is_empty() {
            &self.path
        } else {
            &self.relative_path
        }
    }

    /// Lives in a Live pack or Live's own resources rather than with the user's files.
    pub fn is_library_content(&self) -> bool {
        matches!(self.relative_path_type, 5 | 7) || !self.pack.is_empty()
    }
}

impl MidiClip {
    /// Notes as they play, in beats from the clip start: loops repeated and cut at the loop
    /// end and the clip end, disabled notes left out.
    pub fn played_notes(&self) -> Vec<MidiNote> {
        let span = self.end - self.start;
        let lp = self.looping;
        let mut out = Vec::new();
        let enabled = || self.notes.iter().filter(|n| n.enabled);
        if !lp.on {
            for note in enabled() {
                let t = note.time - lp.start;
                if note.time >= lp.start && t < span - EPSILON {
                    out.push(MidiNote {
                        time: t,
                        duration: note.duration.min(span - t),
                        ..*note
                    });
                }
            }
        } else {
            let length = lp.end - lp.start;
            if length <= EPSILON {
                return out;
            }
            // Where the loop brace's start sits, relative to the clip start, on the first pass.
            let mut pass_start = -lp.start_relative;
            // The first pass may start before the brace.
            let mut from = lp.start + lp.start_relative.min(0.0);
            while pass_start < span - EPSILON {
                for note in enabled() {
                    if !(from - EPSILON..lp.end - EPSILON).contains(&note.time) {
                        continue;
                    }
                    let t = pass_start + (note.time - lp.start);
                    if t < -EPSILON || t >= span - EPSILON {
                        continue;
                    }
                    let duration = note.duration.min(lp.end - note.time).min(span - t);
                    out.push(MidiNote {
                        time: t.max(0.0),
                        duration,
                        ..*note
                    });
                }
                pass_start += length;
                from = lp.start;
            }
        }
        out.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.key.cmp(&b.key)));
        out
    }
}

impl AudioClip {
    /// The content beat at `offset` beats into the clip.
    pub fn content_beat(&self, offset: f64) -> f64 {
        let lp = self.looping;
        if !lp.on {
            return lp.start + offset;
        }
        let length = lp.end - lp.start;
        let mut beat = lp.start + lp.start_relative + offset;
        if length > EPSILON {
            while beat >= lp.end - EPSILON {
                beat -= length;
            }
        }
        beat
    }

    /// The second in the file that plays at content `beat`: piecewise linear through the warp
    /// markers, extended past both ends with the outer segments' slopes.
    pub fn seconds_at(&self, beat: f64) -> f64 {
        let markers = &self.warp_markers;
        match markers.as_slice() {
            [] => beat * 0.5,
            [(sec, _)] => *sec,
            _ => {
                let index = markers
                    .windows(2)
                    .position(|w| beat <= w[1].1)
                    .unwrap_or(markers.len() - 2);
                let (s0, b0) = markers[index];
                let (s1, b1) = markers[index + 1];
                if (b1 - b0).abs() < EPSILON {
                    s0
                } else {
                    s0 + (beat - b0) * (s1 - s0) / (b1 - b0)
                }
            }
        }
    }

    /// Tempo of each warp segment: `(bpm, from_beat, to_beat)`.
    pub fn segment_tempos(&self) -> Vec<(f64, f64, f64)> {
        self.warp_markers
            .windows(2)
            .filter(|w| w[1].0 > w[0].0)
            .map(|w| ((w[1].1 - w[0].1) / (w[1].0 - w[0].0) * 60.0, w[0].1, w[1].1))
            .collect()
    }

    /// The tempo of the segment covering `beat`.
    pub fn tempo_at(&self, beat: f64) -> Option<f64> {
        let segments = self.segment_tempos();
        segments
            .iter()
            .find(|(_, from, to)| *from <= beat && beat < *to)
            .or_else(|| segments.first().filter(|s| beat < s.1))
            .or_else(|| segments.last())
            .map(|s| s.0)
    }

    pub fn length_seconds(&self) -> f64 {
        if self.sample_rate > 0.0 {
            self.frames / self.sample_rate
        } else {
            0.0
        }
    }
}

const EPSILON: f64 = 1e-9;

fn clip_loop(doc: &Doc, clip: NodeId) -> ClipLoop {
    let get = |path: &str| doc.f64(clip, path).unwrap_or(0.0);
    ClipLoop {
        on: doc.bool(clip, "Loop/LoopOn").unwrap_or(false),
        start: get("Loop/LoopStart"),
        end: get("Loop/LoopEnd"),
        start_relative: get("Loop/StartRelative"),
    }
}

fn span(doc: &Doc, clip: NodeId) -> (f64, f64) {
    let start = doc
        .f64(clip, "CurrentStart")
        .or_else(|| doc.attr(clip, "Time").and_then(parse_number))
        .unwrap_or(0.0);
    (start, doc.f64(clip, "CurrentEnd").unwrap_or(start))
}

pub fn midi_clip(doc: &Doc, clip: NodeId) -> MidiClip {
    let (start, end) = span(doc, clip);
    let mut notes = Vec::new();
    for track in doc.find_all(clip, "Notes/KeyTracks/KeyTrack") {
        let key = doc.f64(track, "MidiKey").unwrap_or(60.0).clamp(0.0, 127.0) as u8;
        for event in doc.find_all(track, "Notes/MidiNoteEvent") {
            let attr = |name: &str| doc.attr(event, name).and_then(parse_number);
            // Live 12 leaves out attributes at their defaults.
            notes.push(MidiNote {
                key,
                time: attr("Time").unwrap_or(0.0),
                duration: attr("Duration").unwrap_or(0.0),
                velocity: attr("Velocity").unwrap_or(100.0),
                enabled: doc.attr(event, "IsEnabled") != Some("false"),
                probability: attr("Probability").unwrap_or(1.0),
            });
        }
    }
    notes.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.key.cmp(&b.key)));
    MidiClip {
        name: doc.string(clip, "Name"),
        start,
        end,
        looping: clip_loop(doc, clip),
        disabled: doc.bool(clip, "Disabled").unwrap_or(false),
        notes,
    }
}

pub fn audio_clip(doc: &Doc, clip: NodeId) -> AudioClip {
    let (start, end) = span(doc, clip);
    let mut warp_markers: Vec<(f64, f64)> = doc
        .find_all(clip, "WarpMarkers/WarpMarker")
        .into_iter()
        .filter_map(|m| {
            Some((
                parse_number(doc.attr(m, "SecTime")?)?,
                parse_number(doc.attr(m, "BeatTime")?)?,
            ))
        })
        .collect();
    warp_markers.sort_by(|a, b| a.1.total_cmp(&b.1));
    AudioClip {
        name: doc.string(clip, "Name"),
        start,
        end,
        looping: clip_loop(doc, clip),
        disabled: doc.bool(clip, "Disabled").unwrap_or(false),
        file: doc
            .find(clip, "SampleRef/FileRef")
            .map(|f| file_ref(doc, f))
            .unwrap_or_default(),
        frames: doc.f64(clip, "SampleRef/DefaultDuration").unwrap_or(0.0),
        sample_rate: doc
            .f64(clip, "SampleRef/DefaultSampleRate")
            .unwrap_or(44_100.0),
        warped: doc.bool(clip, "IsWarped").unwrap_or(false),
        warp_markers,
        transpose: doc.f64(clip, "PitchCoarse").unwrap_or(0.0)
            + doc.f64(clip, "PitchFine").unwrap_or(0.0) / 100.0,
        gain: doc.f64(clip, "SampleVolume").unwrap_or(1.0),
    }
}

pub fn file_ref(doc: &Doc, node: NodeId) -> FileRef {
    FileRef {
        path: doc.string(node, "Path"),
        relative_path: doc.string(node, "RelativePath"),
        relative_path_type: doc.f64(node, "RelativePathType").unwrap_or(0.0) as i32,
        pack: doc.string(node, "LivePackName"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_looped_clip_plays_from_its_start_marker_then_wraps_inside_the_brace() {
        let note = |key, time| MidiNote {
            key,
            time,
            duration: 1.0,
            velocity: 100.0,
            enabled: true,
            probability: 1.0,
        };
        let played = |start_relative| {
            let clip = MidiClip {
                name: String::new(),
                start: 8.0,
                end: 14.0,
                looping: ClipLoop {
                    on: true,
                    start: 4.0,
                    end: 6.0,
                    start_relative,
                },
                disabled: false,
                notes: vec![note(60, 1.0), note(61, 3.0), note(62, 4.0), note(63, 5.0)],
            };
            let notes = clip.played_notes();
            notes.iter().map(|n| (n.time, n.key)).collect::<Vec<_>>()
        };
        // From two beats before the brace: what lies between plays once.
        assert_eq!(
            played(-2.0),
            [(1.0, 61), (2.0, 62), (3.0, 63), (4.0, 62), (5.0, 63)]
        );
        // From one beat into it.
        assert_eq!(
            played(1.0),
            [
                (0.0, 63),
                (1.0, 62),
                (2.0, 63),
                (3.0, 62),
                (4.0, 63),
                (5.0, 62)
            ]
        );
    }
}
