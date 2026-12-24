//! Tumeric Acid's factory presets and user folder. The format, the files and the preset bar
//! are shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_ACID_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/acid-synth/presets` (falling back
//! to `~/.local/share/...`).

pub use plugin_ui::presets::{Library, Preset};

use crate::params::AcidParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "acid-synth",
    env_var: Some("TUMERIC_ACID_PRESETS"),
    factory: &[
        include_str!("../presets/silver-box.ron"),
        include_str!("../presets/rubber-square.ron"),
        include_str!("../presets/rolling-bass.ron"),
        include_str!("../presets/psy-lead.ron"),
        include_str!("../presets/long-climb.ron"),
        include_str!("../presets/forest-squelch.ron"),
        include_str!("../presets/screamer.ron"),
        include_str!("../presets/loaded-dice.ron"),
        include_str!("../presets/talking-notes.ron"),
        include_str!("../presets/hollow-lead.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host.
pub fn patch(preset: &Preset) -> acid_core::Patch {
    AcidParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use acid_core::Synth;
    use analysis::{all_finite, peak, rms, to_db};

    const SR: f32 = 48_000.0;

    /// Every factory preset loads cleanly, and a line of plain, accented and sliding notes, at
    /// the start of the song and where the long motions are at their fullest, has headroom, is
    /// about as loud as the other presets, and ends in exact silence.
    #[test]
    fn factory_presets_load_and_play_with_headroom_and_end() {
        let problems = LIBRARY.problems::<AcidParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(factory().len(), LIBRARY.factory.len());
        for preset in factory() {
            let name = preset.name.as_str();
            for beats in [0.0, 32.0, 120.0] {
                let mut synth = Synth::new(SR);
                synth.set_patch(&patch(&preset));
                synth.set_transport(145.0, Some(beats));
                let step = (60.0 / 145.0 / 4.0 * SR) as usize;
                let mut line = Vec::new();
                let mut play = |synth: &mut Synth, frames: usize| {
                    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
                    synth.render(&mut left, &mut right);
                    line.extend(left);
                };
                let mut held = None;
                for i in 0..16 {
                    let key = [33, 33, 45, 33, 36, 48, 33, 40][i % 8];
                    let velocity = if i % 3 == 0 { 1.0 } else { 0.75 };
                    synth.note_on(key, velocity);
                    if let Some(last) = held.take() {
                        synth.note_off(last);
                    }
                    play(&mut synth, step / 2);
                    if i % 5 == 1 {
                        held = Some(key);
                    } else {
                        synth.note_off(key);
                    }
                    play(&mut synth, step / 2);
                }
                synth.release_all();
                let (loudest, level) = (peak(&line), to_db(rms(&line)));
                println!("{name} from {beats}: peak {loudest:.2}, {level:.1} dB");
                assert!(all_finite(&line), "{name}");
                assert!((0.2..0.95).contains(&loudest), "{name}: peak {loudest}");
                assert!((-24.0..-12.0).contains(&level), "{name}: {level} dB");
                let (mut after, mut other) = (vec![1.0; 9_600], vec![1.0; 9_600]);
                synth.render(&mut after, &mut other);
                assert!(!synth.is_active(), "{name} ends");
                assert_eq!(after.last(), Some(&0.0), "{name}: exact silence after");
            }
        }
    }
}
