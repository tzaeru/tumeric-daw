//! Says something into a WAV file, for trying the notation and the sliders without a host.
//!
//! `cargo run -p vox-core --example say -- "moi!" moi.wav [key=60] [gender=0.5] [age=-1]
//! [depth=0] [mood=happy] [amount=1] [pitch=0] [tension=0.55] [breath=0.15] [rough=0.1]
//! [creak=0] [nasal=0] [speed=1] [expression=1] [inflection=0] [clarity=0.7] [vary=0]
//! [tune=0] [vibrato=0] [level=1] [hold=0.8]`
//!
//! `hold=` holds the key for that many seconds with Hold on; `tune=1` is In tune. Variation is
//! off unless `vary=` is given, so the same line makes the same file.

use vox_core::{Mood, Patch, Synth, Utterance, Word};

const SAMPLE_RATE: u32 = 48_000;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(text), Some(path)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: say TEXT OUT.wav [name=value]...");
        std::process::exit(2);
    };
    let mut patch = Patch::default();
    patch.speech.word = Word::Custom;
    patch.speech.variation = 0.0;
    let mut key = 60u8;
    let mut hold = None;
    for argument in arguments {
        let (name, value) = argument.split_once('=').expect("options are name=value");
        let number = || value.parse::<f32>().expect("a number");
        match name {
            "key" => key = number() as u8,
            "gender" => patch.character.gender = number(),
            "depth" => patch.character.depth = number(),
            "age" => patch.character.age = number(),
            "amount" => patch.character.mood_amount = number(),
            "mood" => {
                patch.character.mood = *Mood::ALL
                    .iter()
                    .find(|mood| format!("{mood:?}").eq_ignore_ascii_case(value))
                    .expect("a mood")
            }
            "pitch" => patch.source.pitch = number(),
            "tension" => patch.source.tension = number(),
            "breath" => patch.source.breath = number(),
            "rough" => patch.source.roughness = number(),
            "creak" => patch.source.creak = number(),
            "nasal" => patch.source.nasal = number(),
            "speed" => patch.speech.speed = number(),
            "expression" => patch.speech.expression = number(),
            "inflection" => patch.speech.inflection = number(),
            "clarity" => patch.speech.clarity = number(),
            "vary" => patch.speech.variation = number(),
            "level" => patch.output.level = number(),
            "tune" => patch.pitch.in_tune = number() > 0.0,
            "vibrato" => patch.pitch.vibrato_cents = number(),
            "hold" => {
                patch.speech.hold = true;
                hold = Some(number());
            }
            other => panic!("unknown option {other}"),
        }
    }

    let mut synth = Synth::new(SAMPLE_RATE as f32);
    synth.set_patch(&patch);
    synth.set_custom_word(&Utterance::parse(&text));
    synth.note_on(key, 0.8);
    let mut samples = Vec::new();
    let block = |synth: &mut Synth, samples: &mut Vec<f32>| {
        let (mut left, mut right) = ([0.0f32; 256], [0.0f32; 256]);
        synth.render(&mut left, &mut right);
        samples.extend_from_slice(&left);
    };
    if let Some(seconds) = hold {
        while samples.len() < (seconds * SAMPLE_RATE as f32) as usize {
            block(&mut synth, &mut samples);
        }
        synth.note_off(key);
    }
    while !synth.is_idle() && samples.len() < 20 * SAMPLE_RATE as usize {
        block(&mut synth, &mut samples);
    }
    // A little silence around it.
    let pad = vec![0.0; SAMPLE_RATE as usize / 20];
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("the output file");
    for sample in pad.iter().chain(&samples).chain(&pad) {
        writer
            .write_sample((sample.clamp(-1.0, 1.0) * 32767.0) as i16)
            .expect("writing");
    }
    writer.finalize().expect("writing");
    let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    println!(
        "{path}: {:.0} ms, peak {:.2}",
        samples.len() as f32 * 1000.0 / SAMPLE_RATE as f32,
        peak
    );
}
