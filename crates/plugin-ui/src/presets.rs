//! Presets for any plugin: named parameter values keyed by stable parameter id, stored as RON.
//!
//! A number is the parameter's plain value in the unit the plugin declares (Tumeric FM's times
//! are milliseconds), a switch is `true`/`false` and a choice is its variant id (`"sine"`,
//! `"legato"`). Missing ids load as their defaults and unknown ids are ignored, so presets
//! survive parameters being added or removed later.
//!
//! A plugin declares its factory presets and user folder as a [`Library`], nests a
//! [`PresetState`] in its parameters so the loaded preset's name is saved with the project, and
//! implements [`PresetParams`]. The editor's [`PresetBar`](crate::PresetBar) does the rest.
//! Files are read and written on the editor thread only. See `docs/plugin-ui.html#presets`.

mod files;
mod library;
mod state;
mod values;

use std::collections::{BTreeMap, HashMap};

use nih_plug::prelude::{Enum, ParamPtr, ParamSetter, Params};
use serde::{Deserialize, Serialize};

pub use files::{UserPreset, load_user, overwrite_user, save_user};
pub use library::Library;
pub use state::{PresetParams, PresetState};
pub use values::Values;

/// The newest preset format this code reads and the one it writes.
pub const FORMAT: u32 = 1;
/// The name of the preset with every parameter at its default.
pub const INIT: &str = "Init";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    /// The value of a float or integer parameter.
    pub fn number(&self) -> Option<f32> {
        match self {
            Value::Number(number) => Some(*number as f32),
            _ => None,
        }
    }

    /// The value of a switch.
    pub fn flag(&self) -> Option<bool> {
        match self {
            Value::Bool(on) => Some(*on),
            _ => None,
        }
    }

    /// The variant of a choice, by its stable id.
    pub fn variant<T: Enum>(&self) -> Option<T> {
        let Value::Text(id) = self else {
            return None;
        };
        let index = T::ids()?.iter().position(|candidate| candidate == id)?;
        Some(T::from_index(index))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub format: u32,
    pub name: String,
    pub params: BTreeMap<String, Value>,
}

impl Preset {
    /// A preset with no values: every parameter at its default.
    pub fn init() -> Self {
        Self {
            format: FORMAT,
            name: INIT.into(),
            params: BTreeMap::new(),
        }
    }

    /// Every parameter's current value, but those [not in presets](PresetParams::NOT_IN_PRESETS).
    pub fn capture<P: PresetParams>(name: &str, params: &P) -> Self {
        let params = params
            .param_map()
            .into_iter()
            .filter(|(id, _, _)| !P::NOT_IN_PRESETS.contains(&id.as_str()))
            // SAFETY: the pointers come from `params`, which outlives this call.
            .map(|(id, ptr, _)| (id, unsafe { value_of(ptr) }))
            .collect();
        Self {
            format: FORMAT,
            name: name.into(),
            params,
        }
    }

    pub fn to_ron(&self) -> String {
        let config = ron::ser::PrettyConfig::new().depth_limit(2);
        ron::ser::to_string_pretty(self, config).expect("presets are plain data")
    }

    pub fn from_ron(text: &str) -> Result<Self, String> {
        let preset: Self = ron::from_str(text).map_err(|error| error.to_string())?;
        if preset.format > FORMAT {
            return Err(format!(
                "preset format {} is newer than {FORMAT}",
                preset.format
            ));
        }
        Ok(preset)
    }

    /// The normalized value every parameter of `params` takes when this preset loads, in
    /// `param_map` order. Those [not in presets](PresetParams::NOT_IN_PRESETS) keep theirs.
    pub fn normalized<P: PresetParams>(&self, params: &P) -> Vec<(ParamPtr, f32)> {
        // Choices are resolved on a scratch copy: its enum parameters can be set by variant id.
        let scratch = P::default();
        let scratch = pointers(&scratch);
        params
            .param_map()
            .into_iter()
            .map(|(id, ptr, _)| {
                if P::NOT_IN_PRESETS.contains(&id.as_str()) {
                    // SAFETY: `ptr` points into `params`, alive for this whole call.
                    return (ptr, unsafe { ptr.unmodulated_normalized_value() });
                }
                // SAFETY: both pointer sets point into parameters alive for this whole call.
                let value = self.params.get(&id).and_then(|value| unsafe {
                    normalized_of(ptr, scratch.get(&id).copied(), value)
                });
                (
                    ptr,
                    value.unwrap_or_else(|| unsafe { ptr.default_normalized_value() }),
                )
            })
            .collect()
    }

    /// Loads the values into `params` through the host, one gesture per changed parameter. The
    /// preset bar also records the name in the plugin's [`PresetState`].
    pub fn apply<P: PresetParams>(&self, params: &P, setter: &ParamSetter) {
        for (ptr, normalized) in self.normalized(params) {
            // SAFETY: `ptr` points into `params`, which the editor keeps alive.
            unsafe {
                if ptr.unmodulated_normalized_value() == normalized {
                    continue;
                }
                let context = setter.raw_context;
                context.raw_begin_set_parameter(ptr);
                context.raw_set_parameter_normalized(ptr, normalized);
                context.raw_end_set_parameter(ptr);
            }
        }
    }
}

/// Every parameter of `params` by id.
fn pointers<P: Params + ?Sized>(params: &P) -> HashMap<String, ParamPtr> {
    params
        .param_map()
        .into_iter()
        .map(|(id, ptr, _)| (id, ptr))
        .collect()
}

/// # Safety
/// `ptr` must point to a live parameter.
unsafe fn value_of(ptr: ParamPtr) -> Value {
    unsafe {
        match ptr {
            ParamPtr::BoolParam(param) => Value::Bool((*param).value()),
            ParamPtr::EnumParam(param) => match (*param).unmodulated_plain_id() {
                Some(id) => Value::Text(id.into()),
                None => Value::Number(ptr.unmodulated_plain_value() as f64),
            },
            ParamPtr::FloatParam(_) | ParamPtr::IntParam(_) => {
                let plain = ptr.unmodulated_plain_value();
                // The shortest decimal that reads back as the same f32: "250" not "250.000001".
                Value::Number(plain.to_string().parse().unwrap_or(plain as f64))
            }
        }
    }
}

/// The normalized value `value` gives the parameter `ptr`, or `None` when it cannot take it.
/// Choices are resolved by setting `scratch`, a parameter with the same id that may change.
///
/// # Safety
/// `ptr` and `scratch` must point to live parameters with the same id.
unsafe fn normalized_of(ptr: ParamPtr, scratch: Option<ParamPtr>, value: &Value) -> Option<f32> {
    unsafe {
        match (ptr, value) {
            (ParamPtr::BoolParam(_), Value::Bool(on)) => Some(if *on { 1.0 } else { 0.0 }),
            (ParamPtr::EnumParam(_), Value::Text(id)) => match scratch {
                Some(ParamPtr::EnumParam(param)) if (*param).set_from_id(id) => {
                    Some(ParamPtr::EnumParam(param).unmodulated_normalized_value())
                }
                _ => None,
            },
            (ParamPtr::FloatParam(_) | ParamPtr::IntParam(_), Value::Number(number)) => {
                Some(ptr.preview_normalized(*number as f32))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use nih_plug::prelude::*;

    use super::*;

    #[derive(Enum, Debug, PartialEq, Clone, Copy)]
    pub enum Wave {
        #[id = "sine"]
        Sine,
        #[id = "saw"]
        Saw,
        #[id = "square"]
        Square,
    }

    /// A small plugin's parameters: one of each kind, and the preset state.
    #[derive(Params)]
    pub struct TestParams {
        #[nested]
        pub preset: PresetState,
        #[persist = "editor-state"]
        pub editor_state: crate::EditorState,
        #[id = "level"]
        pub level: FloatParam,
        #[id = "steps"]
        pub steps: IntParam,
        #[id = "on"]
        pub on: BoolParam,
        #[id = "wave"]
        pub wave: EnumParam<Wave>,
    }

    impl TestParams {
        pub fn with_defaults(level: f32, steps: i32, on: bool, wave: Wave) -> Self {
            Self {
                preset: PresetState::default(),
                editor_state: crate::EditorState::new((300, 200)),
                level: FloatParam::new("Level", level, FloatRange::Linear { min: 0.0, max: 2.0 }),
                steps: IntParam::new("Steps", steps, IntRange::Linear { min: 0, max: 8 }),
                on: BoolParam::new("On", on),
                wave: EnumParam::new("Wave", wave),
            }
        }
    }

    impl Default for TestParams {
        fn default() -> Self {
            Self::with_defaults(0.5, 2, false, Wave::Sine)
        }
    }

    impl PresetParams for TestParams {
        fn preset_state(&self) -> &PresetState {
            &self.preset
        }
    }

    /// The normalized values a preset loads, by parameter id.
    fn loaded(preset: &Preset) -> HashMap<String, f32> {
        let params = TestParams::default();
        let ids = params.param_map().into_iter().map(|(id, _, _)| id);
        ids.zip(preset.normalized(&params).into_iter().map(|(_, v)| v))
            .collect()
    }

    /// A captured preset round-trips through RON and loads each captured value. A hand-written
    /// one loads what the parameters know (choices by their variant id), and leaves what is
    /// missing or unusable at its default; a patch built from it (`Values::of_preset`) reads
    /// the same.
    #[test]
    fn presets_round_trip_through_ron_and_load_what_they_can() {
        let params = TestParams::with_defaults(1.25, 7, true, Wave::Square);
        let preset = Preset::capture("Everything", &params);
        let text = preset.to_ron();
        assert!(text.contains("\"wave\": \"square\""), "{text}");
        assert!(text.contains("\"level\": 1.25"), "{text}");
        assert!(text.contains("\"on\": true"), "{text}");
        assert!(
            !text.contains("preset"),
            "the preset state is no parameter: {text}"
        );
        assert_eq!(Preset::from_ron(&text).unwrap(), preset);
        assert!(Preset::from_ron(&text.replace("format: 1", "format: 2")).is_err());
        let values = loaded(&preset);
        for (id, ptr) in &pointers(&params) {
            let captured = unsafe { ptr.unmodulated_normalized_value() };
            assert!((values[id] - captured).abs() < 1e-6, "{id}");
        }

        let preset = Preset::from_ron(
            r#"(
                format: 1,
                name: "Sparse",
                params: {
                    "level": 2.0,
                    "wave": "saw",
                    "no_such_param": 3,
                    "on": "not a switch",
                },
            )"#,
        )
        .unwrap();
        let params = TestParams::default();
        let values = loaded(&preset);
        let defaults = loaded(&Preset::init());
        assert_eq!(values.len(), 4, "only known parameters");
        assert_eq!(values["level"], 1.0, "known and valid: loaded");
        assert_eq!(values["wave"], params.wave.preview_normalized(Wave::Saw));
        for id in ["steps", "on"] {
            assert_eq!(values[id], defaults[id], "{id}: missing or unusable");
        }
        assert_eq!(Value::Text("triangle".into()).variant::<Wave>(), None);
        let read = Values::of_preset(&params, &preset);
        assert_eq!(read.float(&params.level), 2.0);
        assert_eq!(read.choice(&params.wave), Wave::Saw);
        assert_eq!((read.int(&params.steps), read.flag(&params.on)), (2, false));
        assert_eq!(
            params.wave.value(),
            Wave::Sine,
            "resolving left the parameters alone"
        );
    }
}
