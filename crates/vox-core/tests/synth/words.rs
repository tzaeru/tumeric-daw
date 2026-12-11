//! Every built-in word, said by very different voices: it sounds, stays in range and ends.

use analysis::{all_finite, peak};
use vox_core::{Mood, Patch, Synth, Word};

use crate::common::*;

#[test]
fn every_word_sounds_with_headroom_and_ends_in_silence() {
    let voice = |gender: f32, depth: f32, age: f32, mood: Mood| {
        let mut patch = Patch::default();
        patch.character.gender = gender;
        patch.character.depth = depth;
        patch.character.age = age;
        patch.character.mood = mood;
        patch
    };
    let voices = [
        ("neutral", Patch::default()),
        ("excited child", voice(0.5, -1.0, -1.0, Mood::Excited)),
        ("sleepy old giant", voice(-1.0, 1.0, 1.0, Mood::Sleepy)),
        ("angry woman", voice(1.0, 0.0, 0.0, Mood::Angry)),
    ];
    let mut problems = Vec::new();
    for (name, patch) in voices {
        for &word in Word::BUILT_IN {
            let mut patch = patch;
            patch.speech.word = word;
            let mut synth = Synth::new(SR);
            synth.set_patch(&patch);
            synth.note_on(60, 1.0);
            let said = render_until_idle(&mut synth);
            let label = format!("{} by {name}", word.name());
            let length = sounding_seconds(&said);
            let loudest = peak(&said);
            let silence = render(&mut synth, 0.05);
            let checks = [
                (synth.is_idle(), "ends"),
                (all_finite(&said), "is finite"),
                ((0.08..3.5).contains(&length), "has a sensible length"),
                ((0.03..0.85).contains(&loudest), "has a sensible peak"),
                (silence.iter().all(|&s| s == 0.0), "leaves exact silence"),
            ];
            for (_, check) in checks.iter().filter(|(passed, _)| !passed) {
                problems.push(format!("{label} {check}: {length:.2} s, peak {loudest:.2}"));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
