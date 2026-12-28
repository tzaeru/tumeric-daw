//! The cables between tracks as the audio thread runs them, prepared on the main thread from
//! the song's wiring ([`song::Track::output`] and the fields beside it), its mutes and solos,
//! and the latency plan.

use crate::latency::Plan;
use song::{Audibility, Song, Tick, TrackId};

/// No such track, for [`NoteCable`]'s places.
pub(crate) const NOWHERE: u16 = u16::MAX;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Routing {
    /// The order to render the tracks in, each after those it hears.
    pub order: Vec<TrackId>,
    pub sound: Vec<SoundCable>,
    pub notes: Vec<NoteCable>,
}

/// A track's sound after its fader, on its way to another track or the master bus.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SoundCable {
    pub from: TrackId,
    /// `None`: the master bus.
    pub to: Option<TrackId>,
    /// The track's output, rather than one of its sends.
    pub output: bool,
    /// Zero while mutes or solos silence it.
    pub gain: f32,
    /// How long the sound waits for the latest one that goes to the same place, in frames.
    pub delay: usize,
}

/// A track's notes on their way to another track's instrument.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NoteCable {
    pub from: TrackId,
    pub to: TrackId,
    /// Closed, it starts no more notes, but still ends those it started.
    pub open: bool,
    /// Where `from` is among the song's tracks and `to` among the engine's; the audio thread
    /// keeps them up to date.
    pub source: u16,
    pub target: u16,
}

impl Routing {
    /// The cables between the tracks of `song` that are in `order`, with the delays of `plan`,
    /// which was made for that order.
    pub fn new(song: &Song, order: &[TrackId], plan: &Plan, heard: &Audibility) -> Self {
        let place = |id: TrackId| order.iter().position(|o| *o == id);
        let mut sound = Vec::new();
        let mut notes = Vec::new();
        for track in &song.tracks {
            let Some(from) = place(track.id) else {
                continue;
            };
            let sends = track.sends.iter().map(|s| (Some(s.track), s.gain(), false));
            for (to, gain, output) in [(track.output, 1.0, true)].into_iter().chain(sends) {
                let input = match to.map(place) {
                    None => plan.mix,
                    Some(Some(to)) if to > from => plan.tracks[to].input,
                    // The track is not there, or a loop: nothing comes through.
                    Some(_) => continue,
                };
                let open = heard.sound(track.id, to);
                sound.push(SoundCable {
                    from: track.id,
                    to,
                    output,
                    gain: if open { gain } else { 0.0 },
                    delay: plan.held_back(from, input),
                });
            }
            let played = track.plays.iter().filter(|to| **to != track.id);
            notes.extend(
                played
                    .filter(|to| place(**to).is_some())
                    .map(|to| NoteCable {
                        from: track.id,
                        to: *to,
                        open: heard.notes(track.id, *to),
                        source: NOWHERE,
                        target: NOWHERE,
                    }),
            );
        }
        Self {
            order: order.to_vec(),
            sound,
            notes,
        }
    }

    /// Whether `self` has a note cable between the same tracks as `cable`.
    pub fn has_notes(&self, cable: &NoteCable) -> bool {
        let same = |c: &NoteCable| c.from == cable.from && c.to == cable.to;
        self.notes.iter().any(same)
    }
}

/// Which sequenced note: notes of several tracks may play one instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoteId {
    /// The track it is drawn on.
    pub track: TrackId,
    /// The song tick it is drawn on, which its on and off both name.
    pub tick: Tick,
}
