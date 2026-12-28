//! Music Maker's key flows through the real views with egui_kittest, the engine rendering a
//! block per frame on the `test-plugins` fixture: editing and recording notes, effects moved
//! between chains, showing a song, knob turns, imports, exports and proposed patterns. One
//! test binary.

mod common;
mod effects;
mod files;
mod import;
mod notes;
mod plugin_states;
mod propose;
mod recovery;
mod review;
mod wiring;
