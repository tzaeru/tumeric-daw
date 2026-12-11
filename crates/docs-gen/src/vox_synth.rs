//! Tumeric Vox: the glottal pulse at three tensions, the vowel table, words laid out in time as
//! the performer plays them, the melody of each ending and each mood, what the character
//! sliders do to pitch and mouth size, and a measured vowel spectrum. Everything comes from
//! `vox_core`: its pulse, its score and performer, and sounds rendered through its `Synth`.

use std::io;

use analysis::{key_hz, peak, spectrum, to_db};
use vox_core::glottis::LfPulse;
use vox_core::performer::{self, Performer};
use vox_core::phone::Phone;
use vox_core::score::Score;
use vox_core::{CONTROL, Mood, Patch, SPEAKING_PITCH, Synth, Timbre, Utterance, Word};
use vox_synth::{VoxParams, editor, presets};

use crate::chart::{Anchor, Axis, Frame, Key, RAMP, Svg, db_ticks};
use crate::instrument::{self, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, window, windowed_pitch};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("vox-pulse.svg", pulse())?;
    out.svg("vox-vowels.svg", vowels())?;
    out.svg("vox-word-moi.svg", word("moi!", 0.6)?)?;
    out.svg("vox-word-hups.svg", word("hups!", 0.6)?)?;
    out.svg("vox-endings.svg", endings())?;
    out.svg("vox-moods.svg", moods())?;
    out.svg("vox-character.svg", character())?;
    out.svg("vox-spectrum.svg", vowel_spectrum())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        // Presets hold no word: the screenshot picks one.
        let mut patch = presets::patch(preset);
        patch.speech.word = SCREENSHOT_WORD;
        VoxParams::with_defaults(&patch)
    })?;
    out.screenshot("vox-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// The voice to start from, saying a word with a nasal, a glide between vowels, a closure and
/// a second syllable, so that the preview shows the most.
const SCREENSHOT_PRESET: &str = "Villager";
const SCREENSHOT_WORD: Word = Word::Moikka;

/// The key every chart plays: middle C, the voice's own speaking pitch.
const MIDDLE_C: u8 = 60;

/// The init voice saying the custom text, the same on every note.
fn steady() -> Patch {
    let mut patch = Patch::default();
    patch.speech.word = Word::Custom;
    patch.speech.variation = 0.0;
    patch
}

fn timbre_of(patch: &Patch) -> Timbre {
    patch.sanitized().timbre()
}

/// Says `text` on `key` at velocity 0.8, the key held throughout, and returns `seconds` of it.
fn say(text: &str, patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    synth.set_custom_word(&Utterance::parse(text));
    let notes = [(key, 0.8, 0.0, seconds)];
    mix(instrument::play(&mut synth, &notes, seconds, Some(64)), 0.5)
}

/// What the performer plays for `text` with `timbre`: a frame every control period for
/// `seconds`, each with its time in seconds, as a voice reads them.
fn perform(text: &str, timbre: &Timbre, seconds: f32) -> Vec<(f32, performer::Frame)> {
    let mut performer = Performer::new();
    performer.start(Score::compile(&Utterance::parse(text), timbre), false);
    let step = CONTROL as f32 / SR;
    (0..(seconds / step) as usize)
        .map(|i| ((i + 1) as f32 * step, performer.advance(1000.0 * step)))
        .collect()
}

/// The voice drive above which a frame counts as voiced.
const VOICED: f32 = 0.05;

/// The melody where the voice sounds, as runs of (seconds, value) for drawing; `value` maps a
/// frame's pitch in semitones around the speaking pitch.
fn melody_runs(
    frames: &[(f32, performer::Frame)],
    value: impl Fn(f32) -> f32,
) -> Vec<Vec<(f32, f32)>> {
    let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut voiced_before = false;
    for (t, frame) in frames {
        let voiced = frame.drive.voice > VOICED;
        if voiced {
            if !voiced_before {
                runs.push(Vec::new());
            }
            if let Some(run) = runs.last_mut() {
                run.push((*t, value(frame.pitch)));
            }
        }
        voiced_before = voiced;
    }
    runs
}

/// The pitch measured from the sound every 20 ms where the performer is voicing strongly.
fn measured_pitch(
    signal: &[f32],
    frames: &[(f32, performer::Frame)],
    value: impl Fn(f32) -> f32,
) -> Vec<(f32, f32)> {
    let step = CONTROL as f32 / SR;
    windowed_pitch(signal, 0.0, 0.04, 70.0, 600.0)
        .into_iter()
        .step_by(4)
        .filter(|&(t, _)| {
            let index = ((t / step) as usize).min(frames.len() - 1);
            frames[index].1.drive.voice > 0.3
        })
        .map(|(t, hz)| (t, value(hz)))
        .collect()
}

/// Semitones of `hz` above the neutral speaking pitch at middle C.
fn semitones_re_speaking(hz: f32) -> f32 {
    12.0 * (hz / key_hz(MIDDLE_C as f32 + SPEAKING_PITCH)).log2()
}

/// Two periods of the LF pulse at three tensions, and its harmonics.
fn pulse() -> Svg {
    let mut svg = Svg::new(
        720.0,
        280.0,
        "The glottal pulse over two periods and its harmonics, for a pressed, the default and a lax voice",
    );
    let tension = |t: f32| 2.7 * (0.3f32 / 2.7).powf(t);
    let cases = [
        ("pressed: Tension 1, Rd 0.3", tension(1.0), RAMP[3]),
        ("default: Tension 0.55, Rd 0.81", tension(0.55), RAMP[1]),
        ("lax: Tension 0, Rd 2.7", tension(0.0), RAMP[0]),
    ];
    let legend: Vec<(&str, &str)> = cases.iter().map(|c| (c.2, c.0)).collect();
    svg.legend(56.0, 22.0, &legend);

    let frame = Frame::new(56.0, 64.0, 290.0, 150.0);
    let x = Axis::linear(0.0, 2.0)
        .ticks([
            (0.0, "0"),
            (0.5, "0.5"),
            (1.0, "1"),
            (1.5, "1.5"),
            (2.0, "2"),
        ])
        .title("periods");
    let y = Axis::linear(-1.1, 0.9)
        .ticks([(-1.0, "−1"), (-0.5, "−0.5"), (0.0, "0"), (0.5, "+0.5")])
        .title("the pulse: how fast the air flow changes");
    let mut plot = svg.plot(frame, x, y);
    for &(_, rd, class) in &cases {
        let pulse = LfPulse::new(rd);
        let points = (0..=4000).map(|i| {
            let t = i as f32 / 2000.0;
            (t, pulse.at(t.fract()))
        });
        plot.line(points, class);
    }

    let frame = Frame::new(414.0, 64.0, 290.0, 150.0);
    let x = Axis::linear(0.5, 40.5)
        .ticks([
            (1.0, "1"),
            (10.0, "10"),
            (20.0, "20"),
            (30.0, "30"),
            (40.0, "40"),
        ])
        .title("harmonic");
    let y = Axis::linear(-80.0, 10.0)
        .ticks(db_ticks(&[-80.0, -60.0, -40.0, -20.0, 0.0]))
        .title("dB re the fundamental");
    let mut plot = svg.plot(frame, x, y);
    for &(_, rd, class) in &cases {
        plot.line(pulse_harmonics(&LfPulse::new(rd), 40), class);
    }
    svg
}

/// The levels of harmonics 1..=`count` of one period of `pulse`, in dB re the fundamental.
fn pulse_harmonics(pulse: &LfPulse, count: usize) -> Vec<(f32, f32)> {
    const STEPS: usize = 8192;
    let samples: Vec<f64> = (0..STEPS)
        .map(|i| pulse.at(i as f32 / STEPS as f32) as f64)
        .collect();
    let amplitude = |harmonic: usize| {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, value) in samples.iter().enumerate() {
            let angle = std::f64::consts::TAU * (harmonic * i) as f64 / STEPS as f64;
            re += value * angle.cos();
            im += value * angle.sin();
        }
        (re * re + im * im).sqrt()
    };
    let fundamental = amplitude(1);
    (1..=count)
        .map(|n| {
            (
                n as f32,
                to_db((amplitude(n) / fundamental) as f32).max(-90.0),
            )
        })
        .collect()
}

const VOWELS: [(Phone, &str); 9] = [
    (Phone::A, "a"),
    (Phone::E, "e"),
    (Phone::I, "i"),
    (Phone::O, "o"),
    (Phone::U, "u"),
    (Phone::Y, "y"),
    (Phone::Ae, "ä"),
    (Phone::Oe, "ö"),
    (Phone::Schwa, "@"),
];

/// The vowel table on an F1/F2 chart, and where a woman's and a child's mouth move it.
fn vowels() -> Svg {
    let mut svg = Svg::new(
        720.0,
        410.0,
        "The vowels' first two formants for the table's adult man, a woman and a child",
    );
    let size = |change: fn(&mut Patch)| {
        let mut patch = steady();
        change(&mut patch);
        timbre_of(&patch).size
    };
    let woman = size(|p| p.character.gender = 1.0);
    let child = size(|p| p.character.age = -1.0);
    let (woman_label, child_label) = (
        format!("a woman, Gender +1: ×{woman:.2}"),
        format!("a child, Age −1: ×{child:.2}"),
    );
    svg.legend_keys(
        70.0,
        22.0,
        &[
            (Key::Dot("output"), "the table: an adult man"),
            (Key::Ring(RAMP[1]), &woman_label),
            (Key::Ring(RAMP[3]), &child_label),
        ],
    );
    let frame = Frame::new(70.0, 58.0, 620.0, 300.0);
    let x = Axis::log(3600.0, 560.0)
        .ticks([
            (3000.0, "3000"),
            (2000.0, "2000"),
            (1500.0, "1500"),
            (1000.0, "1000"),
            (700.0, "700"),
        ])
        .title("F2 (Hz, log scale): front vowels on the left, back vowels on the right");
    let y = Axis::log(1050.0, 230.0)
        .ticks([
            (250.0, "250"),
            (300.0, "300"),
            (400.0, "400"),
            (500.0, "500"),
            (700.0, "700"),
            (1000.0, "1000"),
        ])
        .title("F1 (Hz): open vowels lower");
    let mut plot = svg.plot(frame, x, y);
    for (phone, _) in VOWELS {
        let formants = phone.spec().shape.formants;
        let at = |scale: f32| (formants[1] * scale, formants[0] * scale);
        plot.line([at(1.0), at(child)], "ref thin");
        plot.rings(&[at(woman)], RAMP[1], 3.5);
        plot.rings(&[at(child)], RAMP[3], 3.5);
    }
    for (phone, letter) in VOWELS {
        let formants = phone.spec().shape.formants;
        let at = (formants[1], formants[0]);
        plot.dots([at], "output", 4.0);
        plot.label(at, (8.0, -6.0), letter, "title", Anchor::Start);
    }
    svg
}

/// One word laid out in time: its sounds, the waveform, the formant tracks, the melody (and
/// the pitch measured from the sound), and the levels that drive the tract.
fn word(text: &str, seconds: f32) -> io::Result<Svg> {
    let patch = steady();
    let timbre = timbre_of(&patch);
    let utterance = Utterance::parse(text);
    let starts = Score::sound_starts(&utterance, &timbre);
    let frames = perform(text, &timbre, seconds);
    let signal = say(text, &patch, MIDDLE_C, seconds);
    let segments = utterance.segments();
    if segments.is_empty() {
        return Err(io::Error::other(format!("{text:?} says nothing")));
    }

    let mut svg = Svg::new(
        720.0,
        610.0,
        &format!(
            "The word {text} as the performer plays it: waveform, formants, melody and levels"
        ),
    );
    let x_axis = |title: &str| {
        let ticks = (0..=(seconds * 10.0).round() as usize).map(|i| {
            let t = i as f32 * 0.1;
            (t, format!("{t:.1}"))
        });
        Axis::linear(0.0, seconds).ticks(ticks).title(title)
    };
    let boundaries: Vec<f32> = starts[..=segments.len()]
        .iter()
        .map(|ms| ms / 1000.0)
        .collect();

    // The waveform, with the sounds named above it.
    let frame = Frame::new(56.0, 46.0, 648.0, 64.0);
    let mut plot = svg.plot(
        frame,
        x_axis(""),
        Axis::linear(-1.05, 1.05).ticks([(0.0, "")]),
    );
    let top = peak(&signal).max(1e-6);
    let envelope: Vec<(f32, f32)> = signal
        .chunks(48)
        .enumerate()
        .flat_map(|(i, chunk)| {
            let t = i as f32 * 0.001;
            let high = chunk.iter().copied().fold(f32::MIN, f32::max) / top;
            let low = chunk.iter().copied().fold(f32::MAX, f32::min) / top;
            [(t, high), (t + 0.0005, low)]
        })
        .collect();
    plot.line(envelope, "output");
    for (index, segment) in segments.iter().enumerate() {
        let (start, end) = (boundaries[index], boundaries[index + 1]);
        plot.vline(start, "axis");
        let name = sound_name(segment.phone);
        plot.label(
            ((start + end) / 2.0, 1.05),
            (0.0, -8.0),
            name,
            "title",
            Anchor::Middle,
        );
    }
    plot.vline(boundaries[segments.len()], "axis");

    // The formants, in the neutral voice's mouth.
    let frame = Frame::new(56.0, 154.0, 648.0, 150.0);
    let y = Axis::linear(0.0, 5000.0)
        .ticks([
            (0.0, "0"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (3000.0, "3k"),
            (4000.0, "4k"),
            (5000.0, "5k"),
        ])
        .title("formants F1–F5 (Hz), in the neutral mouth (×1.08)");
    let mut plot = svg.plot(frame, x_axis(""), y);
    for start in &boundaries {
        plot.vline(*start, "axis");
    }
    for formant in 0..5 {
        let track = frames
            .iter()
            .map(|(t, frame)| (*t, frame.shape.formants[formant] * timbre.size));
        plot.line(track, "output");
        if let Some((_, last)) = frames.last() {
            let at = (seconds, last.shape.formants[formant] * timbre.size);
            plot.label(
                at,
                (-4.0, -5.0),
                &format!("F{}", formant + 1),
                "small",
                Anchor::End,
            );
        }
    }

    // The melody, and the pitch measured from the sound.
    let frame = Frame::new(56.0, 344.0, 648.0, 96.0);
    let y = Axis::log(110.0, 240.0)
        .ticks([
            (120.0, "120"),
            (150.0, "150"),
            (180.0, "180"),
            (220.0, "220"),
        ])
        .title("pitch (Hz)");
    let mut plot = svg.plot(frame, x_axis(""), y);
    for start in &boundaries {
        plot.vline(*start, "axis");
    }
    let hz = |semitones: f32| key_hz(MIDDLE_C as f32 + timbre.pitch + semitones);
    for run in melody_runs(&frames, hz) {
        plot.line(run, "output");
    }
    // Rings are not clipped to the frame: leave out what the estimator puts off the chart.
    let measured: Vec<(f32, f32)> = measured_pitch(&signal, &frames, |hz| hz)
        .into_iter()
        .filter(|&(_, hz)| (110.0..240.0).contains(&hz))
        .collect();
    plot.rings(&measured, "input", 2.5);
    svg.legend_keys(
        330.0,
        frame.y - 8.0,
        &[
            (Key::Line("output"), "the performer's melody"),
            (Key::Ring("input"), "measured from the sound"),
        ],
    );

    // What drives the tract.
    let frame = Frame::new(56.0, 480.0, 648.0, 84.0);
    let y = Axis::linear(0.0, 1.3)
        .ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1")])
        .title("levels");
    let title = format!("seconds; {text} on middle C, the init voice");
    let mut plot = svg.plot(frame, x_axis(&title), y);
    for start in &boundaries {
        plot.vline(*start, "axis");
    }
    let series: [(&str, Level); 4] = [
        (RAMP[3], |f| f.shape.nasal),
        (RAMP[0], |f| f.drive.breath),
        ("input", |f| f.drive.hiss),
        ("output", |f| f.drive.voice),
    ];
    for (class, value) in series {
        plot.line(frames.iter().map(|(t, f)| (*t, value(f))), class);
    }
    svg.legend(
        200.0,
        frame.y - 8.0,
        &[
            ("output", "voice"),
            (RAMP[0], "breath"),
            ("input", "hiss"),
            (RAMP[3], "nose"),
        ],
    );
    Ok(svg)
}

/// One of the levels a frame gives.
type Level = fn(&performer::Frame) -> f32;

/// How a sound is written.
fn sound_name(phone: Phone) -> &'static str {
    use Phone::*;
    match phone {
        A => "a",
        E => "e",
        I => "i",
        O => "o",
        U => "u",
        Y => "y",
        Ae => "ä",
        Oe => "ö",
        Schwa => "@",
        J => "j",
        W => "w",
        V => "v",
        L => "l",
        R => "r",
        M => "m",
        N => "n",
        Ng => "ng",
        H => "h",
        S => "s",
        Sh => "sh",
        F => "f",
        Z => "z",
        P => "p",
        T => "t",
        K => "k",
        B => "b",
        D => "d",
        G => "g",
        Stop => "'",
        Pause => "-",
    }
}

/// The same word with each ending: the performer's melody and the pitch measured from the
/// sound, in semitones from the speaking pitch.
fn endings() -> Svg {
    let mut svg = Svg::new(
        720.0,
        380.0,
        "The melody of jaa with each of the seven endings, planned and measured",
    );
    svg.legend_keys(
        56.0,
        22.0,
        &[
            (Key::Line("output"), "the performer's melody"),
            (Key::Ring("input"), "measured from the sound"),
        ],
    );
    let cases = [
        ("jaa", "a mild fall"),
        ("jaa.", "falls"),
        ("jaa?", "rises"),
        ("jaa!", "emphatic"),
        ("jaa,", "left hanging"),
        ("jaa~", "lilts"),
        ("jaa…", "trails off"),
    ];
    let patch = steady();
    let timbre = timbre_of(&patch);
    const SECONDS: f32 = 1.0;
    for (index, (text, title)) in cases.into_iter().enumerate() {
        let (column, row) = (index % 4, index / 4);
        let frame = Frame::new(
            56.0 + column as f32 * 166.0,
            62.0 + row as f32 * 158.0,
            146.0,
            100.0,
        );
        let label = |value: &'static str| if column == 0 { value } else { "" };
        let y = Axis::linear(-8.0, 8.0).ticks([
            (-6.0, label("−6")),
            (-3.0, label("−3")),
            (0.0, label("0")),
            (3.0, label("+3")),
            (6.0, label("+6")),
        ]);
        let x = Axis::linear(0.0, SECONDS).ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1 s")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(&format!("{text} → {title}"));
        plot.hline(0.0, "axis");
        let frames = perform(text, &timbre, SECONDS);
        let signal = say(text, &patch, MIDDLE_C, SECONDS);
        for run in melody_runs(&frames, |semitones| semitones) {
            plot.line(run, "output");
        }
        let measured: Vec<(f32, f32)> = measured_pitch(&signal, &frames, semitones_re_speaking)
            .into_iter()
            .filter(|&(_, semitones)| semitones.abs() < 8.0)
            .collect();
        plot.rings(&measured, "input", 2.2);
    }
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 158.0 + 50.0,
        "semitones from the speaking",
        "muted small",
        Anchor::Start,
    );
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 158.0 + 66.0,
        "pitch (156 Hz at middle C),",
        "muted small",
        Anchor::Start,
    );
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 158.0 + 82.0,
        "the init voice",
        "muted small",
        Anchor::Start,
    );
    svg
}

/// The melody of one word in each mood, against the neutral one.
fn moods() -> Svg {
    let mut svg = Svg::new(
        720.0,
        470.0,
        "The pitch and length of hei in each of the eleven moods, against the neutral voice",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("output", "the mood, Amount 1"),
            ("input", "Neutral"),
            ("ref", "the speaking pitch, 156 Hz"),
        ],
    );
    const SECONDS: f32 = 1.0;
    let melody = |mood: Mood| {
        let mut patch = steady();
        patch.character.mood = mood;
        let timbre = timbre_of(&patch);
        let frames = perform("hei", &timbre, SECONDS);
        melody_runs(&frames, |semitones| {
            key_hz(MIDDLE_C as f32 + timbre.pitch + semitones)
        })
    };
    let neutral = melody(Mood::Neutral);
    for (index, mood) in Mood::ALL.into_iter().enumerate() {
        let (column, row) = (index % 4, index / 4);
        let frame = Frame::new(
            56.0 + column as f32 * 166.0,
            62.0 + row as f32 * 136.0,
            146.0,
            86.0,
        );
        let label = |value: &'static str| if column == 0 { value } else { "" };
        let y = Axis::log(100.0, 340.0).ticks([
            (120.0, label("120")),
            (200.0, label("200")),
            (300.0, label("300")),
        ]);
        let x = Axis::linear(0.0, SECONDS).ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1 s")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(&format!("{mood:?}"));
        plot.hline(key_hz(MIDDLE_C as f32 + SPEAKING_PITCH), "ref");
        if mood != Mood::Neutral {
            for run in &neutral {
                plot.line(run.iter().copied(), "input thin");
            }
        }
        for run in melody(mood) {
            plot.line(run, "output");
        }
    }
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 2.0 * 136.0 + 30.0,
        "pitch (Hz) of hei on",
        "muted small",
        Anchor::Start,
    );
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 2.0 * 136.0 + 46.0,
        "middle C where it is voiced,",
        "muted small",
        Anchor::Start,
    );
    svg.text(
        56.0 + 3.0 * 166.0,
        62.0 + 2.0 * 136.0 + 62.0,
        "without flutter or tremor",
        "muted small",
        Anchor::Start,
    );
    svg
}

/// Speaking pitch and formant scale against the Gender, Depth and Age sliders.
fn character() -> Svg {
    let mut svg = Svg::new(
        720.0,
        440.0,
        "Speaking pitch and formant scale against the Gender, Depth and Age sliders",
    );
    type Slider = fn(&mut Patch, f32);
    let gender: Slider = |p, v| p.character.gender = v;
    let depth: Slider = |p, v| p.character.depth = v;
    let age: Slider = |p, v| p.character.age = v;
    // Each column sweeps one slider, with a line for each setting of another.
    let columns: [(&str, Slider, Option<Slider>); 3] = [
        ("Gender, a line per Age", gender, Some(age)),
        ("Depth", depth, None),
        ("Age, a line per Gender", age, Some(gender)),
    ];
    svg.text(56.0, 22.0, "the other slider at", "", Anchor::Start);
    svg.legend(
        190.0,
        22.0,
        &[(RAMP[0], "−1"), (RAMP[1], "0"), (RAMP[3], "+1")],
    );
    svg.text(
        56.0,
        54.0,
        "speaking pitch at middle C (Hz, log scale)",
        "muted small",
        Anchor::Start,
    );
    svg.text(
        56.0,
        252.0,
        "formant scale: 1 is the table's adult man, above 1 a smaller mouth",
        "muted small",
        Anchor::Start,
    );
    let pitch: fn(&Timbre) -> f32 = |t| key_hz(MIDDLE_C as f32 + t.pitch);
    let size: fn(&Timbre) -> f32 = |t| t.size;
    for (index, (name, sweep, other)) in columns.into_iter().enumerate() {
        let left = 56.0 + index as f32 * 230.0;
        let lines: Vec<(f32, &str)> = match other {
            Some(_) => vec![(-1.0, RAMP[0]), (0.0, RAMP[1]), (1.0, RAMP[3])],
            None => vec![(0.0, "output")],
        };
        let curve = |setting: f32, value: fn(&Timbre) -> f32| {
            (0..=40)
                .map(|i| {
                    let v = -1.0 + i as f32 / 20.0;
                    let mut patch = steady();
                    sweep(&mut patch, v);
                    if let Some(other) = other {
                        other(&mut patch, setting);
                    }
                    (v, value(&timbre_of(&patch)))
                })
                .collect::<Vec<(f32, f32)>>()
        };
        let x = |title: &str| {
            Axis::linear(-1.0, 1.0)
                .ticks([(-1.0, "−1"), (-0.5, ""), (0.0, "0"), (0.5, ""), (1.0, "+1")])
                .title(title)
        };

        let frame = Frame::new(left, 66.0, 190.0, 140.0);
        let y = Axis::log(80.0, 340.0).ticks([
            (100.0, "100"),
            (150.0, "150"),
            (200.0, "200"),
            (300.0, "300"),
        ]);
        let mut plot = svg.plot(frame, x(""), y);
        for &(setting, class) in &lines {
            plot.line(curve(setting, pitch), class);
        }

        let frame = Frame::new(left, 264.0, 190.0, 120.0);
        let y = Axis::linear(0.8, 1.5).ticks([
            (0.9, "0.9"),
            (1.0, "1.0"),
            (1.1, "1.1"),
            (1.2, "1.2"),
            (1.3, "1.3"),
            (1.4, "1.4"),
        ]);
        let mut plot = svg.plot(frame, x(name), y);
        plot.hline(1.0, "ref");
        for &(setting, class) in &lines {
            plot.line(curve(setting, size), class);
        }
    }
    svg
}

/// A held a, voiced and whispered, with the formants the table and the tract put there.
fn vowel_spectrum() -> Svg {
    let mut svg = Svg::new(
        720.0,
        300.0,
        "Measured spectrum of a held a, voiced and whispered, with its formants marked",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("output", "voiced, 118 Hz"),
            ("input", "whispered (Breath 1)"),
            ("ref", "formants"),
        ],
    );
    // The table's own mouth (Gender −1), a steady pitch and a clean source.
    let mut patch = steady();
    patch.character.gender = -1.0;
    patch.source.breath = 0.0;
    patch.source.roughness = 0.0;
    patch.speech.expression = 0.0;
    patch.speech.clarity = 1.0;
    patch.speech.hold = true;
    let voiced = say("a", &patch, MIDDLE_C, 1.0);
    patch.source.breath = 1.0;
    let whispered = say("a", &patch, MIDDLE_C, 1.6);

    const TOP_HZ: f32 = 8000.0;
    let frame = Frame::new(56.0, 64.0, 648.0, 170.0);
    let x = Axis::linear(0.0, TOP_HZ)
        .ticks((0..=8).map(|i| {
            let hz = i as f32 * 1000.0;
            (
                hz,
                if i == 0 {
                    "0".to_owned()
                } else {
                    format!("{i}k")
                },
            )
        }))
        .title("frequency (Hz)");
    let y = Axis::linear(-90.0, 0.0)
        .ticks(db_ticks(&[-80.0, -60.0, -40.0, -20.0, 0.0]))
        .title("dB re the strongest");
    let mut plot = svg.plot(frame, x, y);
    let formants = Phone::A.spec().shape.formants;
    for (index, hz) in formants.iter().enumerate() {
        plot.vline(*hz, "ref");
        plot.label(
            (*hz, 0.0),
            (3.0, 12.0),
            &format!("F{}", index + 1),
            "small",
            Anchor::Start,
        );
    }
    for hz in [5300.0, 6400.0, 7500.0] {
        plot.vline(hz, "ref");
    }
    plot.label((6400.0, 0.0), (0.0, 12.0), "fixed", "small", Anchor::Middle);

    let whisper = averaged_spectrum(window(&whispered, 0.3, 1.2), TOP_HZ);
    plot.line(whisper, "input");
    let steady_part = window(&voiced, 0.3, 0.6);
    let spectrum = spectrum(steady_part, SR);
    let last = spectrum.bin_of(TOP_HZ);
    let top = spectrum.magnitudes[1..=last]
        .iter()
        .copied()
        .fold(1e-12, f32::max);
    let points = (1..=last).map(|bin| {
        let level = to_db(spectrum.magnitudes[bin] / top).max(-90.0);
        (bin as f32 * spectrum.bin_hz, level)
    });
    plot.line(points, "output thin");
    svg
}

/// The power spectrum averaged over Hann windows of 2048 samples, half overlapping, up to
/// `top_hz`, in dB re its strongest point: the smooth envelope of a noise.
fn averaged_spectrum(signal: &[f32], top_hz: f32) -> Vec<(f32, f32)> {
    const SIZE: usize = 2048;
    let mut power = vec![0.0f32; SIZE / 2 + 1];
    let mut bin_hz = 0.0;
    for start in (0..signal.len().saturating_sub(SIZE)).step_by(SIZE / 2) {
        let part = spectrum(&signal[start..start + SIZE], SR);
        bin_hz = part.bin_hz;
        for (sum, magnitude) in power.iter_mut().zip(&part.magnitudes) {
            *sum += magnitude * magnitude;
        }
    }
    let last = ((top_hz / bin_hz.max(1.0)) as usize).min(power.len() - 1);
    let top = power[1..=last].iter().copied().fold(1e-20, f32::max);
    (1..=last)
        .map(|bin| {
            let level = 10.0 * (power[bin] / top).max(1e-12).log10();
            (bin as f32 * bin_hz, level)
        })
        .collect()
}
