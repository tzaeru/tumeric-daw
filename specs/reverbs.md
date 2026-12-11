# Two more reverbs for Tumeric Effects

Requested by the user on 2026-10-25 for Tumeric Quest's own music. Both go into the Tumeric
Effects bundle (`fx-core` DSP, `fx-plugins` wrapper through its framework), next to the clean
algorithmic Tumeric Reverb.

## Tumeric Vintage Reverb (`tumeric-quest.fx.vintage-reverb`)

The grainy, slightly metallic reverb of late-80s digital units, such as the one built into the
Roland MT-32. That reverb is part of the King's Quest IV sound.

- **Modes**: Room, Hall, Plate and Tap Delay, the MT-32's four.
- **Era character comes from inside the loop, not from a bit-crusher afterwards**:
  - the tank runs at a reduced internal rate (*Rate*, about 10–40 kHz, default 32 kHz), with
    the era's cheap conversion and its small aliasing;
  - its state is quantized to *Bits* (8–16, default 12);
  - few delay lines and little diffusion, no modulation, so the tail has the period's
    graininess and slight ring.
- **Params**: Mode, Time, Predelay, Tone (high cut), Bits, Rate, Width, Mix.

## Tumeric Ambience (`tumeric-quest.fx.ambience`)

A warm, wistful ambience. The user asked for "a warmer kind of ambience reverb that cuts high
tones and reverbs mid sounds smoothly in a wistful way".

- **Band-limited input**: *High Cut* (about 1.5–12 kHz, default near 4 kHz) and *Low Cut*
  (about 50–800 Hz, default near 180 Hz). The tail is made of the mids.
- **Smooth and dense**:
  - a diffuser chain into a large feedback delay network;
  - slow, decorrelated modulation of the delay lengths (*Drift*), so the tail never rings
    metallic;
  - damping inside the loop (*Warmth*), so the tail darkens as it fades.
- **Bloom**: the wet sound swells in over a time instead of starting with sharp early
  reflections.
- **Params**: Size, Decay (about 1–30 s), Warmth, High Cut, Low Cut, Bloom, Drift, Predelay,
  Width, Mix.
- **Default voicing**: long and soft, around 4–5 s, with the mix about 30 %.
