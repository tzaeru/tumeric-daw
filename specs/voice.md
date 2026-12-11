# Tumeric Voice

An effect for recorded voice lines. The request, as written (2026-12-10):

> Create a plugin for modulating voice lines. E.g. if I sample my own singing/spoken word, I
> could use the plugin to:
>
> - Modify the tone of the voice, e.q. make it more feminine, darker, more masculine, deeper,
>   thinner, so forth; this should be possible and you may download some example sample wavs
>   of e.g. female voice.
> - Side channel for gently pushing it towards the primary notes on another line of music,
>   with attack/smooth/release factored in. A bit like a vocoder, but a bit more subtle and
>   more modern.

## Decisions

**Where it lives.** One more effect in the Tumeric Effects bundle (`fx-core::voice`,
`fx-plugins::voice`): the bundle's framework already gives an effect a sidechain input, a
live view, presets and latency reporting, and Music Maker already routes a track's sound to
another track's effect as its sidechain.

**One voice at a time.** The effect follows a single pitch. A choir or a chord has none to
follow and passes through with only its formants and tone changed.

**Pitch and formants apart.** The voice is re-laid one glottal cycle at a time
(pitch-synchronous overlap-add). How far apart the cycles go sets the pitch; how fast each
is played sets the formants. A phase vocoder was the alternative: it needs twice the latency
and smears a voice's pulses.

**Tone as sliders.**

| Slider | From | To | What it turns |
|---|---|---|---|
| Gender | masculine | feminine | Formants ±3 semitones (a woman's vocal tract is about a sixth shorter), a little chest and upper harmonics the other way, some air on the feminine side |
| Body | thin | deep | Formants 1.5 semitones down, lows up; the opposite for thin |
| Colour | dark | bright | A high shelf, ±9 dB |
| Breath | voice | whisper | The voice multiplied by slow noise, which keeps its vowels and loses its pitch |
| Formant | −6 | +6 semitones | The formants alone, on top of Gender and Body |

**Gender does not move the pitch.** A sung melody has to stay in key, so pitch is its own
knob (Pitch in semitones, Fine in cents). For speech, Gender with about 8 semitones of Pitch
gives a pitch and formants close to those measured on real speakers of the other sex; for
singing, an octave.

**The sidechain is sound, heard as notes.** The other line of music comes in as audio. A
bank of narrow resonators, one per semitone, finds its strongest notes as pitch classes (C,
C♯, D…) in any octave, so a bass line, a pad or a lead can all guide the voice in the voice's
own octave. *Tune to* can also be the nearest semitone, with no sidechain. Notes sent as MIDI
would be exact, but Music Maker sends effects no notes: a follow-up.

**Gentle by default.** Amount is how much of the way to the note the voice moves (60 %).
Reach is how far away a note may be and still pull (2 semitones); further notes leave the
voice alone. Attack is how long the tuner takes to take hold of a new phrase, Smooth how
slowly the shift follows the voice (long keeps vibrato and slides, short flattens them),
Release how long it takes to let go once the sidechain stops or its notes are out of reach.
The tuner keeps to the note it is aiming for until another is clearly closer, so vibrato
half way between two notes is not thrown from one to the other. Whether a note is within
reach is judged by where the voice sits, not by every wobble, and the reach has a soft edge:
a note near it is pulled part of the way.

**Latency.** 20 ms, one and a half cycles of the lowest pitch followed (75 Hz), reported to
the host. Music Maker does not make up for plugin latency yet.

## Checked how

By measurement, not by ear: on a synthetic sung vowel (pitch shifts exact to 0.02 semitones
with the formants within 4 %, formant shifts within 4 %, neutral settings transparent), on an
off-key test melody with vibrato against chords, chords with drums and a bass line, and on
public speech recordings (CMU Arctic, two women and two men; not kept in the repo), where
Gender with Pitch moved the measured pitch and first three formants to the other sex's range.
