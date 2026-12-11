//! Plays a WAV file through Tumeric Voice into another, for trying the sliders on a recorded
//! voice without a host.
//!
//! `cargo run -p fx-core --example voice -- IN.wav OUT.wav [gender=0.7] [body=0] [colour=0]
//! [breath=0] [pitch=0] [cents=0] [formant=0] [guide=KEY.wav] [to=sidechain|semitones|scale]
//! [key=c] [scale=major] [amount=0.6] [reach=2] [attack=60] [smooth=100] [release=250]
//! [notes=3] [vocode=0] [mix=1]`
//!
//! `guide=` is the sidechain: a WAV file of the line whose notes the voice is steered toward
//! and whose sound `vocode=` makes speak, at the same sample rate. Without it only
//! `to=semitones` and `to=scale` tune. `key=` is a note name (c, c#, d… b) and `scale=` one of
//! major, minor, harmonic_minor, major_pentatonic and minor_pentatonic. The output is the
//! input's length, with the effect's latency taken off the front.

use fx_core::effect::{StereoEffect, Transport};
use fx_core::voice::{Scale, TuneTo, Voice, VoiceSettings};

const BLOCK: usize = 256;
const KEYS: [&str; 12] = [
    "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b",
];

/// A WAV file's channels as floats, and its sample rate. A mono file fills both channels.
fn read(path: &str) -> ([Vec<f32>; 2], u32) {
    let mut reader = hound::WavReader::open(path).unwrap_or_else(|why| panic!("{path}: {why}"));
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let full_scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.unwrap() as f32 / full_scale)
                .collect()
        }
    };
    let channels = spec.channels as usize;
    let channel = |index: usize| -> Vec<f32> {
        samples
            .iter()
            .skip(index.min(channels - 1))
            .step_by(channels)
            .copied()
            .collect()
    };
    ([channel(0), channel(1)], spec.sample_rate)
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(input), Some(output)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: voice IN.wav OUT.wav [name=value]...");
        std::process::exit(2);
    };
    let mut settings = VoiceSettings::default();
    let mut guide = None;
    for argument in arguments {
        let (name, value) = argument.split_once('=').expect("options are name=value");
        let number = || value.parse::<f32>().expect("a number");
        match name {
            "gender" => settings.gender = number(),
            "body" => settings.body = number(),
            "colour" => settings.colour = number(),
            "breath" => settings.breath = number(),
            "pitch" => settings.semitones = number(),
            "cents" => settings.cents = number(),
            "formant" => settings.formant = number(),
            "guide" => guide = Some(value.to_owned()),
            "to" => {
                settings.tune_to = match value {
                    "sidechain" => TuneTo::Sidechain,
                    "semitones" => TuneTo::Semitones,
                    "scale" => TuneTo::Scale,
                    other => panic!("to=sidechain, to=semitones or to=scale, not {other}"),
                }
            }
            "key" => {
                let key = KEYS
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(value));
                settings.key = key.expect("a key: c, c#, d… b") as u32;
            }
            "scale" => {
                let scale = Scale::ALL.into_iter().find(|scale| scale.id() == value);
                settings.scale = scale.expect("a scale, such as major or minor_pentatonic");
            }
            "vocode" => settings.vocode = number(),
            "amount" => settings.amount = number(),
            "reach" => settings.reach = number(),
            "attack" => settings.attack_ms = number(),
            "smooth" => settings.smooth_ms = number(),
            "release" => settings.release_ms = number(),
            "notes" => settings.notes = number() as u32,
            "mix" => settings.mix = number(),
            other => panic!("unknown option {other}"),
        }
    }

    let ([mut left, mut right], sample_rate) = read(&input);
    let frames = left.len();
    let mut effect = Voice::new(sample_rate as f32);
    let latency = effect.latency_samples() as usize;
    left.resize(frames + latency, 0.0);
    right.resize(frames + latency, 0.0);
    let mut key = match &guide {
        Some(path) => {
            let (key, key_rate) = read(path);
            assert_eq!(key_rate, sample_rate, "the guide's sample rate differs");
            key
        }
        None => [Vec::new(), Vec::new()],
    };
    for channel in &mut key {
        channel.resize(frames + latency, 0.0);
    }

    let blocks = left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK));
    let keys = key[0].chunks(BLOCK).zip(key[1].chunks(BLOCK));
    for ((left, right), (key_left, key_right)) in blocks.zip(keys) {
        effect.set(&settings);
        effect.process_keyed(left, right, key_left, key_right, &Transport::default());
    }

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&output, spec).expect("the output file");
    for (left, right) in left[latency..].iter().zip(&right[latency..]) {
        for sample in [left, right] {
            let scaled = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round();
            writer.write_sample(scaled as i16).expect("a sample");
        }
    }
    writer.finalize().expect("the output file");
    let peak = left
        .iter()
        .chain(&right)
        .fold(0.0f32, |peak, x| peak.max(x.abs()));
    println!(
        "{output}: {:.2} s at {sample_rate} Hz, peak {:.1} dB",
        frames as f32 / sample_rate as f32,
        20.0 * peak.max(1e-9).log10()
    );
}
