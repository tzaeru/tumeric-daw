# Tumeric Chip: a C64 SID-style synth

The sound of the Commodore 64's SID chip, as heard in The Bard's Tale and other 80s C64
adventures. It plays as a polyphonic plugin, with the tricks C64 music players used.
Requested by the user on 2026-10-25 for Tumeric Quest's own music.

Crates: `chip-core` (DSP, plain Rust) and `chip-synth` (nih-plug CLAP wrapper and egui editor).
Bundle name "Tumeric Chip", CLAP id `tumeric-quest.chip`.

## Voice

Each note plays up to three oscillators, like the SID's three voices.

### Oscillators

Each oscillator has:
- **Waveform**: triangle, sawtooth, pulse or noise, plus the SID's combined waveforms
  (triangle+saw, triangle+pulse, saw+pulse, all three). The combined waveforms are the
  bitwise AND approximation.
- **Pulse width**: 12-bit, 0–100 %.
- **Tuning and level**: coarse and fine tune, level, and on/off.
- **Ring modulation and hard sync**: each takes the previous oscillator as its source,
  cyclically (1 from 3), as on the chip.

### How the oscillators run

The oscillators run as the SID computes them:
- a 24-bit phase accumulator, with the waveform read from its bits as 12-bit output;
- noise from the 23-bit LFSR, clocked by accumulator bit 19.

They run oversampled with a decimation filter, so the digital edge stays and the aliasing
stays below annoyance. Choose the factor by measurement.

### Envelope and filter

- **ADSR** per oscillator on the SID's rate tables: attack 2 ms–8 s, decay and release
  6 ms–24 s, sustain in 16 steps. Decay and release follow the chip's piecewise-exponential
  curve.
- **Filter**: one per voice (the chip has one, shared), and each oscillator has a switch
  routing it through. It is a 12 dB/octave state-variable filter with low-pass, band-pass and
  high-pass, combinable (low+high is a notch). It has cutoff on the SID's curve (about
  30 Hz–12 kHz) and resonance in 16 steps.
- **Model**: 6581 (darker cutoff curve, distortion, dirtier) or 8580 (cleaner).
- **Filter modulation**: a filter envelope and the LFO move the cutoff. Real C64 players did
  this in software.

## Play modes

- **Poly**: at least 8 voices.
- **Mono**: last note priority, legato, portamento.
- **Arpeggio**: cycles the held notes, or a chord shape from one key (major, minor, octave,
  fifth...). The rate is in Hz, default 50 (a PAL frame), or tempo-synced steps. This is the
  C64 chord trick.

## C64 player tricks

These modulations are what made SID instruments. They run at a frame rate of 50 Hz (PAL),
60 Hz (NTSC) or smooth:

- pulse-width sweep: LFO, or linear up/down/bounce;
- vibrato with a delay;
- pitch slide into each note;
- **attack wave**: a different waveform for the first frames of a note, such as noise for one
  or two frames then pulse. This is the classic drum and lead attack;
- **drum mode**: a fast pitch drop with noise.

At 50 or 60 Hz these modulations step on frames, as on the real machine. Smooth runs them
continuously.

## Output

The output is mono duplicated to stereo, with master volume. An optional 4-bit volume
register quantization gives the chip's stepped fades.

## Defaults and presets

The init patch is one pulse oscillator at 50 % width with a short attack and full sustain,
and the filter off.

No factory presets. The project rule is that sounds and music are the user's; ask before
adding any.
