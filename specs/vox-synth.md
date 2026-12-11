# Tumeric Vox: a voice that says short things

Synthesized sounds to stand loosely in for the opening of a conversation in Tumeric Quest,
which has no voice acting: "oi", "humm", "hi", "hmm", "oh" and the like, read together with the
text on screen. Requested by the user on 2026-12-09, with these wishes: options for the
"gender" of the voice, its depth, its mood (bored, excited, happy…), its pitch and maybe its
"age", as ready-made sliders or as presets built from lower-level knobs; no need for full words
or sentences; better fidelity than the VIC-20 speech that inspired it.

Crates: `vox-core` (DSP, plain Rust) and `vox-synth` (nih-plug CLAP wrapper, parameters, egui
editor and factory presets). Bundle name "Tumeric Vox", CLAP id `tumeric-quest.vox`.

## Sound

A source and a filter, as in Klatt's formant synthesizers ("Software for a cascade/parallel
formant synthesizer", JASA 1980), at the full sample rate.

- **Folds**: one Liljencrants-Fant pulse per period, shaped by Fant's Rd ("The LF-model
  revisited", 1995): pressed and bright at 0.3, lax and soft at 2.7. Jitter and shimmer vary
  the periods; creak weakens and delays every other pulse, down to vocal fry. Breath is noise
  through the same tract, loudest while the folds are open; all breath is a whisper.
- **Tract**: formant resonators in series (state-variable, stable while they move): five that
  the articulation moves, three fixed ones above, and a gentle rise for the resonances left
  out (Klatt's higher-pole correction). A pole and a zero add the nose for m, n, ng
  and a nasal voice. A parallel branch makes the hisses (s, sh, f) and plosive bursts.
- **Articulation**: every sound has a target (formants, bandwidths, nasal coupling, voice,
  breath, hiss). The mouth glides between targets with a critically damped motion, so sounds
  run into each other, and hurried or mumbled ones do not quite arrive. An h is breath through
  the shape of the sound after it.

## What it says

Words are written one letter per sound, the way Finnish is spelled:

- Vowels `a e i o u y ä ö`, and `@` for the neutral "uh".
- Consonants `h j w v l r m n s f z p t k b d g`; `sh` (or `š`), `ng` (or `ŋ`).
- A doubled letter or `:` is long: `hmmm`, `jaa`.
- `-` is a short break, a space a longer one, `'` a glottal stop (`@'ou` is "uh-oh").
- A capital marks the stressed syllable (`aHA`); without one it is the first.
- The ending sets the melody: none is a mild fall, `.` falls, `?` rises, `!` is emphatic, `,`
  is left hanging, `~` lilts, `…` (or `..`) trails off.

The **Word** parameter picks one of about fifty built-in interjections, English and Finnish
(Oi, Hi, Hey, Oh, Hmm, Hm?, Mm-hm, Uh-huh, Uh-oh, Huh?, Aha, Wow, Psst, Shh…; Moi, Terve, No
niin, Oho, Jaa, Joo, Noh, Öö…, Hui, Voi…), or **Custom**: a text in the notation above, typed
in the editor and saved with the plugin's state. The parameter can be automated, so one track
can say different things. Presets are voices: loading one changes neither the word nor the text.

## Who says it

Sliders that each move several properties together, as they go together in people, on top of
the lower-level knobs:

| Slider | Moves |
|---|---|
| **Gender** −1 masculine … +1 feminine | pitch (±4.75 semitones), mouth size (formants ±8 %), breathiness, tension |
| **Depth** −1 thin … +1 deep | mouth size (formants ∓16 %), pitch (∓4 semitones) |
| **Age** −1 small child … 0 adult … +1 very old | child: higher pitch, smaller mouth, the genders alike; old: tremor, rough and breathy, slower, quieter |
| **Mood** and its **Amount** | Neutral, Happy, Excited, Curious, Surprised, Bored, Sleepy, Sad, Nervous, Angry, Grumpy: pitch, pitch range, pace, drawl, tension, breath, roughness, creak, tremor, smile, attack, clarity, level, and where the melody starts, peaks and ends |

Lower-level knobs: **Pitch** (semitones), **Tension** (lax … pressed), **Breath** (… whisper),
**Rough**, **Creak**, **Nasal**; **Speed**, **Expression** (how far the melody moves: 0 is a
monotone), **Inflection** (ends lower … higher), **Clarity** (mumbled … crisp), **Variation**
(each note a little different).

## Playing

- A note says the word. Middle C is the voice's own speaking pitch (about 156 Hz for a neutral
  adult); other keys shift it by semitones. Velocity is loudness.
- A word is said through whatever the key does. With **Hold** on, a held key holds the stressed
  syllable's main sound and the rest follows the release.
- **In tune** plays the key's exact pitch, with no character or melody on it, for singing. With
  Hold, vibrato and **Solo** off it is a small choir.
- **Solo** (on by default): one mouth, a new note cuts the one before. Off: up to six at once.
- Pitch bend, a choke, all-notes-off and all-sound-off behave as in the other synths.
- Mono output on both channels; an output safety stage as in Pluck. Loudness is evened out
  across low and high voices.

## Parameters

Ids are stable. Ranges and defaults are those of `vox_core::limits` and `Patch::default()`.

| Group | Ids |
|---|---|
| Character `ch_` | `gender`, `depth`, `age` (−1…1, 0), `mood` (choice, neutral), `amount` (0…1.5, 1) |
| Source `src_` | `pitch` (−24…24 st, 0), `tension` (0…1, 0.55), `breath` (0…1, 0.15), `rough` (0…1, 0.1), `creak` (0…1, 0), `nasal` (0…1, 0) |
| Speech `sp_` | `word` (choice, Oi), `speed` (0.4…2.5, 1), `expr` (0…2, 1), `infl` (−1…1, 0), `clarity` (0…1, 0.7), `vary` (0…1, 0.2), `hold` (switch, off) |
| Pitch `pit_`, `vib_` | `pit_tune` (switch, off), `pit_bend` (0…12 st, 2), `vib_depth` (0…100 cents, 0), `vib_rate` (3…9 Hz, 5.5), `vib_delay` (0…1500 ms, 250) |
| Output `out_` | `level` (0…2, 1), `solo` (switch, on) |

## Editor

The word (a list of the built-in ones, and a text box that shows the current word's spelling;
typing in it switches to Custom), a preview of the word laid out in time (its sounds, the
melody of the pitch, the levels), the character sliders, the lower-level knobs, and the pitch
and output sections; the shared preset bar.

## Factory presets

Voices to start from: an ordinary villager, a warm voice, a deep fellow, a kid, a granny, an
old-timer, a giant, an imp, a grump, a sleepyhead, a shy one, a whisper, a robot (a monotone)
and a choir.

## Not asked for

Wiring the sounds into the game (a bark when a dialogue starts) and a batch export of barks as
audio files are separate steps.
