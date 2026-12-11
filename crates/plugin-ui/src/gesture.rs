//! Parameter changes with the begin/set/end bracketing hosts need to record automation.

use nih_plug::prelude::{Param, ParamSetter};

/// Sets a parameter inside a gesture the caller has already begun. Snaps stepped parameters and
/// skips the call when nothing would change. Returns whether the value changed.
pub(crate) fn set_normalized<P: Param>(setter: &ParamSetter, param: &P, normalized: f32) -> bool {
    let value = param.preview_plain(normalized);
    if value == param.unmodulated_plain_value() {
        return false;
    }
    setter.set_parameter(param, value);
    true
}

/// A complete one-shot gesture, for clicks, resets and wheel steps.
pub(crate) fn set_normalized_once<P: Param>(
    setter: &ParamSetter,
    param: &P,
    normalized: f32,
) -> bool {
    set_once(setter, param, param.preview_plain(normalized))
}

/// A complete one-shot gesture with a plain value.
pub(crate) fn set_once<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) -> bool {
    if value == param.unmodulated_plain_value() {
        return false;
    }
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
    true
}
