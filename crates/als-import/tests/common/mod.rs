//! Checks the importer's contract table against a plugin's own parameters. Each plugin
//! crate gets its own test binary: every one exports a CLAP entry point, so two cannot link
//! together.

use als_import::contract::{self, Kind};
use nih_plug::prelude::{ParamPtr, Params};

pub fn check(plugin: &str, params: &dyn Params, ignored: &[&str]) {
    let problems = problems(plugin, params, ignored);
    assert!(problems.is_empty(), "{plugin}:\n{}", problems.join("\n"));
}

/// Every difference between the contract table and the plugin's parameters.
fn problems(plugin: &str, params: &dyn Params, ignored: &[&str]) -> Vec<String> {
    let mut problems = Vec::new();
    let map = params.param_map();
    for (id, ptr, _) in &map {
        if ignored.contains(&id.as_str()) {
            continue;
        }
        let Some(kind) = contract::kind(plugin, id) else {
            problems.push(format!("the importer does not know `{id}`"));
            continue;
        };
        let mut fail = |message: String| problems.push(format!("{id}: {message}"));
        // SAFETY: the pointers point into `params`, alive for this whole function.
        unsafe {
            match (*ptr, kind) {
                (ParamPtr::FloatParam(_), Kind::Float { min, max, .. }) => {
                    let lo = ptr.preview_plain(0.0) as f64;
                    let hi = ptr.preview_plain(1.0) as f64;
                    if (lo - min).abs() > 1e-3 * min.abs().max(1.0)
                        || (hi - max).abs() > 1e-3 * max.abs().max(1.0)
                    {
                        fail(format!("range {lo}..{hi}, contract {min}..{max}"));
                        continue;
                    }
                    // Both directions, across the knob: plain to normalised (what automation
                    // lanes store) and back.
                    for t in [0.02, 0.1, 0.25, 0.37, 0.5, 0.63, 0.75, 0.9, 0.98] {
                        let plain = min + (max - min) * t;
                        let theirs = ptr.preview_normalized(plain as f32) as f64;
                        let ours = kind.clap_value(plain);
                        if (theirs - ours).abs() > 1e-3 {
                            fail(format!(
                                "at {plain} the plugin normalizes to {theirs}, the importer to {ours}"
                            ));
                            break;
                        }
                        let theirs = ptr.preview_plain(t as f32) as f64;
                        let ours = kind.plain_value(t);
                        // A knob that steps (whole semitones) snaps the plain value.
                        let snapped = theirs.fract() == 0.0 && (theirs - ours.round()).abs() < 1e-9;
                        if !snapped && (theirs - ours).abs() > 1e-3 * (max - min).abs().max(1.0) {
                            fail(format!(
                                "at {t} of the knob the plugin has {theirs}, the importer {ours}"
                            ));
                            break;
                        }
                    }
                }
                (ParamPtr::IntParam(_), Kind::Int { min, max }) => {
                    let (lo, hi) = (ptr.preview_plain(0.0) as i32, ptr.preview_plain(1.0) as i32);
                    if (lo, hi) != (min, max) {
                        fail(format!("range {lo}..{hi}, contract {min}..{max}"));
                    }
                }
                (ParamPtr::BoolParam(_), Kind::Bool) => {}
                (ParamPtr::EnumParam(inner), Kind::Choice(ids)) => {
                    if (*inner).len() != ids.len() {
                        fail(format!(
                            "{} variants, contract {}",
                            (*inner).len(),
                            ids.len()
                        ));
                    }
                    for variant in ids {
                        if !(*inner).set_from_id(variant) {
                            fail(format!("no variant {variant}"));
                        }
                    }
                }
                (other, kind) => fail(format!("plugin has {other:?}, contract says {kind:?}")),
            }
        }
    }
    problems
}
