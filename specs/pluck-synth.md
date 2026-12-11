# Tumeric Pluck: a physically modelled plucked and struck string synth

Lute, harp, hammered dulcimer, kantele, mandolin and a soft plucked bass for Tumeric Quest's
music, in the spirit of King's Quest IV, Loom and The Bard's Tale. Requested by the user on
2026-10-26. The sampler has harp and nylon guitar but no lute, dulcimer or kantele, and LA's
*Lute pluck* only approximates one; a string model gives every note a natural decay, a
brighter tone when played harder, and a body that resonates.

Crates: `pluck-core` (DSP, plain Rust) and `pluck-synth` (nih-plug CLAP wrapper, parameters,
egui editor and factory presets). Bundle name "Tumeric Pluck", CLAP id `tumeric-quest.pluck`.

## String

Each string is a digital waveguide (extended Karplus-Strong). Background: Jaffe and Smith,
"Extensions of the Karplus-Strong Plucked-String Algorithm" (CMJ 1983); Välimäki, Huopaniemi,
Karjalainen and Jánosy, "Physical Modeling of Plucked String Instruments with Application to
Real-Time Sound Synthesis" (JAES 1996); J. O. Smith, *Physical Audio Signal Processing*.

- **Loop**: a delay line, a loss filter and a fractional delay for tuning (Thiran allpass or
  Lagrange). Tuning holds to ±2 cents over MIDI 28–100, including the delay the filters add.
- **Decay**: the loop gain comes from a decay time (T60), so a note's length does not depend on
  its pitch. **Damping** sets how much faster the highs die than the lows.
- **Stiffness**: a dispersion allpass chain stretches the partials (inharmonicity coefficient
  B), for metal strings such as the dulcimer's and kantele's.
- **Courses**: 1–3 strings per note, detuned by a few cents from each other, so they beat as
  a lute's or mandolin's double courses and a dulcimer's triple courses do. **Spread** pans
  them apart.

## Excitation

- **Pluck**: a short displacement (shaped noise or a triangle) through a brightness low-pass.
  **Hardness** goes from a soft finger to a plectrum. **Position** is a comb `1 − z^(−βN)`, so
  plucking at 1/5 of the string suppresses the 5th harmonic.
- **Strike**: a hammer for the dulcimer. It is a force pulse whose width sets hardness (a short
  pulse is bright) and is placed at Position like a pluck.
- **Velocity** scales the level and the brightness, as Jaffe and Smith's dynamics filter does.
- **Retrigger**: replaying a note that still rings excites the same string again, with no
  restart or click.

## Release

- On note-off, a damper fades the string over the **Release** time, highs first, as a finger or
  damper mutes it.
- **Let ring** leaves the strings undamped, as on a harp, kantele or dulcimer. The note then
  decays at its own T60, and its voice ends once it is inaudible.

## Tremolo picking

For the mandolin: while a note is held it is plucked again and again.
- The rate is in Hz or synced to the tempo (1/8 down to 1/64, with triplets).
- Strokes alternate down and up with slightly different brightness, and small random timing
  and level variation (**Humanize**).

## Body and sympathetic strings

- **Body**: a small bank of parallel resonators per body type, mixed against the bare string
  by **Body amount**.
  - Types: Lute (round back, warm low mids), Harp (open soundboard), Box (a dulcimer's or
    kantele's bright box) and Bass (a low air mode).
  - Mode frequencies and Qs follow published ranges, for example a guitar's or lute's air mode
    near 100–130 Hz and top-plate modes at 200–600 Hz. No measured impulse responses are
    copied.
- **Sympathetic strings**: 6–12 undamped open strings that are never played, fed lightly from
  the bridge (the summed voices), so the instrument rings with them.
  - Controlled by **Amount**, **Root** and **Set** (Fifths, Major, Minor, Pentatonic).
  - Off costs nothing; on stays cheap.

## Play and output

- **Polyphony**: 16 voices, each with up to three strings. Stealing takes the quietest voice.
- **Pitch**: bend range, plus a light vibrato with rate, depth and onset delay.
- **Output**: level and width.
- **CPU**: 16 voices × 3 strings at 48 kHz with sympathetic strings on should use a small
  fraction of a core in the `fast` profile. Measure it and report the number.
- Oversample only if measurements show the excitation aliasing.

## Presets

Factory presets go in `crates/pluck-synth/presets/` through the shared preset system in
`plugin-ui`, as in LA and Chip:

- **Init**: one plain string.
- **Lute**: finger pluck, double courses, Lute body, moderate decay, damped on release.
- **Celtic harp**: finger pluck near the middle, single strings, Harp body, Let ring, long decay,
  some sympathetic ringing.
- **Hammered dulcimer**: Strike, a fairly hard hammer, triple courses a few cents apart, Box
  body, Let ring, slight stiffness, strong sympathetic ringing.
- **Kantele**: bright pluck on single steel strings, slight stiffness, Box body, Let ring,
  sympathetic strings (Major). It is the Finnish zither, and its shimmer is the point.
- **Mandolin**: plectrum, double courses, tremolo picking on held notes (synced, 1/16 or 1/32).
- **Upright pluck bass**: soft finger pluck, single string, Bass body, darker, muted on
  release. A soft bass for the woodland scenes.

## Editor and docs

- The editor uses the shared `plugin-ui` widgets, theme and preset bar. Sections: Excitation,
  String, Release, Tremolo, Body, Sympathetic, Pitch, Output. It is readable without scrolling.
- Docs go in `docs/pluck-synth/`: a user guide (including every preset), a technical
  description and the architecture. Charts and the editor screenshot come from a `docs-gen`
  module.
