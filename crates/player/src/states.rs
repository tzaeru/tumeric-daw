//! Telling whether a plugin's settings changed by comparing two of its saved states. Plugins
//! may change settings that are not parameters (a sampler's kit, a preset's name) without
//! telling the host: nih-plug never reports such changes.
//!
//! nih-plug states are JSON behind an 8-byte length; for them the editor window's size and
//! the automated parameters are left out, since neither is an edit to keep. Other plugins'
//! states are compared byte for byte, unless automation moves their parameters.

use serde_json::Value;
use song::clap_param_id;

/// A field nih-plug plugins persist that only holds the editor window's size.
const EDITOR_STATE: &str = "editor-state";

/// Whether `now` holds the same settings as `before`, two states of one plugin.
/// `automated` are the CLAP ids of the parameters the song automates on it.
pub fn same_settings(before: &[u8], now: &[u8], automated: &[u32]) -> bool {
    if before == now {
        return true;
    }
    match (settings(before, automated), settings(now, automated)) {
        (Some(before), Some(now)) => before == now,
        // Opaque states: automation changes them while playing, so they tell nothing then.
        _ => !automated.is_empty(),
    }
}

/// A nih-plug state's JSON without the editor size and the automated parameters.
fn settings(state: &[u8], automated: &[u32]) -> Option<Value> {
    let (length, json) = state.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*length) != json.len() as u64 {
        return None;
    }
    let mut value: Value = serde_json::from_slice(json).ok()?;
    if let Some(fields) = value.get_mut("fields").and_then(Value::as_object_mut) {
        fields.remove(EDITOR_STATE);
    }
    if let Some(params) = value.get_mut("params").and_then(Value::as_object_mut) {
        params.retain(|id, _| !automated.contains(&clap_param_id(id)));
    }
    Some(value)
}
