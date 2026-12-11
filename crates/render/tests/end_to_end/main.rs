//! End-to-end tests of `mm-render` and of a real plugin. `cli` runs the binary against the
//! test-plugins fixture and checks the files it writes. The others drive Tumeric FM through
//! the engine and host the way the player drives it: songs, parameter changes by CLAP id and
//! display text, saved state, editors.
//!
//! The real bundles are built in debug mode on first use (see `common::plugin_dir`), so
//! nih-plug's `assert_process_allocs` is on: an allocation inside a plugin's `process` aborts
//! the test.

mod cli;
mod common;
mod editors;
mod fm;
