//! Tumeric Sub's factory presets and user folder. The format, the files and the preset bar are
//! shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_SUB_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/sub-synth/presets` (falling back to
//! `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

use crate::params::SubParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "sub-synth",
    env_var: Some("TUMERIC_SUB_PRESETS"),
    factory: &[
        include_str!("../presets/cozy-sub.ron"),
        include_str!("../presets/felt-bass.ron"),
        include_str!("../presets/hearth-bass.ron"),
        include_str!("../presets/ocarina.ron"),
        include_str!("../presets/lantern-lead.ron"),
        include_str!("../presets/sunset-lead.ron"),
        include_str!("../presets/pine-wind.ron"),
        include_str!("../presets/ember-drone.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host.
pub fn patch(preset: &Preset) -> sub_core::Patch {
    SubParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {
    use sub_core::Synth;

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
    /// velocity, held long enough for the slow presets to swell in (the mono presets play its
    /// last note), peaks between -12 and -2.5 dBFS on both channels, and once let go the preset
    /// rings out into exact silence.
    #[test]
    fn every_factory_preset_loads_has_headroom_and_ends() {
        let problems = LIBRARY.problems::<SubParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        for preset in factory() {
            let name = preset.name.as_str();
            let chord: &[u8] = match name {
                "Cozy Sub" | "Felt Bass" | "Hearth Bass" => &[28, 40],
                "Ocarina" | "Lantern Lead" | "Sunset Lead" => &[67, 72],
                _ => &[48, 55, 60, 64],
            };
            let mut synth = Synth::new(SR);
            synth.set_patch(&patch(&preset));
            synth.set_tempo(120.0);
            for &key in chord {
                synth.note_on(key, 1.0);
            }
            let (left, right) = render(&mut synth, 5.0);
            let loudest = analysis::peak(&left).max(analysis::peak(&right));
            assert!((0.25..0.75).contains(&loudest), "{name}: peak {loudest}");
            for &key in chord {
                synth.note_off(key);
            }
            render(&mut synth, 20.0);
            assert_eq!(synth.active_voices(), 0, "{name} rings out");
            let (left, right) = render(&mut synth, 0.5);
            let silent = left.iter().chain(&right).all(|&s| s == 0.0);
            assert!(silent, "{name}: exact silence after");
        }
    }
}
