//! Writing a rendered song ([`engine::offline::Export`]) to a file: WAV, Ogg Vorbis or MP3,
//! each with its loop where Godot finds it. A WAV file carries its loop in a `smpl` chunk (see
//! [`engine::wav`]); for Ogg Vorbis and MP3 see [`godot`], and [`godot_import`] for the
//! `.import` file that tells Godot. [`export`] renders a song and writes it; [`export_layers`]
//! writes a file per layer and the Godot resource that plays them together. Shared by the
//! player and `mm-render`, so that the engine does not link the codecs.

mod format;
pub mod godot;
pub mod godot_import;
pub mod layers;
mod write;

pub use format::{DEFAULT_MP3_VBR, DEFAULT_VORBIS_QUALITY, ExportFormat};
pub use godot::GodotLoop;
pub use godot_import::{GodotImport, godot_note, godot_project, import_path};
pub use layers::{LayersWritten, export_layers};
pub use write::{Written, export, part_path, write_export};
