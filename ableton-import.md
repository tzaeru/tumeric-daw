# Plugin parameter contract

The Ableton importer (`crates/als-import`) writes plugin states and automation for our plugins
directly, and songs store parameters by id. So the CLAP ids, parameter ids, ranges, defaults and
units below are a contract between the plugin crates and the importer. How the import works is in
`docs/import/`.

Where it is pinned:

- `crates/als-import/src/contract.rs` is this file as code for the plugins the importer writes:
  CLAP ids, and each parameter's kind, range and knob curve for the imported effects, Tumeric
  Sampler and Bit SFX (Tumeric FM's kinds come from `fm-params` through the importer's build
  script). `cargo test -p als-import --features verify-plugins` checks it against the plugins'
  own parameters.
- `crates/fx-plugins/src/framework/testing.rs` pins every effect's ids, ranges and defaults,
  the effects the importer does not write included.
- `crates/sampler-core/src/kit.rs` pins the Sampler's kit JSON.

Rules for changing a plugin:

- Never rename a parameter id or an enum variant id.
- Enum variants are only ever added at the end: hosts automate enums by index.
- A new parameter defaults to the value that keeps existing states sounding the same.
- After changing a parameter listed here, update this file (a new effect, or a plugin the importer
  starts to write, gets its table here) and, for a plugin the importer writes, `contract.rs`; then
  run the check above.

## State format

nih-plug stores a plugin's CLAP state as the JSON's length in bytes (u64, little-endian) followed
by the JSON (zstd off):

```json
{"version": "0.1.0",
 "params": {"cutoff": {"f32": 1000.0}, "steps_l": {"i32": 3}, "sync": {"bool": true}, "type": {"string": "lp"}},
 "fields": {"kit": "{\"zones\":[]}", "preset-name": "\"Dark Bass (imported)\""}}
```

- `params` hold plain (unnormalised) values in the units below: float params as `f32`, int params
  as `i32`, bools as `bool`, enums as `string` with the variant's id. A param missing from a state
  keeps its default.
- `fields` are persisted fields, each its value serialised as JSON text: the Sampler's `kit` (a
  JSON object, see below); `preset-name` and `preset-file` (JSON strings) for every plugin with
  presets, the preset bar's name and the user preset's file name (`docs/plugin-ui.html#presets`).
- `version` is the plugins' crate version, `0.1.0`.

Automation lanes store the value a CLAP host sees: 0..1 along the knob's curve for float params,
the step index from 0 for int, bool and enum params. Curves in the tables:

- **log**: the knob's middle is the range's geometric mean (fx-plugins' `frequency` and `skewed`).
- **mid X**: skewed so that X sits at the knob's middle (fx-plugins' `centred`).
- **skew −2** and the like: nih-plug's `FloatRange::skew_factor(-2.0)`.
- Anything else is linear.

Units: times in ms unless marked s, frequencies in Hz, gains in dB. Fractions (mix, depth, width,
...) are stored 0..1 and shown as percentages. Every effect's `mix` is a dry/wet crossfade, 0 dry,
1 wet. Enum variant ids are in quotes.

## Shared value lists

| List | Variant ids, in order |
|---|---|
| Divisions | `"8bar" "4bar" "2bar" "1" "2" "4d" "4" "4t" "8d" "8" "8t" "16" "16t" "32" "32t" "64"` (`"1"` a whole note, `d` dotted, `t` triplet). The importer writes only up to `"32"` |
| Sweep divisions | Divisions from `"8bar"` to `"16"` |
| Step grids (`grid`) | `"16" "16t" "32" "64"` |
| Synced predelays | `"0"` (none) `"64" "32t" "32" "16t" "16" "8t" "8"` |
| LFO waves | `"sine" "tri" "square" "sh"` (sample and hold) |

Sync switches default to off (the Delay's to on), so a state without one plays the free time it
was saved with.

## Tumeric Effects (`fx-plugins`, bundle "Tumeric Effects")

The importer writes these.

**Filter** — `tumeric-quest.fx.filter`

| id | range | default | meaning |
|---|---|---|---|
| `type` | `"lp" "hp" "bp" "notch"` | `"lp"` | response |
| `slope` | `"12" "24"` | `"12"` | dB per octave |
| `cutoff` | 20..20000 log | 1000 | |
| `res` | 0..1 | 0.1 | 1 is close to self-oscillation |
| `drive` | 0..24 dB | 0 | soft saturation before the filter |
| `lfo_amt` | 0..4 octaves | 0 | cutoff swing, ± this many octaves |
| `lfo_wave` | LFO waves | `"sine"` | |
| `lfo_sync` | bool | false | |
| `lfo_rate` | 0.01..20 Hz log | 1 | when not synced |
| `lfo_div` | divisions | `"1"` | one LFO cycle when synced, locked to the song position |
| `lfo_stereo` | 0..180 degrees | 0 | right channel's LFO phase offset |
| `mix` | 0..1 | 1 | |

**Delay** — `tumeric-quest.fx.delay`

| id | range | default | meaning |
|---|---|---|---|
| `sync` | bool | true | times in steps of a note value instead of ms |
| `grid` | step grids | `"16"` | the note value of one step |
| `steps_l`, `steps_r` | int 1..32 | 3, 3 | when synced |
| `ms_l`, `ms_r` | 1..2000, mid 250 | 250, 250 | when not synced |
| `feedback` | 0..0.99 | 0.4 | |
| `pingpong` | bool | false | feedback crosses between channels |
| `lowcut` | 20..20000 log | 20 | high-pass in the feedback path; 20 is off |
| `highcut` | 20..20000 log | 20000 | low-pass in the feedback path; 20000 is off |
| `wobble` | 0..1 | 0 | slow random modulation of the time, tape-like |
| `mix` | 0..1 | 0.3 | |

**Reverb** — `tumeric-quest.fx.reverb`

| id | range | default | meaning |
|---|---|---|---|
| `decay` | 0.2..20 s log | 2 | time to fall 60 dB |
| `size` | 0..1 | 0.5 | room size (early density, diffusion spread) |
| `predelay` | 0..250, mid 25 | 10 | |
| `sync` | bool | false | predelay in note values |
| `predelay_div` | synced predelays | `"64"` | predelay when synced, up to 1 s |
| `damp` | 500..20000 log | 6000 | high-frequency damping in the tail |
| `lowcut` | 20..2000 log | 100 | high-pass on the input |
| `width` | 0..1 | 1 | stereo width of the tail |
| `mix` | 0..1 | 0.25 | |

**Chorus** — `tumeric-quest.fx.chorus`

| id | range | default | meaning |
|---|---|---|---|
| `voices` | int 1..3 | 1 | delay lines per channel; 3 is an ensemble |
| `rate` | 0.01..10 Hz log | 0.8 | |
| `sync` | bool | false | |
| `div` | sweep divisions | `"2"` | one sweep when synced, locked to the song position; free at 10 Hz if faster |
| `depth` | 0..1 | 0.5 | |
| `delay` | 1..40, mid 8 | 8 | base delay |
| `feedback` | -0.95..0.95 | 0 | |
| `spread` | 0..1 | 1 | stereo LFO phase offset, 1 = 180° |
| `mix` | 0..1 | 0.5 | 1 gives vibrato |

**Drive** — `tumeric-quest.fx.drive`

| id | range | default | meaning |
|---|---|---|---|
| `curve` | `"soft" "hard" "tube" "fold" "rectify"` | `"soft"` | tanh, clip, asymmetric, sine folder, full-wave rectifier |
| `drive` | 0..48 dB | 12 | input gain into the curve |
| `tone` | -1..1 | 0 | tilt after the curve, dark to bright |
| `out` | -48..12 dB | 0 | output gain; not auto-compensated |
| `mix` | 0..1 | 1 | |

**Compressor** — `tumeric-quest.fx.compressor`

| id | range | default | meaning |
|---|---|---|---|
| `threshold` | -60..0 dB | -18 | |
| `ratio` | 1..20, skew −1.5 | 4 | 20 shows as ∞ and limits |
| `attack` | 0.1..200 log | 10 | |
| `release` | 5..2000 log | 150 | |
| `knee` | 0..12 dB | 3 | |
| `makeup` | 0..24 dB | 0 | |
| `mix` | 0..1 | 1 | parallel compression below 1 |
| `sidechain` | bool | false | detect from the sidechain input instead of the main one |

Peak-sensing, stereo-linked. A limiter is ratio 20, attack 0.1, release about 50. The plugin has a
stereo input port "Sidechain" besides the main one; the importer leaves `sidechain` off.

**EQ** — `tumeric-quest.fx.eq`

| id | range | default | meaning |
|---|---|---|---|
| `lowcut` | 20..2000 log | 20 | 12 dB/oct high-pass; 20 is off |
| `low_hz`, `low_db` | 20..1000 log; -24..24 | 120, 0 | low shelf |
| `mid_hz`, `mid_db`, `mid_q` | 100..10000 log; -24..24; 0.2..10 log | 800, 0, 0.7 | bell |
| `high_hz`, `high_db` | 1000..20000 log; -24..24 | 6000, 0 | high shelf |
| `highcut` | 1000..20000 log | 20000 | 12 dB/oct low-pass; 20000 is off |
| `out` | -24..24 dB | 0 | |

**Utility** — `tumeric-quest.fx.utility`

| id | range | default | meaning |
|---|---|---|---|
| `gain` | -60..24 dB | 0 | |
| `pan` | -1..1 | 0 | balance, the same law as the track pan |
| `width` | 0..2 | 1 | 0 mono, 1 unchanged, 2 extra wide |

**Pitch** — `tumeric-quest.fx.pitch`

| id | range | default | meaning |
|---|---|---|---|
| `semitones` | -24..24 | 0 | shift; the knob steps in whole semitones, fractions are kept |
| `fine` | -100..100 cents | 0 | |
| `grain` | 10..200 log | 60 | grain length |
| `spray` | 0..1 | 0 | random grain timing |
| `sync` | bool | false | delay in steps of a note value instead of ms |
| `grid` | step grids | `"16"` | the note value of one step |
| `steps` | int 1..32 | 2 | delay when synced |
| `ms` | 0..2000, mid 250 | 0 | delay when not synced |
| `feedback` | 0..0.95 | 0 | shifted output fed back into the shifter |
| `mix` | 0..1 | 0.5 | |

### Effects the importer does not write

Pinned all the same, so songs that use them keep loading.

**Vintage Reverb** — `tumeric-quest.fx.vintage-reverb`

| id | range | default |
|---|---|---|
| `mode` | `"room" "hall" "plate" "tap"` | `"room"` |
| `time` | 0.2..10 s log | 1.5 |
| `predelay` | 0..250, mid 25 | 0 |
| `predelay_sync` | bool | false |
| `predelay_div` | synced predelays | `"0"` |
| `tap_sync` | bool | false (Tap mode's echo spacing in note values) |
| `tap_div` | `"32" "16t" "16" "8t" "8" "4t" "8d" "4"` | `"8"` |
| `tone` | 1000..16000 log | 8000 |
| `bits` | int 8..16 | 12 |
| `rate` | 10000..40000 log | 32000 |
| `width`, `mix` | 0..1 | 1, 0.25 |

**Ambience** — `tumeric-quest.fx.ambience`

| id | range | default |
|---|---|---|
| `size`, `warmth`, `drift` | 0..1 | 0.6, 0.5, 0.5 |
| `decay` | 1..30 s log | 4.5 |
| `highcut` | 1500..12000 log | 4000 |
| `lowcut` | 50..800 log | 180 |
| `bloom` | 0..2000, mid 400 | 400 |
| `predelay` | 0..250, mid 25 | 20 |
| `sync` | bool | false |
| `predelay_div` | synced predelays | `"64"` |
| `width`, `mix` | 0..1 | 1, 0.3 |

**Tremolo** — `tumeric-quest.fx.tremolo`

| id | range | default |
|---|---|---|
| `mode` | `"tremolo" "pan"` | `"tremolo"` |
| `rate` | 0.05..20 Hz log | 4 |
| `sync` | bool | false |
| `div` | divisions | `"8"` |
| `depth` | 0..1 | 0.5 |
| `shape` | 0..1 (0 sine, 0.5 triangle, 1 rounded square) | 0 |
| `stereo` | 0..180 degrees | 0 |
| `out` | -24..12 dB | 0 |

**Ducker** — `tumeric-quest.fx.ducker`

| id | range | default |
|---|---|---|
| `threshold` | -60..0 dB | -24 (the sidechain level that starts a dip) |
| `depth` | 0..48 dB, mid 12 | 12 (how much quieter in a dip; 48 is silence) |
| `attack` | 0.1..100 log | 3 |
| `hold` | 0..500, mid 50 | 30 |
| `release` | 10..2000 log | 250 |
| `key_filter` | 20..1000 log; 1000 is off | 1000 (sidechain low-pass) |
| `listen` | bool | false (put out the filtered sidechain) |

Reacts to its stereo input port "Sidechain"; without one it passes the sound untouched.

**Tape** — `tumeric-quest.fx.tape`

| id | range | default |
|---|---|---|
| `wow`, `flutter`, `sat`, `hiss` | 0..1 | 0.3, 0.2, 0.3, 0 |
| `tone` | 1500..20000 log; 20000 is off | 7000 |
| `out` | -24..12 dB | 0 |
| `mix` | 0..1 | 1 |

**Voice** — `tumeric-quest.fx.voice`

| id | range | default |
|---|---|---|
| `gender`, `body`, `colour` | -1..1 | 0, 0, 0 (masculine to feminine, thin to deep, dark to bright) |
| `breath` | 0..1 | 0 (1 is a whisper) |
| `semitones` | -12..12 | 0 (pitch shift; the knob steps in whole semitones, fractions are kept) |
| `fine` | -100..100 cents | 0 |
| `formant` | -6..6 semitones | 0 (on top of what `gender` and `body` move) |
| `tune_to` | `"sidechain" "semitones" "scale"` | `"sidechain"` |
| `notes` | int 1..4 | 3 (the sidechain's strongest notes followed) |
| `key` | `"c" "c#" "d" "d#" "e" "f" "f#" "g" "g#" "a" "a#" "b"` | `"c"` (the key `tune_to` `"scale"` tunes to) |
| `scale` | `"major" "minor" "harmonic_minor" "major_pentatonic" "minor_pentatonic"` | `"major"` |
| `amount` | 0..1 | 0.6 (0 switches tuning off) |
| `reach` | 0.25..12 semitones log | 2 (12 reaches every note) |
| `attack` | 0..500, mid 60 | 60 |
| `smooth` | 0..500, mid 100 | 100 |
| `release` | 10..2000 log | 250 |
| `vocode` | 0..1 | 0 (1 is the sidechain's sound alone, shaped by the voice) |
| `mix` | 0..1 | 1 |

Steers toward the notes on its stereo input port "Sidechain" while `tune_to` is `"sidechain"`, and vocodes with that port's sound while `vocode` is above 0; without one it only changes the voice and tunes to semitones or a scale. Reports about 20 ms of latency.

## Tumeric Sampler (`sampler`) — `tumeric-quest.sampler`

| id | range | default |
|---|---|---|
| `volume` | -60..12 dB | 0 |
| `tune` | -24..24 semitones, on top of every zone's own | 0 |

The sounds are the persisted field `kit`, a JSON document. A missing field takes the default
shown, unknown fields are ignored:

```json
{"zones": [{
  "name": "Kick",
  "file": "/home/me/samples/kick.wav",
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
}]}
```

| field | default | meaning |
|---|---|---|
| `name` | `""` | shown in the editor; empty shows the file name |
| `file` | `""` | wav, flac, mp3, Ogg Vorbis or aiff. The plugin opens the path as written, so absolute in its state. Song files and kit files (`.tqkit`) store paths inside their folder relative to it and resolve them before the plugin sees them. A missing file leaves the zone silent |
| `key_lo`, `key_hi` | 0, 127 | keys that play the zone; 60 is middle C |
| `root` | 60 | the key that plays the sample at its own pitch |
| `vel_lo`, `vel_hi` | 1, 127 | velocities that play the zone |
| `tune` | 0 | semitones, fractional. Pitch = `2^((key - root + tune + global tune) / 12)` |
| `gain_db` | 0 | |
| `pan` | 0 | -1..1, a balance |
| `start`, `end` | 0, `null` | seconds in the file; `null` is the end of the file |
| `loop` | `null` | `{"start": s, "end": s}`, seconds in the file; wraps from end to start while the note plays |
| `mode` | `"one_shot"` | `"one_shot"` plays to the end (or until choked) whatever the note length; `"gate"` stops with the release when the note ends |
| `attack`, `decay`, `release` | 0, 0, 0.005 | seconds; `decay` 0 means no decay stage |
| `sustain` | 1 | 0..1 |
| `velocity` | 1 | 0..1: how much velocity scales the level; 0 is always full |
| `choke` | 0 | group; a zone starting cuts the other sounding zones of its group; 0 is none |
| `sample_bpm` | `null` | when set, the zone follows the song tempo without changing pitch, playing `host_bpm / sample_bpm` times faster |

Several zones may answer one key (layers). Out-of-range values are clamped when the kit plays.

## Tumeric FM (`fm-synth`) — `tumeric-quest.fm-synth`

The ids, ranges and defaults are Tumeric FM's own (`crates/fm-params/src/params.rs`; its header
explains the id scheme). Presets use the same ids and plain values, so the importer's recipes are
Tumeric FM presets (`crates/als-import/recipes/`), encoded at build time with the synth's own
parameter kinds. Envelope times are ms.

The voice filter, applied per voice before the mixer, which the subtractive recipes lean on:

| id | range | default | meaning |
|---|---|---|---|
| `flt_on` | bool | false | |
| `flt_type` | `"lp" "hp" "bp"` | `"lp"` | |
| `flt_slope` | `"12" "24"` | `"12"` | |
| `flt_cut` | 20..20000, skew −2 | 2000 | cutoff at middle C before key tracking and envelope |
| `flt_res` | 0..1 | 0.1 | |
| `flt_key` | 0..1 | 0 | key tracking; 1 moves the cutoff with the note |
| `flt_env` | -8..8 octaves | 0 | envelope depth |
| `flt_vel` | 0..1 | 0 | velocity scales the envelope depth |
| `flt_atk`, `flt_dec`, `flt_rel` | 0..30000 ms, skew −2.85 | 1, 300, 300 | the operators' envelope range |
| `flt_sus` | 0..1 | 0 | |

## Bit SFX (`bit-sfx`) — `tumeric-quest.bit-sfx`

| id | range | default | meaning |
|---|---|---|---|
| `norm_on` | bool | false | Normalize |
| `norm_mode` | `"peak-keep" "hold"` | `"peak-keep"` | not written by the importer |
| `norm_breadth` | 1..64 samples, skew −1.5 | 4 | not written by the importer |
| `norm_strength` | 0..1 | 1 | |
| `rate_on` | bool | false | sample-rate reduction (sample and hold), before the bits |
| `rate_hz` | 50..48000, skew −2 | 8000 | |
| `bits_on` | bool | true | Bittify |
| `bits` | 1..16 | 8 | fractional |
| `bits_strength` | 0..1 | 1 | |
| `tone_on` | bool | true | |
| `tone_lp` | 200..20000, skew −2 | 20000 | |
| `tone_hp` | 5..2000, skew −2 | 10 | |
| `mix` | 0..1 | 1 | |
| `out_gain` | -24..12 dB | 0 | |

## Third-party plugins

Dexed (`com.digital-suburban.dexed`, bundle `Dexed.clap`) gets the state the Live set saved, its
JUCE XML block without the VST3 wrapper's data (`crates/als-import/src/third_party.rs`).
