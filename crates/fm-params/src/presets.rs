//! Tumeric FM's presets: the factory list, and building a `Patch` straight from a preset.
//!
//! The format and the files are shared with the other plugins in `plugin_ui::presets` and
//! re-exported here; the preset bar is `plugin_ui::PresetBar`. User presets live in
//! `$TUMERIC_FM_PRESETS`, or `$XDG_DATA_HOME/tumeric-daw/fm-synth/presets` (falling back to
//! `~/.local/share/...`).

use fm_core::{
    ChainPatch, ChannelPatch, FilterPatch, InputPatch, MixerPatch, OperatorPatch, Patch, VoicePatch,
};
pub use plugin_ui::presets::{
    FORMAT, INIT, Library, Preset, PresetParams, PresetState, UserPreset, Value, load_user,
    overwrite_user, save_user,
};

use crate::params::{
    AInputMode, ChainSelectParam, FilterSlopeParam, FilterTypeParam, LfoWaveParam, PitchModeParam,
    SyncDivision, VoiceModeParam, WaveformParam,
};

/// Tumeric FM's factory presets, in display order, and its user folder.
pub const LIBRARY: Library = Library {
    plugin: "fm-synth",
    env_var: Some("TUMERIC_FM_PRESETS"),
    factory: &[
        include_str!("../presets/tine-e-piano.ron"),
        include_str!("../presets/glass-bell.ron"),
        include_str!("../presets/wooden-marimba.ron"),
        include_str!("../presets/round-bass.ron"),
        include_str!("../presets/soft-bass.ron"),
        include_str!("../presets/woody-violin.ron"),
        include_str!("../presets/shawm.ron"),
        include_str!("../presets/chip-pluck.ron"),
        include_str!("../presets/metal-tick.ron"),
    ],
};

/// The factory presets, in display order.
pub fn factory() -> Vec<Preset> {
    LIBRARY.factory_presets()
}

/// Tumeric FM's synth settings straight from a preset, for rendering without a host.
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

/// Sets the patch field that parameter `id` controls, converting units as `FmParams::patch`
/// does. Unknown ids and mismatched values are ignored.
fn set_patch_value(patch: &mut Patch, id: &str, value: &Value) -> Option<()> {
    if let Some(field) = id.strip_prefix("mx_") {
        return set_mixer(&mut patch.mixer, field, value);
    }
    if let Some(rest) = id.strip_prefix("in_") {
        let (target, field) = rest.split_once('_')?;
        let input = match target {
            "c1" => &mut patch.chains[0].carrier_input,
            "c2" => &mut patch.chains[1].carrier_input,
            "a1" => &mut patch.chains[0].mod_a_input,
            "a2" => &mut patch.chains[1].mod_a_input,
            _ => return None,
        };
        return set_input(input, field, value);
    }
    if let Some(field) = id.strip_prefix("vc_") {
        return set_voice(&mut patch.voice, field, value);
    }
    if let Some(field) = id.strip_prefix("pe_") {
        let envelope = &mut patch.voice.pitch_envelope;
        match field {
            "amt" => envelope.amount = value.number()?,
            "atk" => envelope.attack = value.number()? / 1000.0,
            "dec" => envelope.decay = value.number()? / 1000.0,
            "ch" => envelope.chains = value.variant::<ChainSelectParam>()?.into(),
            _ => return None,
        }
        return Some(());
    }
    if let Some(field) = id.strip_prefix("flt_") {
        return set_filter(&mut patch.filter, field, value);
    }
    if let Some(field) = id.strip_prefix("lfo_") {
        let lfo = &mut patch.voice.lfo;
        match field {
            "wave" => lfo.waveform = value.variant::<LfoWaveParam>()?.into(),
            "rate" => lfo.rate_hz = value.number()?,
            "sync" => lfo.sync = value.flag()?,
            "div" => lfo.sync_beats = value.variant::<SyncDivision>()?.beats(),
            "retrig" => lfo.retrigger = value.flag()?,
            "dly" => lfo.delay = value.number()? / 1000.0,
            "fade" => lfo.fade = value.number()? / 1000.0,
            "pitch" => lfo.pitch_cents = value.number()?,
            "amp" => lfo.amplitude = value.number()?,
            "idx" => lfo.index = value.number()?,
            "ch" => lfo.chains = value.variant::<ChainSelectParam>()?.into(),
            _ => return None,
        }
        return Some(());
    }
    let (chain, field) = id.split_once('_')?;
    let chain = match chain {
        "c1" => &mut patch.chains[0],
        "c2" => &mut patch.chains[1],
        _ => return None,
    };
    set_chain(chain, field, value)
}

fn set_chain(chain: &mut ChainPatch, field: &str, value: &Value) -> Option<()> {
    match field {
        "on" => chain.enabled = value.flag()?,
        "tr" => chain.transpose_semitones = value.number()?.round() as i32,
        "ft" => chain.fine_tune_cents = value.number()?,
        _ => {
            let (operator, field) = field.split_once('_')?;
            let operator = match operator {
                "car" => &mut chain.carrier,
                "ma" if field == "on" => {
                    chain.mod_a.enabled = value.flag()?;
                    return Some(());
                }
                "mb" if field == "on" => {
                    chain.mod_b.enabled = value.flag()?;
                    return Some(());
                }
                "ma" => &mut chain.mod_a.operator,
                "mb" => &mut chain.mod_b.operator,
                _ => return None,
            };
            return set_operator(operator, field, value);
        }
    }
    Some(())
}

fn set_operator(operator: &mut OperatorPatch, field: &str, value: &Value) -> Option<()> {
    let envelope = &mut operator.envelope;
    match field {
        "wave" => operator.waveform = value.variant::<WaveformParam>()?.into(),
        "shp" => operator.shape = value.number()?,
        "mode" => operator.pitch_mode = value.variant::<PitchModeParam>()?.into(),
        "crs" => operator.coarse = value.number()?.round().clamp(0.0, 255.0) as u8,
        "fine" => operator.fine = value.number()?,
        "hz" => operator.fixed_hz = value.number()?,
        "det" => operator.detune_cents = value.number()?,
        "lvl" => operator.level = value.number()?,
        "vel" => operator.velocity_sensitivity = value.number()?,
        "fb" => operator.feedback = value.number()?,
        "atk" => envelope.attack = value.number()? / 1000.0,
        "dec" => envelope.decay = value.number()? / 1000.0,
        "sus" => envelope.sustain = value.number()?,
        "rel" => envelope.release = value.number()? / 1000.0,
        "kl" => operator.key_level = value.number()?,
        "kr" => operator.key_rate = value.number()?,
        _ => return None,
    }
    Some(())
}

fn set_input(input: &mut InputPatch, field: &str, value: &Value) -> Option<()> {
    match field {
        "src_a1" | "src_b1" => input.sources[0] = value.flag()?,
        "src_a2" | "src_b2" => input.sources[1] = value.flag()?,
        // Both box kinds share the variant ids.
        "mode" => input.mode = value.variant::<AInputMode>()?.into(),
        "bal" => input.balance = value.number()?,
        "stk" => input.stack = value.number()?,
        "pm" => input.depths.phase = value.number()?,
        "fm" => input.depths.frequency = value.number()?,
        "am" => input.depths.amplitude = value.number()?,
        "sm" => input.depths.shape = value.number()?,
        _ => return None,
    }
    Some(())
}

fn set_mixer(mixer: &mut MixerPatch, field: &str, value: &Value) -> Option<()> {
    if field == "gain" {
        mixer.master_gain = value.number()?;
        return Some(());
    }
    let (chain, field) = field.split_once('_')?;
    let channel: &mut ChannelPatch = match chain {
        "c1" => &mut mixer.channels[0],
        "c2" => &mut mixer.channels[1],
        _ => return None,
    };
    match field {
        "lvl" => channel.level = value.number()?,
        "pan" => channel.pan = value.number()?,
        "lo" => channel.eq.low_db = value.number()?,
        "mid" => channel.eq.mid_db = value.number()?,
        "mhz" => channel.eq.mid_hz = value.number()?,
        "hi" => channel.eq.high_db = value.number()?,
        _ => return None,
    }
    Some(())
}

fn set_filter(filter: &mut FilterPatch, field: &str, value: &Value) -> Option<()> {
    let envelope = &mut filter.envelope;
    match field {
        "on" => filter.enabled = value.flag()?,
        "type" => filter.kind = value.variant::<FilterTypeParam>()?.into(),
        "slope" => filter.slope = value.variant::<FilterSlopeParam>()?.into(),
        "cut" => filter.cutoff_hz = value.number()?,
        "res" => filter.resonance = value.number()?,
        "key" => filter.key_tracking = value.number()?,
        "env" => filter.envelope_octaves = value.number()?,
        "vel" => filter.velocity = value.number()?,
        "atk" => envelope.attack = value.number()? / 1000.0,
        "dec" => envelope.decay = value.number()? / 1000.0,
        "sus" => envelope.sustain = value.number()?,
        "rel" => envelope.release = value.number()? / 1000.0,
        _ => return None,
    }
    Some(())
}

fn set_voice(voice: &mut VoicePatch, field: &str, value: &Value) -> Option<()> {
    match field {
        "mode" => voice.mode = value.variant::<VoiceModeParam>()?.into(),
        "glide" => voice.glide = value.number()? / 1000.0,
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use fm_core::Synth;

    use super::*;
    use crate::FmParams;

    /// Plays `keys` together at full velocity for a second and returns `seconds` of the left
    /// channel.
    fn play_chord(patch: &Patch, keys: &[u8], seconds: f32) -> Vec<f32> {
        const SR: f32 = 48_000.0;
        let mut synth = Synth::new(SR);
        synth.set_patch(patch);
        for &key in keys {
            synth.note_on(key, 1.0);
        }
        let len = (seconds * SR) as usize;
        let (mut left, mut right) = (vec![0.0; len], vec![0.0; len]);
        let release = SR as usize;
        synth.render(&mut left[..release], &mut right[..release]);
        for &key in keys {
            synth.note_off(key);
        }
        synth.render(&mut left[release..], &mut right[release..]);
        left
    }

    /// Every factory preset parses with only known ids and values, has headroom for a loud
    /// four-note chord without being too quiet, and ends.
    #[test]
    fn every_factory_preset_loads_has_headroom_and_ends() {
        assert_eq!(factory().len(), LIBRARY.factory.len());
        let problems = LIBRARY.problems::<FmParams>();
        assert!(problems.is_empty(), "{problems:#?}");
        for preset in factory() {
            let chord: &[u8] = if preset.name == "Round Bass" {
                &[36, 43, 48, 52]
            } else {
                &[60, 64, 67, 71]
            };
            let out = play_chord(&preset.patch(), chord, 8.0);
            let name = &preset.name;
            let peak = analysis::peak(&out);
            assert!(analysis::all_finite(&out), "{name}");
            assert!(peak < 0.9, "{name}: a four-note chord peaks at {peak}");
            assert!(peak > 0.15, "{name}: too quiet, {peak}");
            let last_second = analysis::peak(&out[7 * 48_000..]);
            assert!(
                last_second < 1e-3,
                "{name}: still ringing after seven seconds"
            );
        }
    }
}
