//! An utterance laid out in time: when the mouth aims for which shape, when the voice, the
//! breath and the hiss come and go, and the melody of the pitch.
//!
//! Three tracks of keys. A key names a target and a time constant; the performer glides to it
//! like a mouth does, so sounds run into each other and a hurried one never quite arrives.

use crate::phone::{Class, FORMANTS, Hiss, SCHWA, Shape};
use crate::text::{Ending, MAX_SEGMENTS, Segment, Utterance};
use crate::timbre::Timbre;

pub const SHAPE_WIDTH: usize = 2 * FORMANTS + 1;
pub const DRIVE_WIDTH: usize = 7;

/// A plosive's burst in milliseconds.
const BURST_MS: f32 = 8.0;
/// One beat of a trilled r: the tongue shut, then open.
const TAP_SHUT_MS: f32 = 18.0;
const TAP_OPEN_MS: f32 = 24.0;
/// A glide is centred on the boundary between two sounds: it starts this many time constants
/// early, where the response is halfway.
const HALFWAY: f32 = 1.68;
/// The furthest the melody strays from the speaking pitch, in semitones.
const PITCH_REACH: f32 = 10.0;

#[derive(Clone, Copy, Debug)]
pub struct Key<const W: usize> {
    /// Milliseconds from the start.
    pub at: f32,
    pub target: [f32; W],
    /// The glide's time constant in milliseconds; 0 jumps.
    pub tau: f32,
}

/// Keys in time order.
#[derive(Clone, Copy, Debug)]
pub struct Track<const W: usize, const N: usize> {
    keys: [Key<W>; N],
    len: usize,
}

impl<const W: usize, const N: usize> Track<W, N> {
    fn new() -> Self {
        Self {
            keys: [Key {
                at: 0.0,
                target: [0.0; W],
                tau: 0.0,
            }; N],
            len: 0,
        }
    }

    /// Adds a key after those at the same time. A full track drops it.
    fn push(&mut self, at: f32, target: [f32; W], tau: f32) {
        if self.len == N {
            return;
        }
        self.insert(at, target, tau);
    }

    /// Adds a key even to a full track, in place of its last one: the final silence.
    fn push_last(&mut self, at: f32, target: [f32; W], tau: f32) {
        self.len = self.len.min(N - 1);
        self.insert(at, target, tau);
    }

    fn insert(&mut self, at: f32, target: [f32; W], tau: f32) {
        let mut index = self.len;
        while index > 0 && self.keys[index - 1].at > at {
            self.keys[index] = self.keys[index - 1];
            index -= 1;
        }
        self.keys[index] = Key { at, target, tau };
        self.len += 1;
    }

    pub fn keys(&self) -> &[Key<W>] {
        &self.keys[..self.len]
    }

    fn keys_mut(&mut self) -> &mut [Key<W>] {
        &mut self.keys[..self.len]
    }
}

/// What sets the tract ringing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// The folds' level.
    pub voice: f32,
    /// Breath noise through the tract: h, and the puff after p, t, k.
    pub breath: f32,
    pub hiss: f32,
    pub hiss_hz: f32,
    pub hiss_q: f32,
    pub hiss_flat: f32,
    /// Creak on top of the voice's own: glottal stops and the end of a falling phrase.
    pub creak: f32,
}

impl Drive {
    fn silent(hiss: Hiss) -> Self {
        Self {
            voice: 0.0,
            breath: 0.0,
            hiss: 0.0,
            hiss_hz: hiss.peak_hz,
            hiss_q: hiss.q,
            hiss_flat: hiss.flat,
            creak: 0.0,
        }
    }

    pub fn to_array(self) -> [f32; DRIVE_WIDTH] {
        [
            self.voice,
            self.breath,
            self.hiss,
            self.hiss_hz,
            self.hiss_q,
            self.hiss_flat,
            self.creak,
        ]
    }

    pub fn from_array(values: [f32; DRIVE_WIDTH]) -> Self {
        let [voice, breath, hiss, hiss_hz, hiss_q, hiss_flat, creak] = values;
        Self {
            voice,
            breath,
            hiss,
            hiss_hz,
            hiss_q,
            hiss_flat,
            creak,
        }
    }
}

impl Shape {
    pub fn to_array(self) -> [f32; SHAPE_WIDTH] {
        let mut values = [0.0; SHAPE_WIDTH];
        values[..FORMANTS].copy_from_slice(&self.formants);
        values[FORMANTS..2 * FORMANTS].copy_from_slice(&self.bandwidths);
        values[2 * FORMANTS] = self.nasal;
        values
    }

    pub fn from_array(values: [f32; SHAPE_WIDTH]) -> Self {
        let mut shape = SCHWA;
        shape.formants.copy_from_slice(&values[..FORMANTS]);
        shape
            .bandwidths
            .copy_from_slice(&values[FORMANTS..2 * FORMANTS]);
        shape.nasal = values[2 * FORMANTS];
        shape
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Score {
    pub shape: Track<SHAPE_WIDTH, 40>,
    pub drive: Track<DRIVE_WIDTH, 160>,
    /// Semitones around the speaking pitch.
    pub pitch: Track<1, 48>,
    /// Where a held key stops the clock: in the stressed syllable's main sound.
    pub hold_at: f32,
    /// When everything has died away.
    pub end: f32,
}

impl Score {
    pub fn empty() -> Self {
        Self {
            shape: Track::new(),
            drive: Track::new(),
            pitch: Track::new(),
            hold_at: 0.0,
            end: 0.0,
        }
    }

    /// Lays `utterance` out for a voice: its rate, its clarity, its melody.
    pub fn compile(utterance: &Utterance, timbre: &Timbre) -> Self {
        let mut score = Self::empty();
        if utterance.is_empty() {
            return score;
        }
        let layout = Layout::new(utterance, timbre);
        layout.articulate(&mut score);
        layout.fade_out(&mut score);
        layout.intone(&mut score);
        score.hold_at = layout.hold_at();
        score
    }

    /// When each of `utterance`'s sounds starts, in milliseconds, as [`Score::compile`] lays
    /// them out; the entry after the last sound is when it ends. For drawing the word.
    pub fn sound_starts(utterance: &Utterance, timbre: &Timbre) -> [f32; MAX_SEGMENTS + 1] {
        Layout::new(utterance, timbre).starts
    }
}

/// Where each sound and each syllable's carrier falls in time.
struct Layout<'a> {
    utterance: &'a Utterance,
    timbre: &'a Timbre,
    /// Sound `i` lasts from `starts[i]` to `starts[i + 1]`.
    starts: [f32; MAX_SEGMENTS + 1],
    /// Per syllable: where its carrier starts and ends, and where its first sound ends.
    nucleus: [(f32, f32, f32); MAX_SEGMENTS],
}

impl<'a> Layout<'a> {
    fn new(utterance: &'a Utterance, timbre: &'a Timbre) -> Self {
        let mut layout = Self {
            utterance,
            timbre,
            starts: [0.0; MAX_SEGMENTS + 1],
            nucleus: [(f32::MAX, 0.0, 0.0); MAX_SEGMENTS],
        };
        for (index, segment) in utterance.segments().iter().enumerate() {
            let start = layout.starts[index];
            let end = start + layout.duration(segment);
            layout.starts[index + 1] = end;
            if segment.nucleus {
                let nucleus = &mut layout.nucleus[segment.syllable as usize];
                if nucleus.0 == f32::MAX {
                    *nucleus = (start, end, end);
                }
                nucleus.1 = end;
            }
        }
        layout
    }

    fn segments(&self) -> &'a [Segment] {
        self.utterance.segments()
    }

    fn last_syllable(&self) -> u8 {
        self.utterance.syllables.saturating_sub(1)
    }

    fn end(&self) -> f32 {
        self.starts[self.segments().len()]
    }

    fn duration(&self, segment: &Segment) -> f32 {
        let spec = segment.phone.spec();
        let mut ms = spec.ms * segment.length;
        if segment.nucleus {
            if segment.syllable == self.utterance.stressed {
                ms *= 1.15;
            }
            if segment.syllable == self.last_syllable() {
                ms *= final_stretch(self.utterance.ending) * self.timbre.drawl;
            }
        }
        match spec.class {
            Class::Plosive => ms += BURST_MS + segment.phone.puff_ms(),
            Class::Trill => ms = taps(segment) as f32 * (TAP_SHUT_MS + TAP_OPEN_MS),
            _ => {}
        }
        ms / self.timbre.rate.max(0.1)
    }

    /// The shape sound `index` aims for. Sounds without one borrow the next one's, so the
    /// mouth is ready when an h or a pause ends.
    fn shape(&self, index: usize) -> Shape {
        let segments = self.segments();
        let own = |i: usize| segments[i].phone.class().has_shape();
        let Some(source) = (index..segments.len())
            .find(|&i| own(i))
            .or_else(|| (0..index).rev().find(|&i| own(i)))
        else {
            return SCHWA;
        };
        let segment = &segments[source];
        let spec = segment.phone.spec();
        let mut shape = spec.shape;
        if spec.class == Class::Vowel {
            // A mumbled vowel stays near the mouth's resting shape, an unstressed one more so.
            let unstressed = segment.syllable != self.utterance.stressed;
            let lazy = 1.0 - self.timbre.clarity;
            let slack = 0.5 * lazy * lazy + if unstressed { 0.06 } else { 0.0 };
            shape = shape.toward(&SCHWA, slack.min(1.0));
        }
        if segments[index].phone.class() == Class::Breath {
            // An open glottis damps the first formant and lifts it a little.
            shape.formants[0] *= 1.1;
            shape.bandwidths[0] = 300.0;
        }
        shape
    }

    /// The hiss of the next sound that makes one, so the narrowing is set before it sounds.
    fn upcoming_hiss(&self, index: usize) -> Hiss {
        let segments = self.segments();
        let hisses = |segment: &&Segment| segment.phone.spec().hiss.level > 0.0;
        segments[index..]
            .iter()
            .find(hisses)
            .or_else(|| segments[..index].iter().rev().find(hisses))
            .map_or(Hiss::NONE, |segment| segment.phone.spec().hiss)
    }

    fn level(&self, syllable: u8) -> f32 {
        let stress = if syllable == self.utterance.stressed {
            1.0
        } else {
            0.7
        };
        match self.utterance.ending {
            Ending::Exclaim => 1.15 * stress,
            _ => stress,
        }
    }

    fn articulate(&self, score: &mut Score) {
        let segments = self.segments();
        // Glides slow down with a lazy mouth and a slow voice.
        let pace = (1.45 - 0.6 * self.timbre.clarity) / self.timbre.rate.max(0.1).sqrt();
        let mut previous: Option<(Class, f32)> = None;
        for (index, segment) in segments.iter().enumerate() {
            let spec = segment.phone.spec();
            let (start, end) = (self.starts[index], self.starts[index + 1]);
            let (lead, tau) = transition(previous, spec.class, end - start, pace);
            let at = (start - lead).max(0.0);
            score.shape.push(at, self.shape(index).to_array(), tau);
            self.drive(score, index, previous.map(|(class, _)| class));
            previous = Some((spec.class, end - start));
        }
    }

    fn drive(&self, score: &mut Score, index: usize, previous: Option<Class>) {
        let segments = self.segments();
        let segment = &segments[index];
        let spec = segment.phone.spec();
        let (start, end) = (self.starts[index], self.starts[index + 1]);
        let level = self.level(segment.syllable);
        let quiet = Drive::silent(self.upcoming_hiss(index));
        let mut push =
            |at: f32, drive: Drive, tau: f32| score.drive.push(at, drive.to_array(), tau);
        let voiced = |class: Option<Class>| {
            matches!(
                class,
                Some(Class::Vowel | Class::Glide | Class::Trill | Class::Nasal)
            )
        };
        let next = segments.get(index + 1).map(|s| s.phone.class());
        match spec.class {
            Class::Vowel | Class::Glide | Class::Nasal => {
                let tau = match previous {
                    None | Some(Class::Pause) => self.timbre.attack_ms,
                    Some(Class::GlottalStop) => 4.0,
                    Some(Class::Plosive) => 6.0,
                    Some(Class::Breath) => 12.0,
                    _ => 10.0,
                };
                let voice = spec.voice * level;
                push(start, Drive { voice, ..quiet }, tau);
            }
            Class::Trill => {
                let rate = self.timbre.rate.max(0.1);
                let (shut, open) = (TAP_SHUT_MS / rate, TAP_OPEN_MS / rate);
                for tap in 0..taps(segment) {
                    let at = start + tap as f32 * (shut + open);
                    let voice = spec.voice * level;
                    push(
                        at,
                        Drive {
                            voice: 0.25 * voice,
                            ..quiet
                        },
                        3.0,
                    );
                    push(at + shut, Drive { voice, ..quiet }, 4.0);
                }
            }
            Class::Breath => {
                // Between voiced sounds an h is murmured rather than voiceless.
                let murmur = voiced(previous) && voiced(next);
                let breath = match next {
                    None => 0.6,
                    // Breath through the nose is faint; "hm" leans on it.
                    Some(Class::Nasal) => 2.5,
                    Some(_) => 0.9,
                };
                let drive = Drive {
                    voice: if murmur { 0.3 * level } else { 0.0 },
                    breath: breath * level,
                    ..quiet
                };
                push(start, drive, 9.0);
            }
            Class::Fricative => {
                let drive = Drive {
                    voice: spec.voice * level,
                    hiss: spec.hiss.level * level,
                    ..quiet
                };
                push(start, drive, 10.0);
            }
            Class::Plosive => {
                let rate = self.timbre.rate.max(0.1);
                let (burst, puff) = (BURST_MS / rate, segment.phone.puff_ms() / rate);
                let release = end - burst - puff;
                let closure = Drive {
                    voice: spec.voice * level,
                    ..quiet
                };
                push(start, closure, 5.0);
                let hiss = spec.hiss.level * level;
                push(release, Drive { hiss, ..quiet }, 1.5);
                let after = Drive::silent(self.upcoming_hiss(index + 1));
                let breath = if puff > 0.0 { 0.5 * level } else { 0.0 };
                push(release + burst, Drive { breath, ..after }, 3.0);
            }
            Class::GlottalStop => push(
                start,
                Drive {
                    creak: 1.0,
                    ..quiet
                },
                6.0,
            ),
            Class::Pause => push(start, quiet, 20.0),
        }
    }

    /// The end of the word: a falling phrase sinks and creaks through its last sound, and
    /// everything lets go.
    fn fade_out(&self, score: &mut Score) {
        let ending = self.utterance.ending;
        let (start, end, _) = self.nucleus[self.last_syllable() as usize];
        let sink = match ending {
            Ending::Plain | Ending::Statement => Some((0.75, self.timbre.final_creak, 0.08)),
            Ending::Trailing => Some((0.6, self.timbre.final_creak + 0.1, 0.2)),
            _ => None,
        };
        if let Some((voice, creak, breath)) = sink {
            let from = start + 0.6 * (end - start);
            let sunk = |mut drive: Drive| {
                drive.breath += breath * drive.voice;
                drive.voice *= voice;
                drive.creak = (drive.creak + creak).min(1.0);
                drive
            };
            let before = score.drive.keys().iter().rev().find(|key| key.at < from);
            let current = before.map(|key| key.target);
            for key in score.drive.keys_mut().iter_mut().filter(|k| k.at >= from) {
                key.target = sunk(Drive::from_array(key.target)).to_array();
            }
            if let Some(current) = current {
                let target = sunk(Drive::from_array(current)).to_array();
                score.drive.push(from, target, 40.0);
            }
        }
        let release = match ending {
            Ending::Exclaim => 18.0,
            Ending::Question => 25.0,
            Ending::Trailing => 80.0,
            _ => 30.0,
        } * self.timbre.drawl.sqrt();
        let last = score.drive.keys().last().map(|key| key.target);
        let hiss = last.map_or(Hiss::NONE, |target| {
            let drive = Drive::from_array(target);
            Hiss {
                level: 0.0,
                peak_hz: drive.hiss_hz,
                q: drive.hiss_q,
                flat: drive.hiss_flat,
            }
        });
        score
            .drive
            .push_last(self.end(), Drive::silent(hiss).to_array(), release);
        score.end = self.end() + 10.0 * release;
    }

    /// The melody: a level per syllable, highest on the stressed one, and the movement the
    /// ending asks for on the last.
    fn intone(&self, score: &mut Score) {
        let timbre = self.timbre;
        let ending = self.utterance.ending;
        let stressed = self.utterance.stressed;
        let last = self.last_syllable();
        let peak = match ending {
            Ending::Exclaim => 4.5,
            Ending::Question => -0.5,
            Ending::Lilt => 3.0,
            Ending::Trailing => 0.5,
            _ => 2.0,
        };
        let level = |syllable: u8| {
            if syllable < stressed {
                -1.5
            } else if syllable == stressed {
                peak + timbre.peak
            } else if ending == Ending::Question {
                -1.0
            } else {
                (peak - 3.0 * (syllable - stressed) as f32).max(-2.5)
            }
        };
        let range = timbre.range;
        // However theatrical the voice, the melody stays within about an octave either way.
        let mut push = |at: f32, semitones: f32, tau: f32| {
            let bounded = PITCH_REACH * (semitones * range / PITCH_REACH).tanh();
            score.pitch.push(at.max(0.0), [bounded], tau);
        };
        // Voices scoop up into their first note.
        push(0.0, level(0) - 1.0 + timbre.onset, 0.0);
        for syllable in 0..=last {
            // The pitch moves while the syllable's first consonants are said, to be there for
            // its vowel.
            let start = self.nucleus[syllable as usize].0;
            if start != f32::MAX {
                push(start - 55.0, level(syllable), 22.0);
            }
        }

        let (start, end, _) = self.nucleus[last as usize];
        let length = end - start;
        let from = level(last);
        // Where in the last sound the pitch turns, and to what: one turn, or two.
        let single = |position: f32, target: f32| ([(position, target), (1.0, target)], 1);
        let (turns, count) = match ending {
            Ending::Plain => single(0.3, from - 3.0),
            Ending::Statement => single(0.25, from - 5.0),
            Ending::Exclaim => single(0.3, from - 7.5),
            Ending::Question => single(0.3, 6.5),
            Ending::Continuing => ([(0.15, from - 2.5), (0.55, from + 1.5)], 2),
            Ending::Lilt => ([(0.25, from - 4.0), (0.6, from + 0.5)], 2),
            Ending::Trailing => single(0.3, from - 2.5),
        };
        for (index, &(position, target)) in turns[..count].iter().enumerate() {
            let is_last = index + 1 == count;
            let until = if is_last { 1.0 } else { turns[index + 1].0 };
            let bias = if is_last { 1.0 } else { 0.5 } * timbre.ending;
            let tau = match ending {
                Ending::Trailing => 90.0,
                _ => (0.22 * (until - position) * length).clamp(22.0, 70.0),
            };
            push(start + position * length, target + bias, tau);
        }
    }

    fn hold_at(&self) -> f32 {
        let (start, _, first_end) = self.nucleus[self.utterance.stressed as usize];
        if start == f32::MAX {
            return 0.0;
        }
        start + 0.6 * (first_end - start)
    }
}

/// How a sound is approached: how long before its start the mouth sets off, and the glide's
/// time constant. `pace` stretches the glides between open sounds.
fn transition(previous: Option<(Class, f32)>, class: Class, length: f32, pace: f32) -> (f32, f32) {
    let Some((before, before_length)) = previous else {
        return (0.0, 0.0);
    };
    if before.is_open() && class.is_open() {
        let tau = if before == Class::Vowel && class == Class::Vowel {
            (0.2 * before_length.min(length)).clamp(20.0, 55.0)
        } else {
            16.0
        } * pace;
        return ((HALFWAY * tau).min(0.6 * before_length), tau);
    }
    match (before, class) {
        // The lips or the tongue shut quickly, and the murmur's own resonances take over.
        (_, Class::Nasal) => (8.0, 8.0),
        (Class::Nasal, _) => (0.0, 9.0),
        (_, Class::GlottalStop | Class::Pause) => (0.0, 15.0),
        (_, Class::Fricative | Class::Plosive) => (14.0, 12.0),
        _ => (0.0, 12.0),
    }
}

fn final_stretch(ending: Ending) -> f32 {
    match ending {
        Ending::Exclaim => 1.1,
        Ending::Question => 1.35,
        Ending::Lilt => 1.6,
        Ending::Trailing => 1.7,
        _ => 1.3,
    }
}

/// Beats of a trilled r: two, and more for a long one.
fn taps(segment: &Segment) -> usize {
    (segment.length * 2.0).round().clamp(2.0, 8.0) as usize
}
