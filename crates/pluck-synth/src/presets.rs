//! Tumeric Pluck's factory presets and user folder. The format, the files and the preset bar
//! are shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_PLUCK_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/pluck-synth/presets` (falling
//! back to `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

use crate::params::PluckParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "pluck-synth",
    env_var: Some("TUMERIC_PLUCK_PRESETS"),
    factory: &[
        include_str!("../presets/lute.ron"),
        include_str!("../presets/celtic-harp.ron"),
        include_str!("../presets/hammered-dulcimer.ron"),
        include_str!("../presets/kantele.ron"),
        include_str!("../presets/mandolin.ron"),
        include_str!("../presets/upright-pluck-bass.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host.
pub fn patch(preset: &Preset) -> pluck_core::Patch {
    PluckParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every factory preset loads cleanly, and a chord at full velocity, every string struck on
    /// the same sample, has headroom on both channels, rings out and goes idle.
    #[test]
    fn factory_presets_load_and_play_with_headroom_and_end() {
        let problems = LIBRARY.problems::<PluckParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(factory().len(), LIBRARY.factory.len());
        for preset in factory() {
            let name = preset.name.as_str();
            let chord: &[u8] = match name {
                "Upright Pluck Bass" => &[28, 35, 40],
                _ => &[55, 60, 64, 67],
            };
            let mut synth = pluck_core::Synth::new(48_000.0);
            synth.set_patch(&patch(&preset));
            for &key in chord {
                synth.note_on(key, 1.0);
            }
            let (mut left, mut right) = (vec![0.0; 48_000], vec![0.0; 48_000]);
            synth.render(&mut left, &mut right);
            for &key in chord {
                synth.note_off(key);
            }
            let loudest = analysis::peak(&left).max(analysis::peak(&right));
            assert!(
                analysis::all_finite(&left) && analysis::all_finite(&right),
                "{name}"
            );
            assert!((0.15..0.7).contains(&loudest), "{name}: peak {loudest}");
            for _ in 0..25 {
                synth.render(&mut left, &mut right);
            }
            assert!(synth.is_idle(), "{name} rings out and goes idle");
            synth.render(&mut left[..4_800], &mut right[..4_800]);
            let silent = left[..4_800]
                .iter()
                .chain(&right[..4_800])
                .all(|&s| s == 0.0);
            assert!(silent, "{name}: exact silence after");
        }
    }
}
