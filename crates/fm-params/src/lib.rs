//! Tumeric FM's parameters and presets, apart from the plugin itself so that tools (the
//! importer's build script, docs-gen) can use them without linking a CLAP entry point.

pub mod build;
pub mod params;
pub mod presets;

pub use params::FmParams;

/// Tumeric FM's editor size in logical pixels.
pub const EDITOR_SIZE: (u32, u32) = (1686, 966);
