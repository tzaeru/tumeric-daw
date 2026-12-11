//! Tumeric Hybrid's factory presets and user folder. The format, the files and the preset bar
//! are shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_HYBRID_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/hybrid-synth/presets` (falling
//! back to `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

use crate::params::HybridParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "hybrid-synth",
    env_var: Some("TUMERIC_HYBRID_PRESETS"),
    factory: &[
        include_str!("../presets/thick-soft-bass.ron"),
        include_str!("../presets/growling-bass.ron"),
        include_str!("../presets/electro-lead.ron"),
        include_str!("../presets/dance-lead.ron"),
        include_str!("../presets/rich-bells.ron"),
        include_str!("../presets/brass-section.ron"),
        include_str!("../presets/warm-pad.ron"),
        include_str!("../presets/pluck-keys.ron"),
        include_str!("../presets/formant-choir.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host.
pub fn patch(preset: &Preset) -> hybrid_core::Patch {
    HybridParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {
    use hybrid_core::Synth;

    use super::*;

    const SR: f32 = 48_000.0;

    fn render(synth: &mut Synth, seconds: f32) -> (Vec<f32>, Vec<f32>) {
        let len = (seconds * SR) as usize;
        let (mut left, mut right) = (vec![0.0; len], vec![0.0; len]);
        for (l, r) in left.chunks_mut(64).zip(right.chunks_mut(64)) {
            synth.render(l, r);
        }
        (left, right)
    }

    /// Every factory preset parses with only known ids and values; a chord in its range at full
    /// velocity (the mono presets play its last note) peaks between -12 and -2.5 dBFS on both
    /// channels, and once let go the preset rings out into exact silence.
    #[test]
    fn every_factory_preset_loads_has_headroom_and_ends() {
        let problems = LIBRARY.problems::<HybridParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        for preset in factory() {
            let name = preset.name.as_str();
            let chord: &[u8] = match name {
                "Thick Soft Bass" | "Growling Bass" => &[33, 40],
                "Electro Lead" => &[64, 69],
                _ => &[55, 60, 64, 67],
            };
            let mut synth = Synth::new(SR);
            synth.set_patch(&patch(&preset));
            synth.set_tempo(120.0);
            for &key in chord {
                synth.note_on(key, 1.0);
            }
            let (left, right) = render(&mut synth, 2.0);
            let loudest = analysis::peak(&left).max(analysis::peak(&right));
            assert!((0.25..0.75).contains(&loudest), "{name}: peak {loudest}");
            for &key in chord {
                synth.note_off(key);
            }
            render(&mut synth, 10.0);
            assert_eq!(synth.active_voices(), 0, "{name} rings out");
            let (left, right) = render(&mut synth, 0.1);
            let silent = left.iter().chain(&right).all(|&s| s == 0.0);
            assert!(silent, "{name}: exact silence after");
        }
    }
}
