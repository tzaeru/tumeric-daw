//! The piano roll: drawing, moving and erasing notes, and recording what is played live, each
//! an undo step.

use crate::common::*;
use eframe::egui::PointerButton;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::playback::PlayMode;
use player::studio::NoteSource;
use player::views;

fn pattern_notes(harness: &Harness<'_, Rig>) -> Vec<(u64, u8)> {
    let mut notes: Vec<(u64, u8)> = harness
        .state()
        .studio
        .pattern()
        .map(|p| p.notes.iter().map(|n| (n.start, n.key)).collect())
        .unwrap_or_default();
    notes.sort();
    notes
}

#[test]
fn drawing_moving_and_erasing_notes_with_undo() {
    let mut harness = harness(sine_song(), views::piano_roll::show);
    let roll = |h: &Harness<'_, Rig>| h.state().studio.views.roll.timeline;
    assert!(
        roll(&harness).px_per_tick > 0.5,
        "the bar was fitted to the grid"
    );

    // Two clicks draw two notes, snapped to sixteenths.
    let at =
        |h: &Harness<'_, Rig>, tick: f64, key: u8| h.state().studio.views.roll.grid_pos(tick, key);
    let a = at(&harness, 5.0, 60);
    click(&mut harness, a, PointerButton::Primary);
    let b = at(&harness, 100.0, 64);
    click(&mut harness, b, PointerButton::Primary);
    assert_eq!(pattern_notes(&harness), vec![(0, 60), (96, 64)]);

    // Drag the second note up two semitones and a beat later.
    let (from, to) = (at(&harness, 110.0, 64), at(&harness, 206.0, 66));
    drag(&mut harness, from, to);
    assert_eq!(pattern_notes(&harness), vec![(0, 60), (192, 66)]);

    // Right-click erases; undo brings it back, one step per gesture.
    let first = at(&harness, 10.0, 60);
    click(&mut harness, first, PointerButton::Secondary);
    assert_eq!(pattern_notes(&harness), vec![(192, 66)]);
    harness.state_mut().studio.undo();
    harness.run_steps(2);
    assert_eq!(pattern_notes(&harness), vec![(0, 60), (192, 66)]);
    harness.state_mut().studio.undo();
    harness.run_steps(2);
    assert_eq!(
        pattern_notes(&harness),
        vec![(0, 60), (96, 64)],
        "the move undoes as one step"
    );
}

/// Runs frames until the transport plays at or past `tick`; the playhead's tick and elapsed
/// ticks then, which is where a live note sent now sounds.
fn play_to(harness: &mut Harness<'_, Rig>, tick: f64) -> (f64, f64) {
    loop {
        let playhead = harness.state().studio.engine.playhead();
        if playhead.playing && playhead.tick >= tick {
            return (playhead.tick, playhead.elapsed);
        }
        harness.run_steps(1);
    }
}

/// The pattern's notes as (start, length, key, velocity), in start order.
fn recorded(harness: &Harness<'_, Rig>) -> Vec<(u64, u64, u8, f32)> {
    let pattern = harness.state().studio.pattern().unwrap();
    let mut notes: Vec<_> = (pattern.notes.iter())
        .map(|n| (n.start, n.length, n.key, n.velocity))
        .collect();
    notes.sort_by_key(|n| (n.0, n.2));
    notes
}

#[test]
fn recording_a_scale_into_the_pattern_as_played_and_quantized_then_quantizing_it() {
    const SCALE: [u8; 8] = [60, 62, 64, 65, 67, 69, 71, 72];
    let mut harness = harness(sine_song(), views::piano_roll::show);
    let studio = &mut harness.state_mut().studio;
    studio.set_mode(PlayMode::Pattern);
    studio.set_recording(true);
    studio.toggle_play();

    // Pattern mode, quantize off: an eighth-note scale, the last note held until Stop.
    let mut expected = Vec::new();
    let mut last = (0.0, 0.0, 0.0);
    for (i, key) in SCALE.into_iter().enumerate() {
        let (tick, on) = play_to(&mut harness, 48.0 * i as f64);
        let velocity = 0.3 + 0.08 * i as f32;
        harness
            .state_mut()
            .studio
            .note_on(NoteSource::Midi, key, velocity);
        if i == 7 {
            last = (tick, on, velocity as f64);
            break;
        }
        let (_, off) = play_to(&mut harness, 48.0 * i as f64 + 30.0);
        harness.state_mut().studio.note_off(NoteSource::Midi, key);
        let length = (off - on).round() as u64;
        expected.push((tick.round() as u64, length, key, velocity));
    }
    let (_, stop) = play_to(&mut harness, 370.0);
    harness.state_mut().studio.toggle_play();
    harness.run_steps(2);
    let (tick, on, velocity) = last;
    let held = (stop - on).round() as u64;
    expected.push((tick.round() as u64, held, 72, velocity as f32));
    assert_eq!(recorded(&harness), expected);
    assert!((28..=34).contains(&expected[0].1), "{expected:?}");
    assert!((28..=36).contains(&held), "ended at Stop: {held}");

    // The take is one undo step.
    let studio = &mut harness.state_mut().studio;
    studio.undo();
    assert!(studio.pattern().unwrap().notes.is_empty());
    assert!(!studio.session.can_undo());
    studio.redo();

    // Song mode with the clip in bar 2, quantized to the roll's 1/16 grid: nothing is recorded
    // before the clip, and the scale lands on its eighths in the clip, over the first take.
    let studio = &mut harness.state_mut().studio;
    studio.edit(|song| song.arrangement[0].start = 384);
    studio.set_mode(PlayMode::Song);
    studio.seek(0);
    studio.record_quantize = true;
    studio.toggle_play();
    play_to(&mut harness, 100.0);
    let studio = &mut harness.state_mut().studio;
    assert!(
        studio
            .why_not_recording()
            .unwrap()
            .contains("not in a clip")
    );
    studio.note_on(NoteSource::Keyboard, 50, 0.8);
    play_to(&mut harness, 130.0);
    harness
        .state_mut()
        .studio
        .note_off(NoteSource::Keyboard, 50);
    for (i, key) in SCALE.into_iter().enumerate() {
        play_to(&mut harness, 384.0 + 48.0 * i as f64);
        harness
            .state_mut()
            .studio
            .note_on(NoteSource::Mouse, key, 0.75);
        play_to(&mut harness, 384.0 + 48.0 * i as f64 + 30.0);
        harness.state_mut().studio.note_off(NoteSource::Mouse, key);
    }
    harness.state_mut().studio.set_recording(false);
    harness.run_steps(2);
    let notes = recorded(&harness);
    assert_eq!(notes.len(), 16, "{notes:?}");
    let take: Vec<(u64, u8)> = notes
        .iter()
        .filter(|n| n.3 == 0.75)
        .map(|n| (n.0, n.2))
        .collect();
    let eighths: Vec<(u64, u8)> = (0..8).map(|i| (48 * i, SCALE[i as usize])).collect();
    assert_eq!(take, eighths);
    harness.state_mut().studio.undo();
    assert_eq!(recorded(&harness), expected, "one step again");

    // Quantize moves the selected notes' starts onto the grid; lengths stay as played.
    harness.state_mut().studio.sel.notes = (0..8).collect();
    harness.get_by_label("Quantize").click();
    harness.run_steps(2);
    let first = recorded(&harness)[0];
    assert_eq!((first.0, first.1), (0, expected[0].1));
}
