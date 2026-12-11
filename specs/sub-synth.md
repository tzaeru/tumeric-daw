# Sub synth (Tumeric Sub)

A one-oscillator subtractive synth for cozy, inoffensive, even bass sounds, written down from the
conversation that asked for it. It also makes leads and textures, but bass comes first.

## What was asked for

1. A **source** with a knob per waveform: sine, triangle, saw, square and noise, mixed (50 %
   triangle and 50 % square is a valid sound). The sine has no harmonics of its own, so give it
   some, the way a saw has them, cheaply.
2. **Filters** with resonance, both high-pass and low-pass.
3. **Two LFO panels**, each choosing its own targets in the panel itself. Only the parameters that
   are commonly modulated are targets.
4. A built-in **EQ**.
5. A built-in **drive**.
6. An **extra twist** in its own panel, something that makes the synth stand out a little.

Minimalistic and simple to use. Eight factory presets: three basses, three leads, two textures.

## Decisions

- Crates `sub-core` (DSP, plain Rust) and `sub-synth` (nih-plug CLAP wrapper, parameters, egui
  editor, factory presets). Bundle name "Tumeric Sub", CLAP id `tumeric-quest.sub`.
- **One oscillator, all waves at once.** Every wave reads the same phase, and fm-core's
  band-limited waves have their fundamentals in phase with the sine, so a mix is one stable
  waveform and the fundamentals add rather than cancel.
- **The sine's harmonics** are a closed-form sum (Moorer's discrete summation formula): the
  harmonics 1, 2, 3 … at levels 1, a, a², …, as many as fit below Nyquist, in four trigonometric
  calls a sample whatever the note. The *Harmonics* knob sets `a`, from a pure sine to brighter than
  a saw; the sum is scaled to keep the sine's loudness, so the knob changes the colour, not the
  level. The harmonic that would next fit below the band limit fades in rather than switching on,
  so glides and bends do not click. Octave-spaced partials (the 2×, 4×, 8× of the request's
  example) were considered and left out: without the 3rd and 5th harmonics they sound like a
  hollow organ stop, not a fuller sine.
- **Sub**: a sine one or two octaves below, mono and centred: the request's ½× and ¼× partials.
- **Noise** is soft pink noise (−3 dB/octave), gentler than white; the filters shape it further.
- **Pulse width** for the square and **Detune**, which plays the waves (not the sub or the noise)
  as two copies a few cents apart, spread a little in stereo. Both copies start in phase, so every
  note starts with its full fundamental.
- **Drive** sits between the source and the filters, per voice, so chords do not intermodulate
  and the low-pass smooths what the curve adds: Soft (tanh), Warm (asymmetric, even harmonics) and
  Fold (a sine wavefolder, for textures). fx-core's anti-aliased shaper, blended in with the amount
  as in Tumeric Hybrid.
- **Filters**: a 12 dB resonant high-pass (its lowest setting, 10 Hz, also blocks the Warm
  curve's DC) into a 12 or 24 dB resonant low-pass with its own ADSR envelope, key tracking (around
  C4) and velocity. fx-core's topology-preserving SVF. An amp ADSR with velocity follows.
- **LFOs**: two, each with a wave (sine, triangle, saw, square, random steps, smooth random
  drift), a rate in hertz or synced to the host tempo, key sync (one LFO per note, or one shared
  free-running LFO), a fade-in, and two target slots with a depth each. Targets: pitch, cutoff,
  level, pan, pulse width, harmonics and noise. Left out as rarely or never modulated: resonance,
  the high-pass, drive, sub, envelope times, EQ, glide.
- **EQ**: fx-core's Tumeric EQ on the summed output, low shelf, mid bell (a gentle fixed Q) and
  high shelf, ±12 dB.
- **The twist: Phantom.** Low notes vanish on the small speakers many players will hear the game
  through (laptops, phones, handhelds play little below 150–300 Hz). The ear hears a note's pitch
  from its harmonics even when the fundamental is missing, so Phantom adds harmonics of the note's
  fundamental, placed in the band a small speaker plays, to notes whose fundamental lies below it.
  The synth knows each voice's exact pitch, so the harmonics are clean sines locked to the
  oscillator's phase, not the intermodulating distortion a bass-enhancer effect has to use, and
  they follow the measured level of the fundamental after the drive and filters. The speaker is
  modelled as a 24 dB high-pass at its frequency: at full amount the harmonics give back,
  through it, exactly the energy it takes from each note's fundamental, so every note comes
  through as strongly as on a full-range speaker (an earlier version lifted notes along a fixed
  curve and left a dip of up to 7 dB just below the speaker's frequency). Their phases follow
  Schroeder's low-peak-factor formula, so they do not spike. One knob sets the speaker's lowest
  frequency, another the amount, and an editor-only switch auditions the output through such a
  speaker (not saved, and off once the editor closes, so it can never end up in a song). It keeps
  bass lines audible and even from note to note on any speaker, which is the brief.
- Voice handling as Tumeric Hybrid: 16 voices, poly, mono and legato with glide, the sustain
  pedal, pitch bend (range in semitones), octave transpose.
- Factory presets: basses Cozy Sub, Felt Bass and Hearth Bass; leads Ocarina, Lantern Lead and
  Sunset Lead; textures Pine Wind and Ember Drone.

## Definition of done

As for the other plugins: the plugin, a user guide (every preset described), the code
architecture and a technical description of how it works, with measured charts from docs-gen.
