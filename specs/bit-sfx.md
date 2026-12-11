# Bit SFX

Basic bittifier VST3 or CLAP plugin.

## Features

All the features have corresponding UI knobs.

1. Normalize: Take e.g. a sample [2, 5, 6, 5, 2]. The bittifier-normalization would simplify it to - as an example - [2, 2, 6, 2, 2]. The strength and breadth of this needs to be configurable.
2. Bittify: Clamp numbers to a specific range. For example, force them to a range of 6 bits instead of 8 (or e.g. 12 bits instead of 16). So [51, 110, 240, 120] might become [32, 96, 256, 128] - again not an exact example. And again allow configuring both strength and precision of this effect - how many bits to lose, etc.
3. A feature you think a bittification SFX would benefit from.

## Definition of done

Apply the FM synth definition's DoD.
