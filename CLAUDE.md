# CLAUDE.md

Tumeric DAW: Music Maker (a pattern-based song editor that hosts CLAP plugins), the Tumeric CLAP synths and effects it comes with, and an importer for Ableton Live sets. A Rust workspace, developed and tested on Linux; CI also builds it for Windows and macOS, where it is untested. The empty `.gdignore` lets a Godot project hold this repository as a subfolder.

Composing is the user's: compose only when the user asks, into a separate file marked AI-made, and never edit the user's songs unless explicitly asked. Test fixtures are scales, chords, sweeps, noise and impulses. Factory presets are starting points (each plugin's `presets/` folder). Music Maker's *Propose…* is the user's own tool for asking Claude for a pattern: test it with scales and chords.

## Docs and specs

- `docs/` is the reference, in HTML: start at `docs/index.html`. Per component a user guide, a technical description ("How it works") and the code architecture. A change to a component updates its pages. Charts and editor screenshots in `docs/img/` come from `cargo run -p docs-gen` (or `just docs`); Music Maker's own screenshots are window captures.
- `specs/` holds what each plugin was built from, kept as written. Where a spec and the code differ, the code wins.
- `ableton-import.md` is the plugin parameter contract the importer writes states against (ids, ranges, defaults, units). Keep it in step with the plugins.
- `maybe-todo.md` lists follow-ups the user may want.
- `README.md` is the user's own text, short on purpose: keep additions to a line or two.

Decisions on top of the specs:
- CLAP only on Linux: nih-plug with VST3 off, and the player hosts CLAP through clack. The plugin crates (not the sampler) have a `vst3` feature that also exports VST3, used only by `just vst3` for the Windows builds Ableton Live loads under Wine. nih-plug's VST3 bindings are GPLv3, so the feature stays out of every other build. A VST3 class id is the hash of the CLAP id (`plugin_ui::vst3`). Songs save the CLAP ids and Live sets the class ids, so neither may change: the ids keep their `tumeric-quest.` prefix, a name from before this repository.
- Synth modulators have a depth knob per target: phase, frequency, amplitude and shape. Phase modulation (DX7-style, what most "FM" synths actually do) is the primary target and the init-patch default; operator feedback is phase-based. True frequency modulation (scaling the phase increment) is a separate knob.
- Bit SFX's Normalize has two modes, Peak-keep and Hold.
- Songs are multi-track: each track has an instrument, an effect chain and its own patterns. Tracks are wired together (`output`, `sends`, `plays`; `song::wiring`): a bus is a track without a source.

## Layout

Each plugin is a plain-Rust DSP crate (`*-core`, testable without a host) and a nih-plug crate that maps parameters, draws the egui editor and holds the factory presets in `presets/`.

| Plugin | DSP | Plugin crate | Notes |
|---|---|---|---|
| Tumeric FM | `fm-core` | `fm-synth` | Parameters and presets live in the plain library `fm-params`, so tools use them without linking the plugin. `fm-core::parts` (operator, oscillator, envelope, depth ramps, a voice's pitch envelope and LFO, and note handling: glide, held keys, voice allocation with mono and legato) is reused by Hybrid, Sub and LA |
| Tumeric Hybrid | `hybrid-core` | `hybrid-synth` | fm-core operators, fx-core filters; `harmony.rs` has the interval, chord and FM-ratio helpers |
| Tumeric Sub | `sub-core` | `sub-synth` | fm-core waves, fx-core filters, drive and EQ |
| Tumeric LA | `la-core` | `la-synth` | MT-32-style; its "PCM" transients are generated, no ROM data |
| Tumeric Chip | `chip-core` | `chip-synth` | C64 SID-style |
| Tumeric Pluck | `pluck-core` | `pluck-synth` | Waveguide strings |
| Tumeric Vox | `vox-core` | `vox-synth` | Formant voice saying short words; the custom text is persisted state, not a parameter |
| Tumeric Acid | `acid-core` | `acid-synth` | Mono TB-303-style synth; its motions and Mutate are functions of the song position, never free-running state |
| Tumeric Bit SFX | `bit-core` | `bit-sfx` | |
| Tumeric Effects | `fx-core` | `fx-plugins` | One bundle of many effects; `framework/` declares them and builds their editors. fx-core also holds the shared blocks the synths reuse (SVF, one-pole, smoother, rng, drive shaper, EQ…). Tumeric Voice (`fx_core::voice`) is a voice changer, tuner (gentle to hard, to a sidechain's notes or a key) and vocoder; `just voice` runs a WAV through it |
| Tumeric Sampler | `sampler-core` | `sampler` | Kits are JSON; no `presets/` |

| Crate | Role |
|---|---|
| `plugin-ui` | Shared egui widgets and theme for the plugin editors, and the shared preset system: RON presets, user folders and the preset bar. Also the glue every plugin repeats: `EditorState`, the editor window and header, `Controls` knob grids, the editors' remembered size (`size`), the envelope preview, value texts, `presets::Values`, and rendering between note events |
| `song` | Song, track, pattern and automation model; RON files; musical time; `keys`, the key layout Music Maker and the sampler share |
| `host` | CLAP hosting through clack: load bundles, params, state, plugin GUIs. `window/` makes the editors' parent windows with each platform's own API (X11, Win32, Cocoa); `discovery` knows each platform's CLAP folders |
| `engine` | Real-time playback: tracks, sequencer, live notes, test signals, and making up for plugin latency (tracks and sidechains kept in step). Driver-agnostic. Also offline rendering, WAV files, and song files (`engine::song_files`: loading, saving and resolving a song's paths) |
| `audio-out` | cpal output driving the engine, with stream-error recovery; shared by the player and `mm-try` |
| `audio-encode` | Ogg Vorbis and MP3 encoding (libvorbis and LAME from vendored C sources) and the LAME tag's gapless fields; a plain library, so any test can make compressed files |
| `export-file` | Writes an export as WAV, Ogg Vorbis or MP3 with its loop set up for Godot; shared by the player and `mm-render`, so the engine does not link the codecs |
| `player` | Music Maker, the egui app (binary `music-maker`). Its `propose/` asks the `claude` CLI for a pattern, from a temp directory and in safe mode so that this file's rules do not reach that call |
| `render` | Headless CLI (binary `mm-render`): render songs and probe plugins |
| `standalone` | Quick test host (binary `mm-try`): one plugin, a held note or 16ths, BPM |
| `als-import` | Ableton Live set importer (library and `mm-import` CLI); `contract.rs` is `ableton-import.md` as code; `recipes/` holds Tumeric FM approximations of Ableton instruments |
| `analysis` | Offline signal analysis (levels, FFT spectrum, pitch) for tests, docs and meters |
| `test-plugins` | Fixture plugins built on demand for host and engine tests |
| `docs-gen` | Generates the charts and screenshots in `docs/img/` from the real DSP and editors |
| `xtask` | nih-plug bundler, and `cargo xtask package`, which lays out a build to hand to others (programs, `plugins/`, manual, licence texts), and the plugins alone, in `target/package` |
| `vendor/baseview` | nih-plug's pinned baseview with fixes (editors' GL contexts are destroyed on close, their X11 lists freed), wired in by `[patch]`; see its `PATCHED.md` |
| `vendor/egui-baseview` | nih-plug's pinned egui-baseview, patched to follow egui's zoom factor (the editors' size menu) and to paint only when the picture changed; see its `PATCHED.md` |

## Commands

- `just` lists the everyday recipes (`just run`, `just render`, `just import`, `just try`, `just test`, `just docs`…). They build with the `fast` profile (release optimisation without LTO, incremental), which rebuilds in seconds; `just release` builds with (thin) LTO.
- `cargo test --workspace` runs every unit and integration test. It leaves out the importer's contract check against the plugins' parameters: after changing any plugin's params, also run `cargo test -p als-import --features verify-plugins` (`just test` runs both).
- `just ui-analysis` walks the user through Music Maker's window and keeps their notes in `ui-notes/round-N/notes.md` (gitignored), for you to work from. A change to the interface updates the steps in `crates/player/src/review/steps.rs`.
- `just bundle` bundles every plugin into `target/bundled/*.clap` (`cargo xtask bundle -p <crate>…`; the justfile has the list), where the tools the recipes start find them. `just install` also copies them to `~/.clap` for other hosts. Every tool searches `$CLAP_PATH`, a `plugins` folder beside its executable and the platform's standard CLAP folders too.
- Local settings are environment variables, which the justfile also reads from a `tumeric-daw.env` in this folder or any above it (gitignored here): `CLAP_PATH` (more plugin folders), `TUMERIC_PLUGIN_DIR` (where `just install` copies the plugins; when set, `just bundle` and `just vst3` copy there too), `TUMERIC_STAND_INS` (the importer's stand-in drum library), `TUMERIC_ALS_SETS` (the Live sets the importer's tests read, skipped without it) and each plugin's `TUMERIC_*_PRESETS`. Nothing in the code names a folder of one person's machine, and the programs look nowhere that was fixed when they were built (`env!("CARGO_MANIFEST_DIR")` is for tests, their fixtures and `docs-gen`): defaults are the XDG folders (`tumeric-daw/` in the data and config homes; `%APPDATA%` on Windows), the platform's CLAP folder (`~/.clap` on Linux) and `~/Music`.
- `just vst3` cross-compiles the synths, Bit SFX and Effects for Windows with `--features vst3` into `target/windows/bundled`. It needs the Rust target `x86_64-pc-windows-gnu` and MinGW (`mingw64-gcc`, `mingw64-winpthreads-static`), and builds in `target/windows` so that the Windows `.clap` files the bundler also writes stay out of `target/bundled`.
- `.github/workflows/build.yml` builds the plugins and programs on Linux, Windows and macOS for every push, packages them with `cargo xtask package`, and publishes them, each as `tumeric-daw-<platform>` (everything) and `tumeric-plugins-<platform>` (the CLAP plugins alone): a push to `main` replaces the `latest` pre-release (a platform whose build failed keeps its old archives there), a `v*` tag makes a release if every platform built. It runs no tests. The justfile's recipes are for Linux; the workflow runs the same cargo commands.
- `.github/workflows/pages.yml` publishes `docs/` as the GitHub Pages site (linked from the README) on a push to `main` that changes it. The pages keep their relative links; as the site is laid out, links that leave `docs/` (the README, the specs) become links to those files on GitHub, and one to a file that is not in the repository fails the run.
- Building `audio-out` needs the libdbus headers (`dbus-devel` on Fedora, `libdbus-1-dev` on Debian) for real-time thread priority.
- Building `audio-encode` compiles libvorbis/libogg (with `cc`) and LAME 3.100 (its own `configure` and `make`) from sources vendored in their crates: it needs a C compiler, `sh` and `make`, no system codec packages.

## Environment

- nih-plug and clack are pinned git revisions. Do not bump them without reason. baseview and egui-baseview (nih-plug's windowing) are patched in `vendor/`; a nih-plug bump has to keep or drop those patches deliberately.
- Never make a plugin crate (cdylib) a build-dependency or a dependency of a tool: Cargo then builds it in two configurations that keep invalidating each other, and every `just run` rebuilds for a minute. Put shared code in a plain library crate (as `fm-params`).
- `eframe` stays below 0.36 (see the workspace Cargo.toml).
- Licences: the MP3 encoder is LAME, LGPL, linked statically through `audio-encode` into `music-maker` and `mm-render` (by way of `export-file`) and into some test binaries; not into the engine, `audio-out`, `mm-try`, `mm-import` or the plugins. The release builds therefore fall under LGPL's terms: the archive names LAME, carries its licence with every other dependency's (`THIRD-PARTY-LICENSES.txt`, written by `cargo xtask package`), and the public source is what lets someone relink. The releases never enable `vst3`. No permissive MP3 encoder matches LAME's quality. Vorbis (`vorbis_rs`, libvorbis/aoTuV, libogg) is BSD.
- The target dir is shared, so "Blocking waiting for file lock" is normal while another build runs. A workspace build is heavy: run one or two at a time, not one per subagent.
- You cannot listen to audio. Verify by rendering to WAV in the scratchpad and analysing it (`analysis` crate). X11 windows (plugin editors through baseview, apps forced to X11 on a Wayland desktop) can be captured with `import -window <id>`; find the id with `xprop -root _NET_CLIENT_LIST` and `xprop -id <id> WM_NAME`.

## Code rules

- Real-time paths (plugin `process`, the engine's audio path) never allocate, lock, do I/O, or panic. nih-plug's `assert_process_allocs` is on in debug builds.
- DSP lives in the core crates as plain Rust that can be tested without a host. Plugin crates only map parameters and draw UI.
- Readable names, small modules, comments only where the code cannot say it. Keep parts swappable: oscillators, envelopes, filters and modulation targets are separate types.
- Tests assert on measured signals (pitch, spectrum, levels, distinct sample values), not on hand-copied sample arrays.
- The suite is kept small on purpose: about a hundred tests that each cover a lot (end-to-end renders, every preset through its synth, every effect against what it owes its host, whole editors, the song format, real-time safety) or guard what a refactor breaks silently (parameter and class ids, saved states, old songs). Add a test of that kind, not one per feature.
- Subagents never commit or run git commands that write. The main agent commits milestones on `main`.
