//! Tumeric Chip's factory presets and user folder. The format, the files and the preset bar
//! are shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_CHIP_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/chip-synth/presets` (falling back
//! to `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

use crate::params::ChipParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "chip-synth",
    env_var: Some("TUMERIC_CHIP_PRESETS"),
    factory: &[
        include_str!("../presets/bard-lead.ron"),
        include_str!("../presets/arp-chords.ron"),
        include_str!("../presets/soft-round-bass.ron"),
        include_str!("../presets/triangle-flute.ron"),
        include_str!("../presets/sync-lead.ron"),
        include_str!("../presets/filter-pad.ron"),
        include_str!("../presets/pwm-strings.ron"),
        include_str!("../presets/ring-bells.ron"),
        include_str!("../presets/kick.ron"),
        include_str!("../presets/snare.ron"),
        include_str!("../presets/toms.ron"),
        include_str!("../presets/hi-hat.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host.
pub fn patch(preset: &Preset) -> chip_core::Patch {
    ChipParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use analysis::{all_finite, peak};
    use chip_core::Synth;

    const SR: f32 = 48_000.0;

    /// Every factory preset loads cleanly, and a chord (or a hit, for the drums) at full
    /// velocity has headroom and ends in exact silence within five seconds of the release.
    #[test]
    fn factory_presets_load_and_play_with_headroom_and_end() {
        let problems = LIBRARY.problems::<ChipParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(factory().len(), LIBRARY.factory.len());
        for preset in factory() {
            let name = preset.name.as_str();
            let keys: &[u8] = match name {
                "Kick" => &[36],
                "Snare" => &[50],
                "Hi-Hat" => &[54],
                "Toms" => &[45],
                "Soft Round Bass" => &[40, 43, 47, 52],
                _ => &[60, 64, 67, 72],
            };
            let mut synth = Synth::new(SR);
            synth.set_patch(&patch(&preset));
            let (mut left, mut right) = (vec![0.0; 6 * SR as usize], vec![0.0; 6 * SR as usize]);
            let held = SR as usize;
            for &key in keys {
                synth.note_on(key, 1.0);
            }
            synth.render(&mut left[..held], &mut right[..held]);
            for &key in keys {
                synth.note_off(key);
            }
            synth.render(&mut left[held..], &mut right[held..]);
            let loudest = peak(&left);
            assert!(all_finite(&left), "{name}");
            assert!((0.15..0.9).contains(&loudest), "{name}: peak {loudest}");
            assert_eq!(
                synth.active_voices(),
                0,
                "{name} ends within 5 s of the release"
            );
            let (mut after, mut other) = (vec![1.0; 4_800], vec![1.0; 4_800]);
            synth.render(&mut after, &mut other);
            assert!(
                after.iter().all(|&s| s == 0.0),
                "{name}: exact silence after"
            );
        }
    }
}
