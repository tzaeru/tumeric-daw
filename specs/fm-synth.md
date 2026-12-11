# FM synth

An FM synth for composing music for Tumeric Quest.

Use a modern plugin format for it - VST3 or CLAP.

## Top level architecture

Note that terminology is not necessarily correct; You can fix it as appropriate.

Operator <- Modulator <- Modulator -> 
					| Mixer
Operator <- Modulator <- Modulator ->

The idea is this:

Operator generates audio (sine, triangle, sawtooth, square, noise).

Its envelope, pitch, amplitude, frequency, and any other setting, can be modulated by the next modulator in chain.
That next modulator is also modulated by another modulator.

One or both of the modulators can be on or off.

Essentially, the idea is that the operator is modulated; and the modulator of the operator is modulated.

Such a chain is supported twice, for now.

These two chains then go to a simple mixer, which combines the signals with basic equalizator functionality for both signals.

UI-wise, it should look like this:

|Operator | Modulator | Modulator
|                                 | Mixer
|Operator | Modulator | Modulator

## Features

Standard FM features.

The modulator that is applied to the operator or to the first modulator should allow directly manipulating the signal situation; for example, if I want to modulate frequency/pitch of the operator, the speed or "jump" with which the operator samples its wave generator is directly manipulated.

So, instead of operator sending a signal to modulator that is then modified, it is the modulator that directly modifies the internals of the operator.

If this seems confusing, ask verifying questions before starting development.

## Code standard

Work with Rust and use good, foundational, convenient math libraries and signal libraries and FFT libraries as you see fit.

Aim for human-readable code, with comments only where truly necessary.

Try to write modularly, in a way where we can easily modify the different parts of the code later.

## Definition of done

1. Plugin;
2. User documentation;
3. Internal code architecture documentation;
4. Technical description of how it works.


