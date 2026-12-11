//! Parameter values a patch is built from, for rendering presets without a host.

use std::collections::{HashMap, HashSet};

use nih_plug::prelude::{BoolParam, Enum, EnumParam, FloatParam, IntParam, Param, ParamPtr};

use super::{Preset, PresetParams};

/// Where a patch reads its parameter values from: the parameters themselves, or normalized
/// values loaded from a preset.
pub enum Values {
    Current,
    Loaded(HashMap<ParamPtr, f32>),
}

impl Values {
    /// The values `preset` sets for `params`. Only what the preset lists: the rest keeps its
    /// defaults exactly.
    pub fn of_preset<P: PresetParams>(params: &P, preset: &Preset) -> Self {
        let listed: HashSet<ParamPtr> = params
            .param_map()
            .into_iter()
            .filter(|(id, _, _)| preset.params.contains_key(id))
            .map(|(_, ptr, _)| ptr)
            .collect();
        let loaded = preset
            .normalized(params)
            .into_iter()
            .filter(|(ptr, _)| listed.contains(ptr))
            .collect();
        Self::Loaded(loaded)
    }

    fn plain<P: Param>(&self, param: &P) -> P::Plain {
        match self {
            Self::Current => param.modulated_plain_value(),
            Self::Loaded(loaded) => match loaded.get(&param.as_ptr()) {
                Some(&normalized) => param.preview_plain(normalized),
                None => param.modulated_plain_value(),
            },
        }
    }

    pub fn float(&self, param: &FloatParam) -> f32 {
        self.plain(param)
    }

    pub fn int(&self, param: &IntParam) -> i32 {
        self.plain(param)
    }

    pub fn flag(&self, param: &BoolParam) -> bool {
        self.plain(param)
    }

    pub fn choice<T: Enum + PartialEq>(&self, param: &EnumParam<T>) -> T {
        self.plain(param)
    }
}
