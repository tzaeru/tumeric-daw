# Hybrid synth (Tumeric Hybrid)

A combination subtractive and FM/PM synth for composing music for Tumeric Quest, written down
from the conversation that asked for it.

## What it is for

Basic, low, punchy, thick subtractive sounds, and also the complex brass, pad and bell sounds of
FM synthesis, and both combined. It should stay relatively simple in the editor, in Tumeric FM's
style, while being more powerful than either an FM or a subtractive synth on its own.

## Decisions

- A new plugin, not Tumeric FM grown: its layout and parameters change, and songs store
  Tumeric FM's parameter ids.
- Three oscillators, as in a three-oscillator analog synth. Each chain is an oscillator (Osc), one
  modulator (Mod) and a filter: Tumeric FM's third column (B) became the filter. With the Mods off
  it is a three-oscillator subtractive synth; with the filters open, six-operator FM in three pairs.
- The filter is one more thing a Mod moves, as Tumeric FM's rule has it (a modulator moves the
  internals of what it drives): each filter has an input box taking any Mod, whose depths move the
  cutoff (in octaves, at audio rate: filter FM) and the resonance. No modulation matrix.
- Each chain picks the filter it plays through, or none, so the oscillators can share one filter
  or have their own.
- Unison per oscillator (up to seven copies, detune and stereo width), drive before each filter,
  and a cutoff set as a ratio of the note (so it follows the keyboard and filter FM stays
  harmonic) or in hertz with key tracking.
- Helpers for harmony: each chain's pitch is an octave and a named interval; a Chord list sets
  Osc 2 and Osc 3 to a chord above Osc 1; each Mod has a Harmony list that sets the Osc's and the
  Mod's ratios by what they sound like, with a readout of the harmonics the current ratios give;
  ratio knobs name their musical interval.
- Factory presets: Thick Soft Bass, Growling Bass, Electro Lead, Dance Lead, Rich Bells (for
  effects and highlighting lead melodies), and four more chosen for such a synth: Brass Section,
  Warm Pad, Pluck Keys and Formant Choir.

## Definition of done

As for the other plugins: the plugin, a user guide, the code architecture and a technical
description of how it works.
