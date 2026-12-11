//! Any patch, any note.

use analysis::{all_finite, peak};
use vox_core::{Mood, Patch, Synth, Utterance, Word};

use crate::common::*;

#[test]
fn wild_patches_and_notes_stay_finite_and_in_range() {
    let mut patch = Patch::default();
    patch.character.gender = f32::NAN;
    patch.character.depth = -40.0;
    patch.character.age = f32::INFINITY;
    patch.character.mood = Mood::Excited;
    patch.character.mood_amount = 99.0;
    patch.source.pitch = 1e9;
    patch.source.tension = f32::NAN;
    patch.source.breath = -3.0;
    patch.source.creak = 7.0;
    patch.source.nasal = f32::NAN;
    patch.speech.speed = 0.0;
    patch.speech.expression = f32::INFINITY;
    patch.speech.inflection = -1e9;
    patch.pitch.vibrato_cents = 1e6;
    patch.output.level = f32::INFINITY;
    patch.output.solo = false;
    patch.speech.word = Word::Custom;
    let mut synth = Synth::new(SR);
    synth.set_patch(&patch);
    synth.set_custom_word(&Utterance::parse(&"krsptk mm".repeat(20)));
    synth.pitch_bend(f32::NAN);
    for key in [0, 60, 127, 200] {
        synth.note_on(key, f32::INFINITY);
        synth.note_on(key, f32::NAN);
    }
    let out = render(&mut synth, 2.0);
    assert!(all_finite(&out) && peak(&out) <= vox_core::CEILING);
    assert!(peak(&out) > 0.0);
}
