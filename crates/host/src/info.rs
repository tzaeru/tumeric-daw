//! Owned descriptions of a plugin's parameters and ports.

use clack_extensions::params::ParamInfoFlags;

/// One parameter as the plugin reports it. Values are CLAP "plain" values in `min..=max`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    /// Grouping path such as `"Osc 1/Envelope"`; often empty.
    pub module: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Only whole values between `min` and `max` are valid.
    pub stepped: bool,
    /// Stepped, and each step has a name (see `PluginInstance::value_to_text`).
    pub is_enum: bool,
    pub automatable: bool,
    pub hidden: bool,
    pub read_only: bool,
    /// The plugin's own bypass switch.
    pub is_bypass: bool,
}

impl ParamInfo {
    pub(crate) fn from_clack(info: &clack_extensions::params::ParamInfo) -> Self {
        let flags = info.flags;
        Self::sanitized(Self {
            id: info.id.get(),
            name: String::from_utf8_lossy(info.name).into_owned(),
            module: String::from_utf8_lossy(info.module).into_owned(),
            min: info.min_value,
            max: info.max_value,
            default: info.default_value,
            stepped: flags.contains(ParamInfoFlags::IS_STEPPED),
            is_enum: flags.contains(ParamInfoFlags::IS_ENUM),
            automatable: flags.contains(ParamInfoFlags::IS_AUTOMATABLE),
            hidden: flags.contains(ParamInfoFlags::IS_HIDDEN),
            read_only: flags.contains(ParamInfoFlags::IS_READONLY),
            is_bypass: flags.contains(ParamInfoFlags::IS_BYPASS),
        })
    }

    /// `info` with a usable range whatever the plugin reported: finite ends in order (an
    /// unusable end becomes 0 or 1) and a finite default inside them.
    pub fn sanitized(mut info: ParamInfo) -> ParamInfo {
        let finite = |v: f64, fallback: f64| if v.is_finite() { v } else { fallback };
        let (a, b) = (finite(info.min, 0.0), finite(info.max, 1.0));
        info.min = a.min(b);
        info.max = a.max(b);
        info.default = finite(info.default, info.min).clamp(info.min, info.max);
        info
    }

    /// `value` limited to the range, and rounded for stepped parameters. NaN becomes the
    /// default; a range reported upside down is used the right way round.
    pub fn clamp(&self, value: f64) -> f64 {
        let (low, high) = (self.min.min(self.max), self.min.max(self.max));
        let value = if value.is_nan() { self.default } else { value };
        let value = value.max(low).min(high);
        let value = if self.stepped { value.round() } else { value };
        if value.is_nan() { low } else { value }
    }

    /// `value` mapped to `0.0..=1.0`, e.g. for drawing a knob.
    pub fn normalize(&self, value: f64) -> f64 {
        let span = self.max - self.min;
        if span > 0.0 && span.is_finite() {
            let normalized = (self.clamp(value) - self.min) / span;
            if normalized.is_nan() {
                0.0
            } else {
                normalized.clamp(0.0, 1.0)
            }
        } else {
            0.0
        }
    }

    /// The inverse of [`normalize`](Self::normalize).
    pub fn denormalize(&self, normalized: f64) -> f64 {
        let normalized = if normalized.is_nan() {
            0.0
        } else {
            normalized.clamp(0.0, 1.0)
        };
        self.clamp(self.min + normalized * (self.max - self.min))
    }
}

/// Broad role of a plugin, judged from its ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginKind {
    /// Takes notes and produces audio without an audio input.
    Instrument,
    /// Has an audio input. Effects may also take notes (vocoders, gates).
    Effect,
    /// Neither, e.g. a note-only or analysis plugin.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPort {
    pub id: u32,
    pub name: String,
    pub channels: u32,
    pub is_main: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePort {
    pub id: u32,
    pub name: String,
    pub accepts_clap_notes: bool,
    pub accepts_midi: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    pub audio_inputs: Vec<AudioPort>,
    pub audio_outputs: Vec<AudioPort>,
    pub note_inputs: Vec<NotePort>,
    pub note_outputs: Vec<NotePort>,
}

impl Ports {
    pub fn kind(&self) -> PluginKind {
        if !self.audio_inputs.is_empty() && !self.audio_outputs.is_empty() {
            PluginKind::Effect
        } else if !self.audio_outputs.is_empty() {
            PluginKind::Instrument
        } else {
            PluginKind::Other
        }
    }

    /// Index of the main port in `ports`: the one flagged main, else the first.
    pub fn main_index(ports: &[AudioPort]) -> Option<usize> {
        ports
            .iter()
            .position(|p| p.is_main)
            .or((!ports.is_empty()).then_some(0))
    }

    /// Index in `audio_inputs` of the sidechain input: the first input besides the main one.
    pub fn sidechain_index(&self) -> Option<usize> {
        let main = Self::main_index(&self.audio_inputs);
        (0..self.audio_inputs.len()).find(|&index| Some(index) != main)
    }

    /// The sidechain input, if the plugin has one.
    pub fn sidechain(&self) -> Option<&AudioPort> {
        self.audio_inputs.get(self.sidechain_index()?)
    }
}
