//! Tumeric Voice: a sung vowel's harmonics before and after Pitch and Formant, the tuner pulling
//! a voice toward the sidechain's note over its attack, smooth and release, and the editor with
//! its live view of a short melody tuned to chords. Part of the effects component.

use std::f32::consts::TAU;
use std::io;

use analysis::{estimate_pitch, to_db};
use fx_core::effect::{StereoEffect, Transport};
use fx_core::svf::{Svf, SvfCoefficients};
use fx_core::voice::{TuneTo, Voice, VoiceSettings, hz_key, key_hz};
use fx_plugins::framework::live::{Clock, History};
use fx_plugins::framework::{Effect, editor};
use fx_plugins::voice::VoiceEffect;

use crate::chart::{Anchor, Axis, Frame, Svg, db_ticks, seconds_ticks};
use crate::output::Output;
use crate::signals::{SR, magnitude_at};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("fx-voice-shift.svg", shift_chart())?;
    out.svg("fx-voice-tuning.svg", tuning_chart())?;
    editor_with_melody(out)
}

/// The resonances of a rough "ah" and their weights.
const AH: [(f32, f32); 3] = [(700.0, 1.0), (1_200.0, 0.6), (2_600.0, 0.35)];

/// A sung "ah": one pulse per cycle ringing through the [`AH`] resonances, at the key number
/// `key_at` gives for each moment in seconds, or silence where it gives none.
fn sung(seconds: f32, key_at: impl Fn(f32) -> Option<f32>) -> Vec<f32> {
    let frames = (seconds * SR) as usize;
    let mut pulses = vec![0.0f32; frames];
    let mut phase = 0.0;
    for i in 1..frames {
        let Some(key) = key_at(i as f32 / SR) else {
            continue;
        };
        let step = key_hz(key) / SR;
        phase += step;
        if phase >= 1.0 {
            phase -= 1.0;
            let ago = phase / step;
            pulses[i - 1] += ago;
            pulses[i] += 1.0 - ago;
        }
    }
    let mut voice = vec![0.0f32; frames];
    for (hz, weight) in AH {
        let coefficients = SvfCoefficients::new(hz, hz / 250.0, SR);
        let mut filter = Svf::default();
        for (out, &pulse) in voice.iter_mut().zip(&pulses) {
            *out += weight * coefficients.k * filter.process(pulse, &coefficients).band;
        }
    }
    let loudest = voice.iter().fold(1e-9f32, |peak, x| peak.max(x.abs()));
    voice.iter().map(|x| 0.5 * x / loudest).collect()
}

/// A sawtooth chord of `keys` for the sidechain, `seconds` long.
fn chord(keys: &[f32], seconds: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            keys.iter()
                .map(|&key| {
                    let hz = key_hz(key);
                    (1..=(5_000.0 / hz) as usize)
                        .map(|h| (TAU * hz * h as f32 * t).sin() / h as f32)
                        .sum::<f32>()
                })
                .sum::<f32>()
                * 0.15
        })
        .collect()
}

/// `voice` through Tumeric Voice with the sidechain `key`, in the stretches the plugin's live
/// view reads between; `read` gets the effect at each reading. Returns the left output.
fn run(
    settings: &VoiceSettings,
    voice: &[f32],
    key: &[f32],
    mut read: impl FnMut(&mut Voice),
) -> Vec<f32> {
    let mut effect = Voice::new(SR);
    effect.set(settings);
    let mut clock = Clock::new(SR);
    let (mut left, mut right) = (voice.to_vec(), voice.to_vec());
    let mut start = 0;
    while start < voice.len() {
        let end = start + clock.frames_before_reading(voice.len() - start);
        let part = key.get(start..end.min(key.len())).unwrap_or_default();
        effect.process_keyed(
            &mut left[start..end],
            &mut right[start..end],
            part,
            part,
            &Transport::default(),
        );
        if clock.advance(end - start) {
            read(&mut effect);
        }
        start = end;
    }
    left
}

fn untuned() -> VoiceSettings {
    VoiceSettings {
        amount: 0.0,
        ..VoiceSettings::default()
    }
}

/// The levels of the harmonics of `key` up to `top_hz` in the last half second of `signal`, as
/// (Hz, dB re `reference`).
fn harmonics(signal: &[f32], key: f32, top_hz: f32, reference: f32) -> Vec<(f32, f32)> {
    let steady = &signal[signal.len() - SR as usize / 2..];
    let f0 = key_hz(key);
    (1..=(top_hz / f0) as usize)
        .map(|n| {
            let hz = n as f32 * f0;
            let level = magnitude_at(steady, hz as f64) as f32;
            (hz, to_db(level / reference).max(-60.0))
        })
        .collect()
}

/// A low sung "ah" through Pitch +7 and through Formant +4, harmonic by harmonic.
fn shift_chart() -> Svg {
    const KEY: f32 = 45.0;
    const TOP_HZ: f32 = 4_000.0;
    let mut svg = Svg::new(
        720.0,
        490.0,
        "Measured harmonics of a sung ah at 110 Hz before and after Tumeric Voice: Pitch +7 \
         spreads the harmonics and keeps the vowel's shape, Formant +4 moves the shape and keeps \
         the harmonics",
    );
    let voice = sung(1.5, |_| Some(KEY));
    let plain = run(&untuned(), &voice, &[], |_| ());
    let steady = &plain[plain.len() - SR as usize / 2..];
    let strongest = (1..=(TOP_HZ / key_hz(KEY)) as usize)
        .map(|n| magnitude_at(steady, (n as f32 * key_hz(KEY)) as f64) as f32)
        .fold(1e-9, f32::max);
    let before = harmonics(&plain, KEY, TOP_HZ, strongest);

    let pitched = run(
        &VoiceSettings {
            semitones: 7.0,
            ..untuned()
        },
        &voice,
        &[],
        |_| (),
    );
    let formant = run(
        &VoiceSettings {
            formant: 4.0,
            ..untuned()
        },
        &voice,
        &[],
        |_| (),
    );
    let panels = [
        (
            56.0,
            "Pitch +7: the harmonics spread out, the vowel's shape stays",
            harmonics(&pitched, KEY + 7.0, TOP_HZ, strongest),
            "Pitch +7 (165 Hz)",
        ),
        (
            276.0,
            "Formant +4: the vowel's shape moves up, the harmonics stay",
            harmonics(&formant, KEY, TOP_HZ, strongest),
            "Formant +4",
        ),
    ];
    for (top, title, after, name) in panels {
        svg.legend(
            56.0,
            top - 18.0,
            &[("input", "as sung (110 Hz)"), ("output", name)],
        );
        let frame = Frame::new(56.0, top + 14.0, 648.0, 140.0);
        let x = Axis::linear(0.0, TOP_HZ).ticks((0..=4).map(|k| {
            let label = if k == 0 {
                "0".to_owned()
            } else {
                format!("{k}k")
            };
            (k as f32 * 1_000.0, label)
        }));
        let x = if top > 100.0 {
            x.title("frequency (Hz)")
        } else {
            x
        };
        let y = Axis::linear(-60.0, 6.0)
            .ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]))
            .title("dB");
        let mut plot = svg.plot(frame, x, y);
        plot.title(title);
        for (index, (hz, _)) in AH.iter().enumerate() {
            plot.vline(*hz, "ref thin");
            plot.label(
                (*hz, 6.0),
                (3.0, 12.0),
                &format!("F{}", index + 1),
                "small muted",
                Anchor::Start,
            );
        }
        plot.line(before.iter().copied(), "input thin");
        plot.dots(before.iter().copied(), "input", 2.5);
        plot.line(after.iter().copied(), "output");
        plot.dots(after.iter().copied(), "output", 3.0);
    }
    svg
}

/// The pitch of `signal` as a key number every 10 ms, in 40 ms windows, from `from` seconds.
fn pitch_track(signal: &[f32], from: f32) -> Vec<(f32, f32)> {
    let (window, hop) = ((0.04 * SR) as usize, (0.01 * SR) as usize);
    (((from * SR) as usize..signal.len() - window).step_by(hop))
        .filter_map(|start| {
            let hz = estimate_pitch(&signal[start..start + window], SR, 150.0, 400.0)?;
            Some(((start + window / 2) as f32 / SR, hz_key(hz)))
        })
        .collect()
}

/// Above, a steady voice 40 cents sharp of G♯3 against a guide playing A from 0.5 s to 2 s,
/// with the defaults at Amount 100 % and with Follow Gently; below, a voice with vibrato tuned
/// with a short and a long Smooth.
fn tuning_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        500.0,
        "Measured pitch of a sung note through Tumeric Voice: pulled toward the sidechain's A over \
         the attack and let go over the release, at two settings; and vibrato kept by a long \
         Smooth and flattened by a short one",
    );
    const SUNG: f32 = 56.4;
    let voice = sung(3.0, |_| Some(SUNG));
    let mut guide = vec![0.0; (0.5 * SR) as usize];
    guide.extend(chord(&[45.0], 1.5));
    let all_the_way = VoiceSettings {
        amount: 1.0,
        ..VoiceSettings::default()
    };
    let gently = VoiceSettings {
        amount: 0.5,
        reach: 1.5,
        attack_ms: 150.0,
        smooth_ms: 250.0,
        release_ms: 400.0,
        ..VoiceSettings::default()
    };
    svg.legend(
        56.0,
        22.0,
        &[
            ("input", "as sung"),
            ("output", "Amount 100%, the rest at defaults"),
            ("r0", "Follow Gently"),
        ],
    );
    let key_ticks = |keys: &[(f32, &str)]| -> Vec<(f32, String)> {
        keys.iter()
            .map(|&(key, name)| (key, name.to_owned()))
            .collect()
    };
    let frame = Frame::new(56.0, 60.0, 648.0, 150.0);
    let y = Axis::linear(55.8, 57.2)
        .ticks(key_ticks(&[(56.0, "G♯3"), (56.4, "+40 ct"), (57.0, "A3")]))
        .title("pitch");
    let mut plot = svg.plot(
        frame,
        Axis::linear(0.0, 3.0).ticks(seconds_ticks(3.0, 0.5)),
        y,
    );
    plot.title("The sidechain plays A from 0.5 s to 2 s");
    plot.bands(&[0.5, 2.0]);
    plot.hline(57.0, "ref thin");
    plot.line([(0.0, SUNG), (3.0, SUNG)], "input");
    plot.line(
        pitch_track(&run(&gently, &voice, &guide, |_| ()), 0.1),
        "r0",
    );
    let tuned = pitch_track(&run(&all_the_way, &voice, &guide, |_| ()), 0.1);
    // The guide lets go a moment after the sidechain stops.
    let let_go = tuned
        .iter()
        .find(|&&(time, key)| time > 2.0 && key < 56.97)
        .map_or(2.0, |&(time, _)| time);
    plot.line(tuned, "output");
    plot.label((0.5, 57.0), (6.0, -8.0), "attack", "small", Anchor::Start);
    plot.label((2.0, 57.0), (-6.0, -8.0), "A stops", "small", Anchor::End);
    plot.label(
        (let_go, 57.0),
        (6.0, -8.0),
        "release",
        "small",
        Anchor::Start,
    );

    // Vibrato of ±0.35 semitones at 5.5 Hz, centred 20 cents flat of A.
    let wobble = |t: f32| 56.8 + 0.35 * (TAU * 5.5 * t).sin();
    let vibrato = sung(2.0, |t| Some(wobble(t)));
    let tight = |smooth_ms: f32| VoiceSettings {
        tune_to: TuneTo::Semitones,
        amount: 1.0,
        attack_ms: 0.0,
        smooth_ms,
        ..VoiceSettings::default()
    };
    svg.legend(
        56.0,
        262.0,
        &[
            ("input", "as sung"),
            ("output", "Smooth 100 ms"),
            ("r0", "Smooth 5 ms"),
        ],
    );
    let frame = Frame::new(56.0, 300.0, 648.0, 150.0);
    let y = Axis::linear(56.3, 57.3)
        .ticks(key_ticks(&[(56.5, "−50 ct"), (57.0, "A3")]))
        .title("pitch");
    let x = Axis::linear(1.0, 2.0)
        .ticks((0..=5).map(|i| {
            let t = 1.0 + 0.2 * i as f32;
            (t, format!("{t:.1}"))
        }))
        .title("time (s)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Vibrato around 20 cents flat, tuned to the nearest semitone, Amount 100%");
    plot.hline(57.0, "ref thin");
    plot.line(pitch_track(&vibrato, 0.9), "input thin");
    for (smooth_ms, class) in [(5.0, "r0"), (100.0, "output")] {
        let tuned = run(&tight(smooth_ms), &vibrato, &[], |_| ());
        plot.line(pitch_track(&tuned, 0.9), class);
    }
    svg
}

/// The editor at its defaults with its live view after a short melody, sung a little off and
/// with vibrato, over A minor and then D major on the sidechain.
fn editor_with_melody(out: &Output) -> io::Result<()> {
    // (start, end, key) in seconds: each note off its chord tone by some cents.
    const MELODY: [(f32, f32, f32); 6] = [
        (0.05, 0.42, 57.3),
        (0.48, 0.85, 60.25),
        (0.91, 1.3, 63.7),
        (1.36, 1.75, 62.35),
        (1.81, 2.2, 66.3),
        (2.26, 2.62, 68.75),
    ];
    let voice = sung(2.7, |t| {
        MELODY
            .iter()
            .find(|&&(start, end, _)| t >= start && t < end)
            .map(|&(start, _, key)| key + 0.2 * (TAU * 5.5 * (t - start)).sin())
    });
    let mut key = chord(&[45.0, 48.0, 52.0], 1.33);
    key.extend(chord(&[50.0, 54.0, 57.0], 2.7 - 1.33));

    let params = <VoiceEffect as Effect>::Params::default();
    let history = History::default();
    run(&VoiceEffect::settings(&params), &voice, &key, |effect| {
        history.push(VoiceEffect::probe(effect));
    });
    out.screenshot(
        "fx-voice-editor.png",
        VoiceEffect::EDITOR_SIZE,
        |ctx, setter| {
            editor::draw::<VoiceEffect>(ctx, &params, setter, &history);
        },
    )
}
