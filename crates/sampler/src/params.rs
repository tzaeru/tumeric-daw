use std::sync::{Arc, RwLock};

use nih_plug::prelude::*;
use plugin_ui::EditorState;
use sampler_core::Kit;

use crate::editor;

/// Parameter ids and the `kit` field are a contract with the Ableton importer
/// (`ableton-import.md`); the test below pins them.
#[derive(Params)]
pub struct SamplerParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,

    /// Every zone and its settings. nih-plug stores it as the kit's JSON in a string.
    #[persist = "kit"]
    pub kit: Arc<RwLock<Kit>>,

    /// Output level in dB.
    #[id = "volume"]
    pub volume: FloatParam,
    /// Global tune in semitones, on top of every zone's own.
    #[id = "tune"]
    pub tune: FloatParam,
}

impl Default for SamplerParams {
    fn default() -> Self {
        Self {
            editor_state: EditorState::new(editor::SIZE),
            kit: Arc::new(RwLock::new(Kit::default())),
            volume: FloatParam::new(
                "Volume",
                0.0,
                FloatRange::Linear {
                    min: -60.0,
                    max: 12.0,
                },
            )
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_step_size(0.1)
            .with_unit(" dB"),
            tune: FloatParam::new(
                "Tune",
                0.0,
                FloatRange::Linear {
                    min: -24.0,
                    max: 24.0,
                },
            )
            .with_step_size(0.01)
            .with_unit(" st"),
        }
    }
}

impl SamplerParams {
    /// A copy of the kit, for building a loaded kit or editing.
    pub fn kit(&self) -> Kit {
        self.kit.read().map(|kit| kit.clone()).unwrap_or_default()
    }

    /// Changes the kit in place. Not for the audio thread.
    pub fn edit_kit<R>(&self, edit: impl FnOnce(&mut Kit) -> R) -> R {
        let mut kit = self
            .kit
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        edit(&mut kit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kit's own JSON contract is pinned in `sampler-core` (`kit.rs`); here, that the
    /// plugin stores it in the `kit` field and reads a kit the importer wrote back from it.
    #[test]
    fn ids_ranges_and_the_kit_field_match_the_contract() {
        let params = SamplerParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, ..)| id).collect();
        assert_eq!(ids, ["volume", "tune"]);
        assert_eq!(params.volume.default_plain_value(), 0.0);
        assert_eq!(params.volume.preview_plain(0.0), -60.0);
        assert_eq!(params.volume.preview_plain(1.0), 12.0);
        assert_eq!(params.tune.preview_plain(0.0), -24.0);
        assert_eq!(params.tune.preview_plain(1.0), 24.0);

        let fields = params.serialize_fields();
        let kit: Kit = serde_json::from_str(&fields["kit"]).unwrap();
        assert_eq!(kit, Kit::default());

        let imported = r#"{"zones":[{"file":"/k.wav","gain_db":-12.0,"velocity":0.45}]}"#;
        params.deserialize_fields(&[("kit".to_string(), imported.to_string())].into());
        let kit = params.kit();
        assert_eq!(kit.zones.len(), 1);
        assert_eq!((kit.zones[0].gain_db, kit.zones[0].velocity), (-12.0, 0.45));
    }
}
