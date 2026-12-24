# Tumeric DAW

This is a vibecoded DAW and a bunch of plugins based on my past designs and old code that I never combined to a single broadly usable program. I've been using this for one of my game projects.

The only thing special about this DAW is that it offers the features and the UX that fits my workflows. It may not be useful for you.

**[Manual](https://tzaeru.github.io/tumeric-daw/)** · [Features](#features) · [Platforms and downloads](#platforms-and-downloads) · [Default plugins](#default-plugins) · [Building](#building) · [Running](#running) · [Contributions](#contributions) · [License](#license)

![Tracks and their clips on top, the piano roll below](docs/img/readme-tracks.png)

![Menus, dialogs and plugin editors, all open at once](docs/img/readme-everything.png)

## Features

- Tracks with an instrument and an effect chain each, and a master bus
- Patterns in a piano roll, placed as clips on a timeline
- Hosts CLAP plugins
- Playing and recording from a MIDI or computer keyboard
- Automation, velocity and timing lanes
- Tempo changes
- Sidechains between tracks
- Plugin latency compensation
- WAV, Ogg Vorbis and MP3 export
- Seamless loops, set up for Godot
- Layered export for adaptive music in Godot
- Ableton Live set import, give or take
- Effect bench: test signals in, spectrum and levels out
- Keys drawn as a piano or as even semitones
- Songs are text files, and render from the command line

## Platforms and downloads

Made and tested on Linux. Windows and macOS builds exist but are untested. No VST or LV2 in the DAW; The plugins can be compiled as CLAP or VST3. The manual is `docs/index.html`, also [online](https://tzaeru.github.io/tumeric-daw/).

Builds of the latest commit are on the [releases page](https://github.com/tzaeru/tumeric-daw/releases): the DAW with its plugins, or the plugins alone.

## Default plugins

- Instrument: Tumeric FM: two-chain FM synth
- Instrument: Tumeric Hybrid: subtractive synth, FM oscillators
- Instrument: Tumeric Sub: bass for small speakers
- Instrument: Tumeric LA: MT-32-style synth
- Instrument: Tumeric Chip: C64 SID-style synth
- Instrument: Tumeric Pluck: plucked and struck strings
- Instrument: Tumeric Vox: voice saying short words
- Instrument: Tumeric Acid: TB-303-style acid synth
- Instrument: Tumeric Sampler: drum kits, samples, loops
- Effect: Tumeric Bit SFX: lo-fi bit-crusher
- Effect: Tumeric Filter: resonant multi-mode filter
- Effect: Tumeric Delay: stereo echo in note steps
- Effect: Tumeric Reverb: small room to long hall
- Effect: Tumeric Vintage Reverb: grainy late-80s digital reverb
- Effect: Tumeric Ambience: warm, wistful reverb
- Effect: Tumeric Chorus: slowly swept delayed copies
- Effect: Tumeric Tremolo: tremolo and auto-pan
- Effect: Tumeric Tape: worn tape machine
- Effect: Tumeric Drive: saturation, fuzz and folding
- Effect: Tumeric Compressor: compressor with a sidechain
- Effect: Tumeric Ducker: ducks under another track
- Effect: Tumeric EQ: cuts, shelves and a bell
- Effect: Tumeric Utility: gain, balance, stereo width
- Effect: Tumeric Pitch: pitch shifter with feedback
- Effect: Tumeric Voice: voice changer, tuner and vocoder

### Screenshots

- Tumeric FM

  ![Tumeric FM](docs/img/fm-synth-editor.png)

- Tumeric Hybrid

  ![Tumeric Hybrid](docs/img/hybrid-synth-editor.png)

- Tumeric Sub

  ![Tumeric Sub](docs/img/sub-synth-editor.png)

- Tumeric LA

  ![Tumeric LA](docs/img/la-synth-editor.png)

- Tumeric Chip

  ![Tumeric Chip](docs/img/chip-synth-editor.png)

- Tumeric Pluck

  ![Tumeric Pluck](docs/img/pluck-synth-editor.png)

- Tumeric Vox

  ![Tumeric Vox](docs/img/vox-synth-editor.png)

- Tumeric Acid

  ![Tumeric Acid](docs/img/acid-synth-editor.png)

- Tumeric Sampler

  ![Tumeric Sampler](docs/img/sampler-editor.png)

- Tumeric Bit SFX

  ![Tumeric Bit SFX](docs/img/bit-sfx-editor.png)

- Tumeric Filter

  ![Tumeric Filter](docs/img/fx-filter-editor.png)

- Tumeric Delay

  ![Tumeric Delay](docs/img/fx-delay-editor.png)

- Tumeric Reverb

  ![Tumeric Reverb](docs/img/fx-reverb-editor.png)

- Tumeric Vintage Reverb

  ![Tumeric Vintage Reverb](docs/img/fx-vintage-reverb-editor.png)

- Tumeric Ambience

  ![Tumeric Ambience](docs/img/fx-ambience-editor.png)

- Tumeric Chorus

  ![Tumeric Chorus](docs/img/fx-chorus-editor.png)

- Tumeric Tremolo

  ![Tumeric Tremolo](docs/img/fx-tremolo-editor.png)

- Tumeric Tape

  ![Tumeric Tape](docs/img/fx-tape-editor.png)

- Tumeric Drive

  ![Tumeric Drive](docs/img/fx-drive-editor.png)

- Tumeric Compressor

  ![Tumeric Compressor](docs/img/fx-compressor-editor.png)

- Tumeric Ducker

  ![Tumeric Ducker](docs/img/fx-ducker-editor.png)

- Tumeric EQ

  ![Tumeric EQ](docs/img/fx-eq-editor.png)

- Tumeric Utility

  ![Tumeric Utility](docs/img/fx-utility-editor.png)

- Tumeric Pitch

  ![Tumeric Pitch](docs/img/fx-pitch-editor.png)

- Tumeric Voice

  ![Tumeric Voice](docs/img/fx-voice-editor.png)

## Building

You need Rust 1.94 or newer, [just](https://github.com/casey/just), a C compiler, make, pkg-config, and the headers of ALSA, D-Bus, X11, XCB and OpenGL.

```sh
# Fedora
sudo dnf install gcc make pkgconf alsa-lib-devel dbus-devel libX11-devel libxcb-devel libglvnd-devel
# Debian, Ubuntu
sudo apt install build-essential pkg-config libasound2-dev libdbus-1-dev libx11-xcb-dev libxcb1-dev libgl-dev

just bundle binaries
```

The first build takes a while. Windows and macOS need only Rust and a C compiler; [the workflow](.github/workflows/build.yml) has the commands.

## Running

```sh
just run                                # or: just run examples/ducking-example.ron
just install                            # the plugins into ~/.clap, for other hosts
just                                    # the other recipes
```

`examples/` has songs to start from: `simple-example.ron` is the least a song needs, `complex-example.ron` uses nearly everything.

Folders of your own (more plugins, where to install) go in a `tumeric-daw.env`. The top of the [justfile](justfile) says what it takes.

## Contributions

You can open PRs if you want to. I might or might not look at them. If you use AI, include the initial prompts.

## License

CIDERWARE - do whatever you want.
See [LICENSE](LICENSE).

`vendor/` and `examples/samples/` are other people's, under their own terms. Windows VST3 builds (`just vst3`) contain GPLv3 code, and binaries that export MP3 contain LAME (LGPL).
