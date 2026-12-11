//! Tumeric LA's presets: the factory list, and building a `Patch` straight from a preset.
//!
//! The format, the files and the preset bar are shared with the other plugins in
//! `plugin_ui::presets`. User presets live in `$TUMERIC_LA_PRESETS`, or
//! `$XDG_DATA_HOME/tumeric-daw/la-synth/presets` (falling back to `~/.local/share/...`).

use la_core::{PartialPatch, Patch};
use plugin_ui::presets::Value;
pub use plugin_ui::presets::{Library, Preset};

use crate::params::{
    LfoDivision, PcmParam, SourceParam, StructureParam, VoiceModeParam, WaveParam,
};

/// Tumeric LA's factory presets, in display order, and its user folder.
pub const LIBRARY: Library = Library {
    plugin: "la-synth",
    env_var: Some("TUMERIC_LA_PRESETS"),
    factory: &[
        include_str!("../presets/fantasy-pad.ron"),
        include_str!("../presets/woodland-strings.ron"),
        include_str!("../presets/court-harpsichord.ron"),
        include_str!("../presets/soft-flute.ron"),
        include_str!("../presets/pan-pipes.ron"),
        include_str!("../presets/warm-bass.ron"),
        include_str!("../presets/brass-fanfare.ron"),
        include_str!("../presets/chime-bells.ron"),
        include_str!("../presets/choir-aahs.ron"),
        include_str!("../presets/chapel-organ.ron"),
        include_str!("../presets/lute-pluck.ron"),
        include_str!("../presets/music-box.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// Tumeric LA's synth settings straight from a preset, for rendering without a host.
pub trait PresetPatch {
    fn patch(&self) -> Patch;
}

impl PresetPatch for Preset {
    fn patch(&self) -> Patch {
        let mut patch = Patch::default();
        for (id, value) in &self.params {
            set_patch_value(&mut patch, id, value);
        }
        patch
    }
}

/// Sets the patch field that parameter `id` controls, converting units as `LaParams::patch`
/// does (times are milliseconds in parameters, seconds in the patch). Unknown ids and
/// mismatched values are ignored.
fn set_patch_value(patch: &mut Patch, id: &str, value: &Value) -> Option<()> {
    let common = &mut patch.common;
    match id {
        "st_12" => patch.structures[0] = value.variant::<StructureParam>()?.into(),
        "st_34" => patch.structures[1] = value.variant::<StructureParam>()?.into(),
        "lfo_rate" => common.lfo_rate_hz = value.number()?,
        "lfo_sync" => common.lfo_sync = value.flag()?,
        "lfo_div" => common.lfo_beats = value.variant::<LfoDivision>()?.beats(),
        "lfo_dly" => common.lfo_delay = value.number()? / 1000.0,
        "vc_mode" => common.mode = value.variant::<VoiceModeParam>()?.into(),
        "vc_porta" => common.portamento = value.number()? / 1000.0,
        "mst_vol" => common.volume = value.number()?,
        "mst_tune" => common.tune_cents = value.number()?,
        "mst_vint" => common.vintage = value.number()?,
        _ => {
            let (partial, field) = id.strip_prefix('p')?.split_once('_')?;
            let index = partial.parse::<usize>().ok()?.checked_sub(1)?;
            return set_partial(patch.partials.get_mut(index)?, field, value);
        }
    }
    Some(())
}

fn set_partial(partial: &mut PartialPatch, field: &str, value: &Value) -> Option<()> {
    if field == "on" {
        partial.enabled = value.flag()?;
        return Some(());
    }
    let (group, name) = field.split_once('_')?;
    let seconds = || value.number().map(|ms| ms / 1000.0);
    match group {
        "wg" => {
            let wave = &mut partial.wave;
            match name {
                "src" => wave.source = value.variant::<SourceParam>()?.into(),
                "wave" => wave.wave = value.variant::<WaveParam>()?.into(),
                "pcm" => wave.pcm = value.variant::<PcmParam>()?.into(),
                "pw" => wave.pulse_width = value.number()?,
                "pwv" => wave.pulse_width_velocity = value.number()?,
                "pwl" => wave.pulse_width_lfo = value.number()?,
                _ => return None,
            }
        }
        "pt" => {
            let pitch = &mut partial.pitch;
            match name {
                "crs" => pitch.coarse = value.number()?.round() as i32,
                "fine" => pitch.fine_cents = value.number()?,
                "key" => pitch.key_follow = value.number()?,
                "vib" => pitch.vibrato_cents = value.number()?,
                "env" => pitch.envelope.depth = value.number()?,
                "atk" => pitch.envelope.attack = seconds()?,
                "dec" => pitch.envelope.decay = seconds()?,
                _ => return None,
            }
        }
        "tvf" => {
            let tvf = &mut partial.tvf;
            match name {
                "cut" => tvf.cutoff_hz = value.number()?,
                "res" => tvf.resonance = value.number()?,
                "key" => tvf.key_follow = value.number()?,
                "vel" => tvf.velocity = value.number()?,
                "env" => tvf.envelope_octaves = value.number()?,
                "atk" => tvf.envelope.attack = seconds()?,
                "dec" => tvf.envelope.decay = seconds()?,
                "sus" => tvf.envelope.sustain = value.number()?,
                "rel" => tvf.envelope.release = seconds()?,
                _ => return None,
            }
        }
        "tva" => {
            let tva = &mut partial.tva;
            let envelope = &mut tva.envelope;
            match name {
                "lvl" => tva.level = value.number()?,
                "vel" => tva.velocity = value.number()?,
                "pan" => tva.pan = value.number()?,
                "tkf" => tva.time_key_follow = value.number()?,
                "atk" => envelope.attack = seconds()?,
                "dec1" => envelope.decay1 = seconds()?,
                "brk" => envelope.break_level = value.number()?,
                "dec2" => envelope.decay2 = seconds()?,
                "sus" => envelope.sustain = value.number()?,
                "rel" => envelope.release = seconds()?,
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::LaParams;
    use analysis::{all_finite, peak};
    use la_core::Synth;

    const SR: f32 = 48_000.0;

    /// Every factory preset, and Init, loads cleanly and plays a loud chord with headroom that
    /// ends after the release.
    #[test]
    fn factory_presets_load_and_play_a_loud_chord_with_headroom_that_ends() {
        let problems = LIBRARY.problems::<LaParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(factory().len(), LIBRARY.factory.len());
        for preset in factory().into_iter().chain([Preset::init()]) {
            let chord: &[u8] = if preset.name == "Warm Bass" {
                &[36, 43, 48, 52]
            } else {
                &[60, 64, 67, 71]
            };
            let mut synth = Synth::new(SR);
            synth.set_patch(&preset.patch());
            let (mut left, mut right) = (vec![0.0; 9 * SR as usize], vec![0.0; 9 * SR as usize]);
            let (held, released) = (SR as usize, 8 * SR as usize);
            for &key in chord {
                synth.note_on(key, 1.0);
            }
            synth.render(&mut left[..held], &mut right[..held]);
            for &key in chord {
                synth.note_off(key);
            }
            synth.render(&mut left[held..], &mut right[held..]);
            let mono: Vec<f32> = left
                .iter()
                .zip(&right)
                .map(|(l, r)| (l + r) * std::f32::consts::FRAC_1_SQRT_2)
                .collect();
            let (name, loudest) = (&preset.name, peak(&mono));
            assert!(all_finite(&mono), "{name}");
            assert!(
                loudest < 0.9,
                "{name}: a four-note chord peaks at {loudest}"
            );
            assert!(loudest > 0.15, "{name}: too quiet, {loudest}");
            let tail = peak(&mono[released..]);
            assert!(
                tail < 1e-3,
                "{name}: still sounding seven seconds after the release"
            );
        }
    }
}
