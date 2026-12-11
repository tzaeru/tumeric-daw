use bit_core::{
    BITS_RANGE, BREADTH_RANGE, BittifySettings, HIGH_PASS_RANGE, LOW_PASS_RANGE, NormalizeMode,
    NormalizeSettings, RATE_RANGE, Range, RateSettings, Settings, ToneSettings,
};
use std::collections::HashMap;

use nih_plug::prelude::*;
use plugin_ui::EditorState;
use plugin_ui::presets::{Preset, PresetParams, PresetState};

use crate::editor::SIZE;

/// Songs store automation by these ids, so they must never change. The test below pins them.
#[derive(Params)]
pub struct BitSfxParams {
    /// The editor window; its size is fixed, so a size a song saved is not restored.
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,

    #[id = "norm_on"]
    pub normalize_on: BoolParam,
    #[id = "norm_mode"]
    pub normalize_mode: EnumParam<Mode>,
    #[id = "norm_breadth"]
    pub breadth: FloatParam,
    #[id = "norm_strength"]
    pub normalize_strength: FloatParam,

    #[id = "rate_on"]
    pub rate_on: BoolParam,
    #[id = "rate_hz"]
    pub rate: FloatParam,

    #[id = "bits_on"]
    pub bittify_on: BoolParam,
    #[id = "bits"]
    pub bits: FloatParam,
    #[id = "bits_strength"]
    pub bittify_strength: FloatParam,

    #[id = "tone_on"]
    pub tone_on: BoolParam,
    #[id = "tone_lp"]
    pub low_pass: FloatParam,
    #[id = "tone_hp"]
    pub high_pass: FloatParam,

    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "out_gain"]
    pub output_gain: FloatParam,
}

/// Normalize's mode as a host-visible choice. Variant ids are stored in songs too.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[id = "peak-keep"]
    #[name = "Peak-keep"]
    PeakKeep,
    #[id = "hold"]
    #[name = "Hold"]
    Hold,
}

impl From<Mode> for NormalizeMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::PeakKeep => NormalizeMode::PeakKeep,
            Mode::Hold => NormalizeMode::Hold,
        }
    }
}

const SMOOTHING_MS: f32 = 20.0;
const OUTPUT_DB: Range = Range::new(-24.0, 12.0);

impl Default for BitSfxParams {
    fn default() -> Self {
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),

            normalize_on: BoolParam::new("Normalize", false),
            normalize_mode: EnumParam::new("Normalize Mode", Mode::PeakKeep),
            breadth: decimal(
                "Normalize Breadth",
                4.0,
                FloatRange::Skewed {
                    min: BREADTH_RANGE.min,
                    max: BREADTH_RANGE.max,
                    factor: FloatRange::skew_factor(-1.5),
                },
                " smp",
            ),
            normalize_strength: percentage("Normalize Strength", 1.0),

            rate_on: BoolParam::new("Rate", false),
            rate: frequency("Rate Frequency", 8_000.0, RATE_RANGE),

            bittify_on: BoolParam::new("Bittify", true),
            bits: decimal("Bits", 8.0, linear(BITS_RANGE), " bits"),
            bittify_strength: percentage("Bittify Strength", 1.0),

            tone_on: BoolParam::new("Tone", true),
            low_pass: frequency("Tone Low-pass", 20_000.0, LOW_PASS_RANGE),
            high_pass: frequency("Tone High-pass", 10.0, HIGH_PASS_RANGE),

            mix: percentage("Mix", 1.0),
            output_gain: decimal("Output", 0.0, linear(OUTPUT_DB), " dB"),
        }
    }
}

fn linear(range: Range) -> FloatRange {
    FloatRange::Linear {
        min: range.min,
        max: range.max,
    }
}

/// Shown to one decimal place.
fn decimal(name: &str, default: f32, range: FloatRange, unit: &'static str) -> FloatParam {
    FloatParam::new(name, default, range)
        .with_smoother(SmoothingStyle::Linear(SMOOTHING_MS))
        .with_unit(unit)
        .with_value_to_string(formatters::v2s_f32_rounded(1))
}

fn percentage(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_smoother(SmoothingStyle::Linear(SMOOTHING_MS))
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn frequency(name: &str, default: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_smoother(SmoothingStyle::Logarithmic(SMOOTHING_MS))
    .with_value_to_string(plugin_ui::format::hz_then_khz(0))
    .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

impl PresetParams for BitSfxParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl BitSfxParams {
    /// The DSP settings for the next sample, advancing every smoother by one step.
    pub fn next_settings(&self) -> Settings {
        self.settings_with(
            |param| param.smoothed.next(),
            |param| param.value(),
            self.normalize_mode.value(),
        )
    }

    /// The DSP settings `preset` makes, for rendering it without a host: its values over the
    /// defaults, as the plugin holds them once the smoothers settle.
    pub fn preset_settings(preset: &Preset) -> Settings {
        let params = Self::default();
        let loaded: HashMap<ParamPtr, f32> = preset.normalized(&params).into_iter().collect();
        let normalized = |ptr: ParamPtr| loaded.get(&ptr).copied().unwrap_or(0.0);
        params.settings_with(
            |param| param.preview_plain(normalized(param.as_ptr())),
            |param| param.preview_plain(normalized(param.as_ptr())),
            params
                .normalize_mode
                .preview_plain(normalized(params.normalize_mode.as_ptr())),
        )
    }

    /// The settings with each float from `float` and each switch from `flag`, in field order.
    fn settings_with(
        &self,
        float: impl Fn(&FloatParam) -> f32,
        flag: impl Fn(&BoolParam) -> bool,
        mode: Mode,
    ) -> Settings {
        Settings {
            normalize: NormalizeSettings {
                enabled: flag(&self.normalize_on),
                mode: mode.into(),
                breadth: float(&self.breadth),
                strength: float(&self.normalize_strength),
            },
            rate: RateSettings {
                enabled: flag(&self.rate_on),
                rate_hz: float(&self.rate),
            },
            bittify: BittifySettings {
                enabled: flag(&self.bittify_on),
                bits: float(&self.bits),
                strength: float(&self.bittify_strength),
            },
            tone: ToneSettings {
                enabled: flag(&self.tone_on),
                low_pass_hz: float(&self.low_pass),
                high_pass_hz: float(&self.high_pass),
            },
            mix: float(&self.mix),
            output_gain: util::db_to_gain_fast(float(&self.output_gain)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Songs store automation by parameter id: the ids and the Mode variant ids never change.
    /// Every value text round-trips through a host: clap-validator's `param-conversions` test
    /// samples each range at a few dozen points; this sweeps it densely, so unit or sign
    /// switches at rounding boundaries cannot hide.
    #[test]
    fn parameter_ids_never_change_and_texts_round_trip_through_a_host() {
        let ids: Vec<String> = BitSfxParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        assert_eq!(
            ids,
            [
                "norm_on",
                "norm_mode",
                "norm_breadth",
                "norm_strength",
                "rate_on",
                "rate_hz",
                "bits_on",
                "bits",
                "bits_strength",
                "tone_on",
                "tone_lp",
                "tone_hp",
                "mix",
                "out_gain",
            ]
        );
        assert_eq!(Mode::ids(), Some(&["peak-keep", "hold"][..]));

        let params = BitSfxParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}
