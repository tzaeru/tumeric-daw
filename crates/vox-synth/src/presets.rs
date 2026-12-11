//! Tumeric Vox's factory presets and user folder. The format, the files and the preset bar are
//! shared with the other plugins in `plugin_ui::presets`. User presets live in
//! `$TUMERIC_VOX_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/vox-synth/presets` (falling back to
//! `~/.local/share/...`).
//!
//! Presets are voices: they never hold the word (`sp_word`) or the custom text, and loading one
//! leaves both as they are.

pub use plugin_ui::presets::{Library, Preset};

use crate::params::VoxParams;

/// The factory presets, in display order, and the user folder.
pub const LIBRARY: Library = Library {
    plugin: "vox-synth",
    env_var: Some("TUMERIC_VOX_PRESETS"),
    factory: &[
        include_str!("../presets/villager.ron"),
        include_str!("../presets/warm-voice.ron"),
        include_str!("../presets/deep-fellow.ron"),
        include_str!("../presets/kid.ron"),
        include_str!("../presets/granny.ron"),
        include_str!("../presets/old-timer.ron"),
        include_str!("../presets/giant.ron"),
        include_str!("../presets/imp.ron"),
        include_str!("../presets/grump.ron"),
        include_str!("../presets/sleepyhead.ron"),
        include_str!("../presets/shy-one.ron"),
        include_str!("../presets/whisper.ron"),
        include_str!("../presets/robot.ron"),
        include_str!("../presets/choir.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// The synth settings a preset makes, for rendering without a host. The word is the default
/// one: presets hold none.
pub fn patch(preset: &Preset) -> vox_core::Patch {
    VoxParams::preset_patch(preset)
}

#[cfg(test)]
mod tests {

    use vox_core::{Patch, Synth, Word};

    use super::*;

    const RATE: f32 = 48_000.0;

    /// Says `word` on `keys` at full velocity, the keys held for `held` seconds, and renders on
    /// until the synth is idle (at most four seconds more).
    fn say(synth: &mut Synth, patch: &Patch, word: Word, keys: &[u8], held: f32) -> Vec<f32> {
        let mut patch = *patch;
        patch.speech.word = word;
        synth.set_patch(&patch);
        for &key in keys {
            synth.note_on(key, 1.0);
        }
        let mut out = Vec::new();
        let (mut left, mut right) = ([0.0; 256], [0.0; 256]);
        let mut block = |synth: &mut Synth, out: &mut Vec<f32>| {
            synth.render(&mut left, &mut right);
            assert_eq!(left, right, "the voice is mono");
            out.extend_from_slice(&left);
        };
        while out.len() < (held * RATE) as usize {
            block(synth, &mut out);
        }
        for &key in keys {
            synth.note_off(key);
        }
        while !synth.is_idle() && out.len() < ((held + 4.0) * RATE) as usize {
            block(synth, &mut out);
        }
        out
    }

    /// Every factory preset loads cleanly and says a voiced word, a hum and a hiss (the Choir
    /// sings them as a held chord) with headroom, then falls to exact silence.
    #[test]
    fn factory_presets_load_and_speak_with_headroom_and_end() {
        let problems = LIBRARY.problems::<VoxParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(factory().len(), LIBRARY.factory.len());
        for preset in factory() {
            let name = preset.name.as_str();
            let patch = patch(&preset);
            let (keys, held): (&[u8], f32) = match name {
                "Choir" => (&[55, 60, 64], 1.0),
                _ => (&[60], 0.1),
            };
            let mut synth = Synth::new(RATE);
            let mut peaks = Vec::new();
            for word in [Word::Hello, Word::Hmm, Word::Psst] {
                let out = say(&mut synth, &patch, word, keys, held);
                assert!(analysis::all_finite(&out), "{name} {word:?}");
                assert!(synth.is_idle(), "{name} {word:?} ends");
                peaks.push(analysis::peak(&out));
            }
            let loudest = peaks.iter().copied().fold(0.0, f32::max);
            assert!(
                (0.15..vox_core::KNEE).contains(&loudest),
                "{name}: peaks {peaks:?}"
            );
            assert!(peaks.iter().all(|&peak| peak > 0.03), "{name}: {peaks:?}");
            let (mut left, mut right) = ([1.0; 4_800], [1.0; 4_800]);
            synth.render(&mut left, &mut right);
            let silent = left.iter().chain(&right).all(|&s| s == 0.0);
            assert!(silent, "{name}: exact silence after");
        }
    }
}
