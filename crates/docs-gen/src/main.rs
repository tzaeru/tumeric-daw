//! Regenerates the charts and editor screenshots in `docs/img/` by running the real DSP and
//! rendering the real editors headlessly, so the pictures follow the code.
//!
//! `cargo run -p docs-gen` regenerates everything; `cargo run -p docs-gen -- bit-sfx` only the
//! named components. Add a component by writing a module with a `generate` function and listing
//! it in `COMPONENTS`.

mod acid_synth;
mod bit_sfx;
mod chart;
mod chip_synth;
mod effects;
mod fm_synth;
mod fm_voice;
mod host_engine;
mod hybrid_synth;
mod instrument;
mod la_synth;
mod output;
mod pluck_synth;
mod plugin_ui_widgets;
mod sampler;
mod signals;
mod sub_synth;
mod voice_effect;
mod vox_synth;

use std::path::PathBuf;
use std::process::ExitCode;

use output::Output;

type Generator = fn(&Output) -> std::io::Result<()>;

const COMPONENTS: &[(&str, Generator)] = &[
    ("acid-synth", acid_synth::generate),
    ("bit-sfx", bit_sfx::generate),
    ("chip-synth", chip_synth::generate),
    ("effects", effects::generate),
    ("fm-synth", fm_synth::generate),
    ("host-engine", host_engine::generate),
    ("hybrid-synth", hybrid_synth::generate),
    ("la-synth", la_synth::generate),
    ("plugin-ui", plugin_ui_widgets::generate),
    ("pluck-synth", pluck_synth::generate),
    ("sampler", sampler::generate),
    ("sub-synth", sub_synth::generate),
    ("vox-synth", vox_synth::generate),
];

fn main() -> ExitCode {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    if let Some(unknown) = wanted
        .iter()
        .find(|name| !COMPONENTS.iter().any(|(known, _)| known == name))
    {
        let names: Vec<&str> = COMPONENTS.iter().map(|(name, _)| *name).collect();
        eprintln!("unknown component {unknown:?}; known: {}", names.join(", "));
        return ExitCode::FAILURE;
    }

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/img");
    let output = match Output::new(&dir) {
        Ok(output) => output,
        Err(error) => {
            eprintln!("cannot create docs/img: {error}");
            return ExitCode::FAILURE;
        }
    };
    let selected = COMPONENTS
        .iter()
        .filter(|(name, _)| wanted.is_empty() || wanted.iter().any(|w| w == name));
    for (name, generate) in selected {
        if let Err(error) = generate(&output) {
            eprintln!("{name}: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
