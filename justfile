# Tumeric DAW. Run `just` to list the recipes.

set positional-arguments

# Local settings: a `tumeric-daw.env` in this folder or any above it, if there is one. It may
# set CLAP_PATH (more plugin folders), TUMERIC_PLUGIN_DIR (where the plugins are installed),
# TUMERIC_STAND_INS (the importer's stand-in drums) and the plugins' TUMERIC_*_PRESETS.
set dotenv-filename := "tumeric-daw.env"

# Build profile: "fast" rebuilds in seconds; "release" adds link-time optimisation (about 5 %
# faster audio, a minute per rebuild). Pick it per command: just profile=release run
profile := "fast"

# List the recipes
default:
    @just --list

# Build every crate (debug)
build:
    cargo build --workspace

# Build the binaries: music-maker, mm-render, mm-try and mm-import
binaries:
    cargo build --profile {{profile}} -p player -p render -p standalone -p als-import

# Bundle Tumeric FM, Hybrid, Sub, LA, Chip, Pluck, Vox, Acid, Bit SFX, Effects and Sampler into target/bundled, and into $TUMERIC_PLUGIN_DIR if that is set
bundle:
    cargo xtask bundle -p fm-synth -p hybrid-synth -p sub-synth -p la-synth -p chip-synth -p pluck-synth -p vox-synth -p acid-synth -p bit-sfx -p fx-plugins -p sampler --profile {{profile}}
    if [ -n "${TUMERIC_PLUGIN_DIR:-}" ]; then just _copy "$TUMERIC_PLUGIN_DIR" target/bundled/*.clap; fi

# Bundle the plugins and copy them where other CLAP hosts find them: $TUMERIC_PLUGIN_DIR, or ~/.clap
install: bundle
    just _copy "${TUMERIC_PLUGIN_DIR:-$HOME/.clap}" target/bundled/*.clap

# The copy replaces files rather than overwriting them, so a running host keeps its copy.
_copy dir +bundles:
    mkdir -p "$1"
    dir="$1"; shift; cp -r --remove-destination "$@" "$dir/"

# The Windows builds get their own target directory: the bundler also writes Windows .clap
# files, which must not land among the Linux ones in target/bundled.

# Bundle the synths, Bit SFX and Effects as Windows VST3 (for hosts without CLAP, such as Ableton Live under Wine) into target/windows/bundled, and into $TUMERIC_PLUGIN_DIR if that is set
vst3:
    CARGO_TARGET_DIR=target/windows cargo xtask bundle -p fm-synth -p hybrid-synth -p sub-synth -p la-synth -p chip-synth -p pluck-synth -p vox-synth -p acid-synth -p bit-sfx -p fx-plugins --profile {{profile}} --target x86_64-pc-windows-gnu --features vst3
    if [ -n "${TUMERIC_PLUGIN_DIR:-}" ]; then just _copy "$TUMERIC_PLUGIN_DIR" target/windows/bundled/*.vst3; fi

# Fully optimised plugins and binaries, e.g. for plugins you copy elsewhere
release:
    just profile=release bundle binaries

# Lay out a build to hand to others in target/package: tumeric-daw (programs, plugins, manual, licences) and tumeric-plugins (the plugins alone)
package: release
    cargo xtask package

# Run every test, and the importer's contract check against the plugins' parameters
test:
    cargo test --workspace
    cargo test -p als-import --features verify-plugins

# Start Music Maker, optionally with a song: just run song.ron
run *args: bundle
    cargo run -p player --profile {{profile}} -- "$@"

# Walk through Music Maker's interface step by step and note what you think, into ui-notes/
ui-analysis *args: bundle
    cargo run -p player --profile {{profile}} -- --ui-review ui-notes --examples examples "$@"

# Render a song to WAV: just render song.ron out.wav
render song output: bundle
    cargo run -p render --profile {{profile}} -- render --plugin-path target/bundled -o "$2" "$1"

# Import Ableton Live sets: just import SET.als... --out DIR [--samples DIR]
import *args:
    cargo run -p als-import --profile {{profile}} -- "$@"

# Try one plugin by ear: just try fm, just try bit, or a bundle path
try plugin="fm": bundle
    cargo run -p standalone --profile {{profile}} -- "$1"

# Say a word into a WAV file with Tumeric Vox's voice, without a host: just say "moi!" moi.wav mood=happy age=-0.8
say text output *options:
    cargo run -p vox-core --example say --profile {{profile}} -- "$@"

# Play a recorded voice through Tumeric Voice into a WAV file, without a host: just voice in.wav out.wav gender=0.7 pitch=3 guide=melody.wav
voice input output *options:
    cargo run -p fx-core --example voice --profile {{profile}} -- "$@"

# Regenerate the charts and screenshots in docs/img
docs:
    cargo run -p docs-gen
