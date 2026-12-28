//! Shared egui widgets and theme for the Tumeric plugin editors, and presets: their
//! format and files ([`presets`]) and the editor's [`PresetBar`]. Also the glue every plugin
//! repeats: the editor window ([`editor`]) and its size ([`size`]), grids of compact knobs
//! ([`controls`]) and note events in `process` ([`events`]).
//!
//! Every widget is bound to a nih-plug parameter through a [`ParamSetter`] and brackets its
//! changes in begin/end gestures so hosts record automation. See `docs/plugin-ui.html`.
//!
//! ```ignore
//! plugin_ui::editor::create(state, bar, move |ctx, setter, _bar| {
//!     egui::CentralPanel::default().show(ctx, |ui| {
//!         Section::new("Bittify").switch(&params.bits_on, setter).show(ui, |ui| {
//!             ui.horizontal(|ui| {
//!                 ui.add(Knob::new(&params.bits, setter));
//!                 ui.add(Knob::new(&params.strength, setter).label("Strength"));
//!             });
//!         });
//!     });
//! })
//! ```
//!
//! [`ParamSetter`]: nih_plug::prelude::ParamSetter

pub mod controls;
pub mod editor;
pub mod envelope;
pub mod events;
pub mod format;
mod gesture;
mod knob;
mod preset_bar;
pub mod presets;
mod section;
mod selector;
pub mod size;
pub mod testing;
pub mod theme;
mod toggle;
pub mod vst3;

pub use controls::{Controls, Drawn};
pub use editor::EditorState;
pub use knob::Knob;
pub use nih_plug_egui::egui;
pub use preset_bar::PresetBar;
pub use section::Section;
pub use selector::Selector;
pub use toggle::Toggle;

/// `From` both ways between a parameter enum and the DSP enum with the same variants.
#[macro_export]
macro_rules! same_variants {
    ($param:ty, $core:ty, [$($variant:ident),+]) => {
        impl From<$core> for $param {
            fn from(value: $core) -> Self {
                match value {
                    $(<$core>::$variant => Self::$variant,)+
                }
            }
        }

        impl From<$param> for $core {
            fn from(value: $param) -> Self {
                match value {
                    $(<$param>::$variant => Self::$variant,)+
                }
            }
        }
    };
}
