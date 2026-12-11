//! Renders a factory preset to a stereo WAV, for listening to it or looking at it:
//!
//! ```sh
//! cargo run -p sub-synth --example sub_render_preset -- "Cozy Sub" cozy-sub.wav 28,40 2 3
//! ```
//!
//! Arguments: the preset's name ("Init" for the init patch), the output file, comma-separated
//! keys (played together at velocity 0.8), how long they are held and how long the render is,
//! in seconds.

use sub_synth::presets::{self, Preset};
use sub_synth::sub_core::Synth;

const SAMPLE_RATE: u32 = 48_000;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, output, keys, hold, seconds] = &args[..] else {
        eprintln!("usage: sub_render_preset NAME OUTPUT.wav KEYS HOLD_SECONDS TOTAL_SECONDS");
        std::process::exit(2);
    };
    let init = Preset::init();
    let preset = if name == &init.name {
        init
    } else {
        let Some(preset) = presets::factory().into_iter().find(|p| &p.name == name) else {
            eprintln!("no factory preset {name}");
            std::process::exit(1);
        };
        preset
    };
    let keys: Vec<u8> = keys.split(',').map(|key| key.parse().unwrap()).collect();
    let hold: f32 = hold.parse().unwrap();
    let seconds: f32 = seconds.parse().unwrap();

    let mut synth = Synth::new(SAMPLE_RATE as f32);
    synth.set_patch(&presets::patch(&preset));
    synth.set_tempo(120.0);
    for &key in &keys {
        synth.note_on(key, 0.8);
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(output, spec).unwrap();
    let total = (seconds * SAMPLE_RATE as f32) as usize;
    let release = (hold * SAMPLE_RATE as f32) as usize;
    let (mut left, mut right) = ([0.0f32; 64], [0.0f32; 64]);
    let mut done = 0;
    while done < total {
        if done >= release && done < release + 64 {
            for &key in &keys {
                synth.note_off(key);
            }
        }
        let block = 64.min(total - done);
        synth.render(&mut left[..block], &mut right[..block]);
        for i in 0..block {
            writer.write_sample(left[i]).unwrap();
            writer.write_sample(right[i]).unwrap();
        }
        done += block;
    }
    writer.finalize().unwrap();
}
