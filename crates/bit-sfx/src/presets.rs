//! Bit SFX's factory presets and user folder. The format, the files and the preset bar are
//! shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_BIT_SFX_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/bit-sfx/presets` (falling back
//! to `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "bit-sfx",
    env_var: Some("TUMERIC_BIT_SFX_PRESETS"),
    factory: &[
        include_str!("../presets/sound-blaster.ron"),
        include_str!("../presets/amiga.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BitSfxParams;
    use analysis::{rms, sine, to_db};
    use bit_core::{BitSfx, LATENCY};

    /// Every factory preset loads cleanly and, crunchy as it is, keeps the level of a
    /// mid-range tone.
    #[test]
    fn factory_presets_load_and_keep_the_level_of_a_mid_range_tone() {
        assert_eq!(factory().len(), LIBRARY.factory.len());
        let problems = LIBRARY.problems::<BitSfxParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        for preset in factory() {
            let settings = BitSfxParams::preset_settings(&preset);
            for hz in [220.0, 660.0] {
                let input = sine(hz, 0.25, 48_000, 48_000.0);
                let mut output: Vec<f32> = input.iter().copied().chain([0.0; LATENCY]).collect();
                BitSfx::new(48_000.0).process(&mut [&mut output], &settings);
                let output = output.split_off(LATENCY);
                let change = to_db(rms(&output[4_800..]) / rms(&input[4_800..]));
                assert!(
                    change.abs() < 1.0,
                    "{} at {hz} Hz: {change} dB",
                    preset.name
                );
            }
        }
    }
}
