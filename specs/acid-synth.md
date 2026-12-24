# Tumeric Acid: a TB-303-style synth

Requested by the user on 2026-12-24. The request, as written:

> Add a Roland TB-303 -style synth plugin for the DAW. Aside of the basic TB-303 features, add
> some extra options for automation - like being able to automate some stuff that is relevant for
> psytrance sounds inside teh plugin itself, without automation tracks. Add 2 extra features in
> addition to that, that you think are going to be very useful and creatively important. But it
> also needs the basic knobs that TB-303 has. Need to be able to do those acid mono leads
> psytrance often has in the same way as with a physical Roland TB-303, just with those
> pre-mentioned extras (the automation helpers that work within the plugin; For example, perhaps
> it makes sense to make resonance follow notes?)

Crates: `acid-core` (DSP, plain Rust) and `acid-synth` (nih-plug CLAP wrapper and egui editor).
Bundle name "Tumeric Acid", CLAP id `tumeric-quest.acid`.

## Decisions

- **The TB-303**: mono, saw or square, a diode ladder, one decaying envelope, Tuning, Cutoff,
  Resonance, Env Mod, Decay, Accent. Accents come from velocity and slides from overlapping
  notes, as other hosts and plugins do it, rather than from a sequencer of its own: the song's
  patterns are the sequencer.
- **Automation inside the plugin**: *Follow* (key to cutoff and resonance, velocity to cutoff)
  and two *Motions* locked to the song's position, from 1/16 to 64 bars, so that a sweep over a
  whole build needs no automation lane and an export matches playback.
- **Extra feature 1, Mutate**: repeatable dice for accents, slides and octaves.
- **Extra feature 2, Drive**: distortion after the accents that leaves the lows clean.
