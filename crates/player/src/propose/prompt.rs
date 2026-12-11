//! Writing the request: what the pattern is for, and what of the song goes along with it.

use super::answer::MAX_NOTES;
use super::{Instrument, Instruments, MAX_ABOUT_CHARS, MAX_BARS, Setup};
use crate::edit::insert::{highlight_label, highlighted_classes, pitch_class};
use song::{Highlight, HighlightKind, Note, Pattern, PatternId, Song, Tick, Track, TrackId};
use std::collections::BTreeMap;
use std::ops::Range;

/// The most notes of the track's own patterns a request quotes.
pub const OWN_NOTES: usize = 400;
/// The most notes of the other tracks a request quotes, shared evenly between those playing.
pub const OTHER_NOTES: usize = 400;

/// How quoted notes are written.
const ROWS: &str = "one note per line as \"start length key velocity\"";

/// The standing instructions: who is asking for what, and the answer's form.
pub fn system() -> String {
    format!(
        "You are the pattern proposer inside Music Maker, a pattern-based song editor. Its \
         composer writes their music by hand and has asked, from inside the editor, for a \
         proposal: one pattern for one track. It becomes an ordinary pattern that they will \
         edit, keep or delete.\n\
         \n\
         Answer with the pattern's notes and nothing else, as JSON of this shape:\n\
         {{\"notes\":[{{\"start\":0,\"length\":96,\"key\":60,\"velocity\":0.8}}]}}\n\
         \n\
         - start and length are whole ticks, start counted from the pattern's start. Every \
         note starts inside the pattern and ends by its end; length is at least 1.\n\
         - key is the MIDI key number, 0 to 127: 60 is middle C (C4), 69 is the A above it.\n\
         - velocity is from 0.0 to 1.0.\n\
         - Notes that sound together are separate notes with the same start.\n\
         - Give at least one note and at most {MAX_NOTES}.\n\
         \n\
         Follow what the composer says the pattern is about, and fit what the request tells \
         of the song: its tempo and bar length, the track's instrument, a scale or chord to \
         stay in, the keys of a sampler kit, the track's other patterns and what the other \
         tracks play. No commentary and no code fence."
    )
}

/// The request for the pattern `setup` describes: the song's time, the track and its
/// instrument, the pattern's length, the description, and whichever context is switched on,
/// within [`OWN_NOTES`] and [`OTHER_NOTES`] quoted notes. `instruments` adds what the song
/// does not say about the tracks. `None` when the track is gone.
pub fn build(song: &Song, setup: &Setup, instruments: &Instruments) -> Option<String> {
    let track = song.track(setup.track)?;
    let timing = song.timing();
    let length = setup.length(song);
    let unknown = Instrument::default();
    let instrument = instruments.get(&track.id).unwrap_or(&unknown);

    let mut head = vec![format!(
        "Propose one pattern for the track {}.",
        track_label(track, instrument)
    )];
    head.push(format!(
        "Time: {} ticks per beat, {} beats per bar, {} bpm.",
        timing.ticks_per_beat,
        timing.beats_per_bar,
        timing.bpm_at(setup.place_at.unwrap_or(0) as f64)
    ));
    let bars = match setup.bars.clamp(1, MAX_BARS) {
        1 => "1 bar".to_owned(),
        bars => format!("{bars} bars"),
    };
    head.push(format!(
        "Length: {bars}, which is {length} ticks: notes start at tick 0 or later and end by \
         tick {length}."
    ));
    if let Some(start) = setup.place_at {
        let at = timing.position(start);
        let beat = match (at.beat, at.tick) {
            (0, 0) => String::new(),
            (beat, _) => format!(", beat {}", beat + 1),
        };
        head.push(format!("It goes at bar {}{beat} of the song.", at.bar + 1));
    }

    let about: String = setup.about.trim().chars().take(MAX_ABOUT_CHARS).collect();
    let mut parts = vec![
        head.join("\n"),
        format!("What it is about, in the composer's words:\n<<<\n{about}\n>>>"),
    ];
    parts.extend(setup.scale(song).map(scale_text));
    parts.extend(kit_text(&instrument.keys));
    if setup.own_patterns {
        parts.extend(own_patterns(track, setup.open));
    }
    if let Some(start) = setup.alongside() {
        parts.push(other_tracks(
            song,
            track.id,
            start..start + length,
            instruments,
        ));
    }
    Some(parts.join("\n\n"))
}

/// `"Lead", played by Tumeric FM`.
fn track_label(track: &Track, instrument: &Instrument) -> String {
    match instrument.name.as_str() {
        "" => format!("{:?}", track.name),
        name => format!("{:?}, played by {name}", track.name),
    }
}

/// The scale or chord to stay in, with its notes from the root up.
fn scale_text(highlight: &Highlight) -> String {
    let label = highlight_label(highlight);
    let kind = match highlight.kind {
        HighlightKind::Scale => "scale",
        HighlightKind::Chord => "chord",
    };
    let Some(classes) = highlighted_classes(highlight) else {
        return format!("Stay in the {label} {kind}.");
    };
    let notes: Vec<String> = (0..12)
        .map(|step| (highlight.root % 12 + step) % 12)
        .filter(|class| classes & (1 << class) != 0)
        .map(pitch_class)
        .collect();
    format!(
        "Stay in the {label} {kind}: use only the notes {}, in any octave.",
        notes.join(" ")
    )
}

/// The named keys of the track's sampler kit, if it has any.
fn kit_text(keys: &BTreeMap<u8, String>) -> Option<String> {
    if keys.is_empty() {
        return None;
    }
    let mut lines = vec![
        "The track's instrument is a sampler kit. These keys play its sounds; use only them:"
            .to_owned(),
    ];
    lines.extend(keys.iter().map(|(key, name)| format!("{key} {name}")));
    Some(lines.join("\n"))
}

/// The notes of `pattern` that play, each as long as it sounds, by start and then key.
fn played(pattern: &Pattern) -> Vec<Note> {
    let mut notes: Vec<Note> = pattern
        .notes
        .iter()
        .filter(|note| note.start < pattern.length)
        .map(|note| Note {
            length: note.length.min(pattern.length - note.start),
            ..*note
        })
        .collect();
    notes.sort_by_key(|note| (note.start, note.key));
    notes
}

/// Up to `left` of `notes` as rows, counted off `left`, then a line counting the rest.
fn rows(notes: &[Note], left: &mut usize) -> String {
    let shown = notes.len().min(*left);
    *left -= shown;
    let mut lines: Vec<String> = notes[..shown]
        .iter()
        .map(|n| format!("{} {} {} {:.2}", n.start, n.length, n.key, n.velocity))
        .collect();
    if shown < notes.len() {
        lines.push(format!("(and {} more notes)", notes.len() - shown));
    }
    lines.join("\n")
}

/// The track's patterns that play notes, the open one first, while [`OWN_NOTES`] last.
fn own_patterns(track: &Track, open: Option<PatternId>) -> Option<String> {
    let mut patterns: Vec<(&Pattern, Vec<Note>)> = track
        .patterns
        .iter()
        .map(|pattern| (pattern, played(pattern)))
        .filter(|(_, notes)| !notes.is_empty())
        .collect();
    if patterns.is_empty() {
        return None;
    }
    patterns.sort_by_key(|(pattern, _)| Some(pattern.id) != open);
    let mut blocks = vec![format!("The track's patterns so far, {ROWS}:")];
    let mut left = OWN_NOTES;
    let mut left_out = 0;
    for (pattern, notes) in &patterns {
        if left == 0 {
            left_out += 1;
            continue;
        }
        blocks.push(format!(
            "{:?}, {} ticks:\n{}",
            pattern.name,
            pattern.length,
            rows(notes, &mut left)
        ));
    }
    if left_out > 0 {
        blocks.push(format!("(not shown: {left_out} more of its patterns)"));
    }
    Some(blocks.join("\n\n"))
}

/// What the tracks other than `own` play within `span`, in ticks from the span's start.
fn other_tracks(song: &Song, own: TrackId, span: Range<Tick>, instruments: &Instruments) -> String {
    let playing: Vec<(&Track, Vec<Note>)> = song
        .tracks
        .iter()
        .filter(|track| track.id != own)
        .map(|track| (track, sounding(song, track.id, &span)))
        .filter(|(_, notes)| !notes.is_empty())
        .collect();
    if playing.is_empty() {
        return "No other track plays while this pattern plays.".to_owned();
    }
    let each = (OTHER_NOTES / playing.len()).max(1);
    let unknown = Instrument::default();
    let mut blocks = vec![format!(
        "What the other tracks play while this pattern plays, in this pattern's ticks, {ROWS}:"
    )];
    for (track, notes) in &playing {
        let instrument = instruments.get(&track.id).unwrap_or(&unknown);
        let shown = &notes[..notes.len().min(each)];
        // A kit's names for the keys quoted.
        let mut keys: Vec<u8> = shown.iter().map(|note| note.key).collect();
        keys.sort_unstable();
        keys.dedup();
        let named: Vec<String> = keys
            .iter()
            .filter_map(|key| Some(format!("{key} {}", instrument.keys.get(key)?)))
            .collect();
        let kit = if named.is_empty() {
            String::new()
        } else {
            format!(" ({})", named.join(", "))
        };
        let mut left = each;
        blocks.push(format!(
            "{}{kit}:\n{}",
            track_label(track, instrument),
            rows(notes, &mut left)
        ));
    }
    blocks.join("\n\n")
}

/// The notes `track`'s clips sound within `span`, in ticks from the span's start, by start
/// and then key. A note already sounding when the span starts begins at 0, and one still
/// sounding at its end is cut there.
pub fn sounding(song: &Song, track: TrackId, span: &Range<Tick>) -> Vec<Note> {
    let mut notes = Vec::new();
    for clip in song.arrangement.iter().filter(|clip| clip.track == track) {
        let Some(pattern) = song.clip_pattern(clip) else {
            continue;
        };
        let played = played(pattern);
        if played.is_empty() {
            continue;
        }
        // From the first repeat that reaches the span.
        let first = span.start.saturating_sub(clip.start) / pattern.length.max(1);
        for repeat in first..clip.repeats as Tick {
            let base = clip.start + repeat * pattern.length;
            if base >= span.end {
                break;
            }
            for note in &played {
                let (start, end) = (base + note.start, base + note.start + note.length);
                if start < span.end && end > span.start {
                    let from = start.max(span.start);
                    notes.push(Note {
                        start: from - span.start,
                        length: end.min(span.end) - from,
                        ..*note
                    });
                }
            }
        }
    }
    notes.sort_by_key(|note| (note.start, note.key));
    notes
}
