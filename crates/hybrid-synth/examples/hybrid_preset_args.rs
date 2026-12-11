//! Prints the `--set ID=VALUE` arguments that put a preset file into Tumeric Hybrid through
//! `mm-render note`, one per parameter that differs from its default. Both are what the host
//! sees: the numeric CLAP id nih-plug derives from the string id, and the CLAP value, which
//! nih-plug makes the normalized value (or the step index for stepped parameters):
//!
//! `cargo run -p hybrid-synth --example hybrid_preset_args -- crates/hybrid-synth/presets/rich-bells.ron`

use hybrid_synth::HybridParams;
use hybrid_synth::presets::Preset;
use nih_plug::prelude::Params;

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: hybrid_preset_args PRESET.ron");
    let text = std::fs::read_to_string(&path).expect("a readable preset file");
    let preset = Preset::from_ron(&text).expect("a valid preset");
    let params = HybridParams::default();
    let ids = params.param_map().into_iter().map(|(id, _, _)| id);
    for (id, (ptr, normalized)) in ids.zip(preset.normalized(&params)) {
        // SAFETY: the pointers point into `params`, alive until the end of `main`.
        unsafe {
            if normalized != ptr.default_normalized_value() {
                let value = match ptr.step_count() {
                    Some(steps) => (normalized * steps as f32).round(),
                    None => normalized,
                };
                println!("--set={}={value}", song::clap_param_id(&id));
            }
        }
    }
}
