//! What to say, written the way a Finn would spell it: one letter per sound.
//!
//! - Vowels `a e i o u y ä ö`, and `@` for the neutral "uh".
//! - Consonants `h j w v l r m n s f z p t k b d g`; `sh` or `š`, and `ng` or `ŋ`.
//! - A doubled letter or `:` makes a sound long: `hmmm`, `jaa`, `o:`.
//! - `-` is a short break, a space a longer one, `'` a glottal stop (`@'ou` is "uh-oh").
//! - A capital letter marks the stressed syllable: `aHA`. Without one it is the first.
//! - The ending sets the melody: `.` falls, `?` rises, `!` is emphatic, `,` is left hanging,
//!   `~` lilts and `…` (or `..`) trails off.
//!
//! Anything else is skipped. Parsing allocates nothing.

use crate::phone::{Class, Phone};

pub const MAX_SEGMENTS: usize = 32;
/// Each repeat of a letter adds this much of the sound's length.
const LENGTHENING: f32 = 1.0;
const LONGEST: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub phone: Phone,
    /// 1 is the sound's usual length.
    pub length: f32,
    pub syllable: u8,
    /// The sound carries its syllable: its vowels, or its hum when it has none.
    pub nucleus: bool,
}

/// The melody the punctuation asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    /// No punctuation: a mild fall.
    #[default]
    Plain,
    Statement,
    Question,
    Exclaim,
    Continuing,
    Lilt,
    Trailing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Utterance {
    segments: [Segment; MAX_SEGMENTS],
    len: usize,
    pub syllables: u8,
    pub stressed: u8,
    pub ending: Ending,
}

impl Default for Utterance {
    fn default() -> Self {
        Self {
            segments: [Segment {
                phone: Phone::Pause,
                length: 1.0,
                syllable: 0,
                nucleus: false,
            }; MAX_SEGMENTS],
            len: 0,
            syllables: 0,
            stressed: 0,
            ending: Ending::Plain,
        }
    }
}

impl Utterance {
    pub fn parse(text: &str) -> Self {
        let mut parser = Parser::default();
        let mut letters = text.chars().peekable();
        while let Some(letter) = letters.next() {
            let next = letters.peek().map(|c| c.to_ascii_lowercase());
            if parser.letter(letter, next) {
                letters.next();
            }
        }
        parser.finish()
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments[..self.len]
    }

    /// Nothing to say.
    pub fn is_empty(&self) -> bool {
        self.segments().iter().all(|s| is_gap(s.phone))
    }
}

#[derive(Default)]
struct Parser {
    utterance: Utterance,
    /// The first sound written with a capital.
    capital: Option<usize>,
    /// A break owed before the next sound: punctuation in the middle of the text.
    owed_pause: bool,
    dots: u32,
}

impl Parser {
    /// Takes one letter; returns whether it used up the next one too (`sh`, `ng`).
    fn letter(&mut self, letter: char, next: Option<char>) -> bool {
        let lower = lowercase(letter);
        if lower != '.' {
            self.dots = 0;
        }
        let (phone, took_next) = match (lower, next) {
            ('s', Some('h')) => (Phone::Sh, true),
            ('n', Some('g')) => (Phone::Ng, true),
            // Finnish nk is [ŋk].
            ('n', Some('k')) => (Phone::Ng, false),
            ('x', _) => {
                self.sound(Phone::K, letter);
                (Phone::S, false)
            }
            // After `sh`, more h's draw the hush out.
            ('h', _) if self.last_phone() == Some(Phone::Sh) => {
                self.lengthen();
                return false;
            }
            (':', _) => {
                self.lengthen();
                return false;
            }
            _ => match phone_of(lower) {
                Some(phone) => (phone, false),
                None => {
                    self.punctuation(lower);
                    return false;
                }
            },
        };
        self.sound(phone, letter);
        took_next
    }

    fn punctuation(&mut self, mark: char) {
        let ending = match mark {
            '.' => {
                self.dots += 1;
                if self.dots > 1 {
                    Ending::Trailing
                } else {
                    Ending::Statement
                }
            }
            '…' => Ending::Trailing,
            '?' => Ending::Question,
            '!' => Ending::Exclaim,
            ',' => Ending::Continuing,
            '~' => Ending::Lilt,
            _ => return,
        };
        self.utterance.ending = ending;
        self.owed_pause = true;
    }

    fn sound(&mut self, phone: Phone, letter: char) {
        if std::mem::take(&mut self.owed_pause) && self.utterance.len > 0 {
            self.push(Phone::Pause, 2.0);
        }
        let repeats = self.last_phone() == Some(phone);
        match phone {
            Phone::Pause if self.utterance.len == 0 => return,
            // A longer silence rather than two.
            Phone::Pause if repeats => self.lengthen(),
            Phone::Pause => self.push(phone, if letter == ' ' { 2.0 } else { 1.0 }),
            _ if repeats => self.lengthen(),
            _ => self.push(phone, 1.0),
        }
        if letter.is_uppercase() && self.capital.is_none() {
            self.capital = Some(self.utterance.len.saturating_sub(1));
        }
    }

    fn push(&mut self, phone: Phone, length: f32) {
        let utterance = &mut self.utterance;
        if utterance.len < MAX_SEGMENTS {
            utterance.segments[utterance.len] = Segment {
                phone,
                length,
                syllable: 0,
                nucleus: false,
            };
            utterance.len += 1;
        }
    }

    fn last_phone(&self) -> Option<Phone> {
        self.utterance.segments().last().map(|s| s.phone)
    }

    fn lengthen(&mut self) {
        let len = self.utterance.len;
        if let Some(last) = self.utterance.segments[..len].last_mut() {
            last.length = (last.length + LENGTHENING).min(LONGEST);
        }
    }

    fn finish(mut self) -> Utterance {
        let utterance = &mut self.utterance;
        while utterance.len > 0 && is_gap(utterance.segments[utterance.len - 1].phone) {
            utterance.len -= 1;
        }
        syllabify(utterance);
        let stressed = self.capital.filter(|&index| index < utterance.len);
        utterance.stressed = stressed.map_or(0, |index| utterance.segments[index].syllable);
        self.utterance
    }
}

fn lowercase(letter: char) -> char {
    letter.to_lowercase().next().unwrap_or(letter)
}

fn phone_of(letter: char) -> Option<Phone> {
    use Phone::*;
    Some(match letter {
        'a' => A,
        'e' => E,
        'i' => I,
        'o' | 'å' => O,
        'u' => U,
        'y' => Y,
        'ä' => Ae,
        'ö' => Oe,
        '@' | 'ə' => Schwa,
        'j' => J,
        'w' => W,
        'v' => V,
        'l' => L,
        'r' => R,
        'm' => M,
        'n' => N,
        'ŋ' => Ng,
        'h' => H,
        's' => S,
        'š' => Sh,
        'f' => F,
        'z' => Z,
        'p' => P,
        't' => T,
        'k' | 'c' | 'q' => K,
        'b' => B,
        'd' => D,
        'g' => G,
        '\'' | '’' | 'ʔ' => Stop,
        '-' | ' ' => Pause,
        _ => return None,
    })
}

fn is_gap(phone: Phone) -> bool {
    matches!(phone, Phone::Pause | Phone::Stop)
}

/// Numbers the syllables and marks what carries each. Breaks split the text into chunks; in a
/// chunk every run of vowels is a syllable, with the consonants before it; a chunk without
/// vowels (`mm`, `pst`) is one syllable carried by its most sonorous sound.
fn syllabify(utterance: &mut Utterance) {
    let len = utterance.len;
    let segments = &mut utterance.segments[..len];
    let mut syllable = 0u8;
    let mut start = 0;
    while start < len {
        if is_gap(segments[start].phone) {
            segments[start].syllable = syllable;
            start += 1;
            continue;
        }
        let end = (start..len)
            .find(|&i| is_gap(segments[i].phone))
            .unwrap_or(len);
        syllable = chunk(&mut segments[start..end], syllable);
        start = end;
    }
    utterance.syllables = syllable;
}

/// Numbers one chunk's syllables from `first` and returns the next free number.
fn chunk(segments: &mut [Segment], first: u8) -> u8 {
    let is_vowel = |segment: &Segment| segment.phone.class() == Class::Vowel;
    if !segments.iter().any(is_vowel) {
        let carrier = (0..segments.len())
            .max_by(|&a, &b| {
                let weight = |i: usize| sonority(segments[i].phone) * segments[i].length;
                weight(a).total_cmp(&weight(b)).then(b.cmp(&a))
            })
            .unwrap_or(0);
        for (index, segment) in segments.iter_mut().enumerate() {
            segment.syllable = first;
            segment.nucleus = index == carrier;
        }
        return first + 1;
    }
    let mut syllable = first;
    for index in 0..segments.len() {
        let vowel = is_vowel(&segments[index]);
        let after_vowel = index > 0 && is_vowel(&segments[index - 1]);
        // A consonant after a vowel starts the next syllable if another vowel follows.
        if !vowel && after_vowel && segments[index..].iter().any(is_vowel) {
            syllable += 1;
        }
        segments[index].syllable = syllable;
        segments[index].nucleus = vowel;
    }
    syllable + 1
}

/// How well a sound without a vowel carries a syllable.
fn sonority(phone: Phone) -> f32 {
    match phone.class() {
        Class::Vowel => 5.0,
        Class::Nasal => 4.0,
        Class::Glide | Class::Trill => 3.0,
        Class::Fricative => 2.0,
        Class::Breath => 1.0,
        _ => 0.5,
    }
}
