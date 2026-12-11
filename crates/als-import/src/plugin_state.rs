//! nih-plug's saved state: JSON with plain parameter values and persisted fields. The song
//! crate stores these bytes as base64 with their length and checksum.

use crate::contract::{self, Kind};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A plain (unnormalised) parameter value, tagged with its kind as nih-plug expects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamValue {
    F32(f32),
    I32(i32),
    Bool(bool),
    /// An enum parameter's variant id.
    String(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginState {
    pub version: String,
    pub params: BTreeMap<String, ParamValue>,
    pub fields: BTreeMap<String, String>,
}

impl PluginState {
    pub fn new() -> Self {
        PluginState {
            version: contract::STATE_VERSION.into(),
            ..PluginState::default()
        }
    }

    /// Sets a contract parameter of `plugin` from a plain number, clamped into its range and
    /// encoded as its kind (a choice from its index).
    pub fn set(&mut self, plugin: &str, id: &str, value: f64) {
        let Some(kind) = contract::kind(plugin, id) else {
            debug_assert!(false, "{plugin} has no parameter {id}");
            return;
        };
        let value = kind.clamp(value);
        let encoded = match kind {
            Kind::Float { .. } => ParamValue::F32(value as f32),
            Kind::Int { .. } => ParamValue::I32(value as i32),
            Kind::Bool => ParamValue::Bool(value >= 0.5),
            Kind::Choice(ids) => ParamValue::String(ids[value as usize].to_string()),
        };
        self.params.insert(id.to_string(), encoded);
    }

    /// Sets a choice parameter by variant id.
    pub fn choose(&mut self, plugin: &str, id: &str, variant: &str) {
        match contract::kind(plugin, id) {
            Some(Kind::Choice(ids)) if ids.contains(&variant) => {
                self.params
                    .insert(id.to_string(), ParamValue::String(variant.to_string()));
            }
            _ => debug_assert!(false, "{plugin}: {id} has no variant {variant}"),
        }
    }

    /// The CLAP state stream nih-plug reads: the JSON's length as a little-endian u64, then
    /// the JSON.
    pub fn to_bytes(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).expect("plugin state is plain data");
        let mut bytes = (json.len() as u64).to_le_bytes().to_vec();
        bytes.extend(json);
        bytes
    }

    /// Reads a state stream, with or without the length prefix.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let json = match bytes.split_first_chunk::<8>() {
            Some((length, rest)) if u64::from_le_bytes(*length) as usize == rest.len() => rest,
            _ => bytes,
        };
        serde_json::from_slice(json).context("reading a plugin state")
    }

    /// A plain number for `id`, whatever its kind (choices give their variant's index).
    pub fn number(&self, plugin: &str, id: &str) -> Option<f64> {
        Some(match self.params.get(id)? {
            ParamValue::F32(v) => *v as f64,
            ParamValue::I32(v) => *v as f64,
            ParamValue::Bool(v) => *v as u8 as f64,
            ParamValue::String(variant) => match contract::kind(plugin, id)? {
                Kind::Choice(ids) => ids.iter().position(|v| v == variant)? as f64,
                _ => return None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract::{DELAY, FILTER};

    #[test]
    fn encodes_like_nih_plug_and_round_trips() {
        let mut state = PluginState::new();
        state.set(FILTER, "cutoff", 50_000.0);
        state.set(DELAY, "steps_l", 3.4);
        state.set(DELAY, "sync", 1.0);
        state.set(FILTER, "type", 2.0);
        state.choose(FILTER, "slope", "24");
        state.fields.insert("kit".into(), "{\"zones\":[]}".into());
        let bytes = state.to_bytes();
        let (length, json) = bytes.split_first_chunk::<8>().unwrap();
        assert_eq!(u64::from_le_bytes(*length) as usize, json.len());
        let text = String::from_utf8(json.to_vec()).unwrap();
        assert!(text.contains(r#""cutoff":{"f32":20000.0}"#), "{text}");
        assert!(text.contains(r#""steps_l":{"i32":3}"#), "{text}");
        assert!(text.contains(r#""sync":{"bool":true}"#), "{text}");
        assert!(text.contains(r#""type":{"string":"bp"}"#), "{text}");
        assert!(text.contains(r#""version":"0.1.0""#), "{text}");
        let back = PluginState::from_bytes(&state.to_bytes()).unwrap();
        assert_eq!(back, state);
        assert_eq!(
            PluginState::from_bytes(json).unwrap(),
            state,
            "plain JSON reads too"
        );
        assert_eq!(back.number(FILTER, "slope"), Some(1.0));
    }
}
