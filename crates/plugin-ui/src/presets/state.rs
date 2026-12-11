//! The loaded preset, saved with the project.

use std::sync::RwLock;

use nih_plug::prelude::Params;

use super::INIT;

/// The preset last loaded or saved, persisted with the plugin's state under the keys
/// `preset-name` and `preset-file`. Nest it in the plugin's parameters with a bare `#[nested]`,
/// which keeps those keys unprefixed.
#[derive(Params)]
pub struct PresetState {
    /// The name shown in the preset bar.
    #[persist = "preset-name"]
    name: RwLock<String>,
    /// The user preset file it came from (`my-bell.ron`), or empty for a factory preset or
    /// Init, so a user preset named like a factory one is never mistaken for it.
    #[persist = "preset-file"]
    file: RwLock<String>,
}

impl Default for PresetState {
    /// Init, from no file.
    fn default() -> Self {
        Self {
            name: RwLock::new(INIT.into()),
            file: RwLock::new(String::new()),
        }
    }
}

impl PresetState {
    pub fn name(&self) -> String {
        read(&self.name)
    }

    /// The user preset's file name, or empty for a factory preset or Init.
    pub fn file(&self) -> String {
        read(&self.file)
    }

    /// Records a loaded or saved preset: its name, and its user preset's file name or `""`.
    pub fn set(&self, name: &str, file: &str) {
        write(&self.name, name);
        write(&self.file, file);
    }
}

/// Parameters that a [`PresetBar`](crate::PresetBar) loads presets into and saves them from.
/// `Default` gives a scratch copy that choices are resolved on.
pub trait PresetParams: Params + Default {
    /// Ids of parameters that presets leave alone: never saved in one, and kept as they are
    /// when one (Init included) loads. Tumeric Vox's word: its presets are voices.
    const NOT_IN_PRESETS: &'static [&'static str] = &[];

    /// The nested [`PresetState`].
    fn preset_state(&self) -> &PresetState;
}

fn read(field: &RwLock<String>) -> String {
    field.read().map(|value| value.clone()).unwrap_or_default()
}

fn write(field: &RwLock<String>, value: &str) {
    if let Ok(mut current) = field.write() {
        value.clone_into(&mut current);
    }
}
