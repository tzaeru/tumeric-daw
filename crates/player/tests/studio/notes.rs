//! The piano roll and the arrangement: drawing, moving, cutting and erasing notes, moving and
//! repeating clips, and recording what is played live, each an undo step.

use crate::common::*;
use eframe::egui::{Key, Modifiers, PointerButton, pos2, vec2};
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
fn drawing_and_moving_notes_and_clips_with_undo() {
    let mut harness = harness(sine_song(), window);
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

    // The whole pattern is in view: its end marker can be dragged, and only a drag moves it.
    let end = |h: &Harness<'_, Rig>, tick: f64| at(h, tick, 60).x;
    let ruler = harness.state().studio.views.roll.grid.top() - 10.0;
    let marker = pos2(end(&harness, 384.0), ruler);
    let half = pos2(end(&harness, 192.0), ruler);
    let length = |h: &Harness<'_, Rig>| h.state().studio.pattern().unwrap().length;
    drag(&mut harness, marker, half);
    assert_eq!(length(&harness), 192);
    undo(&mut harness);
    harness.state_mut().studio.edit_pattern(|p| p.length = 370);
    harness.run_steps(2);
    let marker = pos2(end(&harness, 370.0), ruler);
    click(&mut harness, marker, PointerButton::Primary);
    assert_eq!(length(&harness), 370);

    // A click on the edge of a note shorter than the grid leaves its length.
    let edit = |p: &mut song::Pattern| p.notes[0].length = 15;
    harness.state_mut().studio.edit_pattern(edit);
    harness.run_steps(2);
    let edge = at(&harness, 15.0, 60) - vec2(3.0, 0.0);
    click(&mut harness, edge, PointerButton::Primary);
    assert_eq!(
        harness.state().studio.pattern().unwrap().notes[0].length,
        15
    );

    // A click that closes a menu draws nothing.
    let (empty, elsewhere) = (at(&harness, 200.0, 70), at(&harness, 300.0, 55));
    click(&mut harness, empty, PointerButton::Secondary);
    harness.get_by_label_contains("Insert chord");
    click(&mut harness, elsewhere, PointerButton::Primary);
    assert!(harness.query_by_label_contains("Insert chord").is_none());
    assert_eq!(pattern_notes(&harness), vec![(0, 60), (96, 64)]);

    // Cut takes the selected note away; paste puts it after the last one.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run_steps(2);
    assert_eq!(pattern_notes(&harness), vec![(96, 64)]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run_steps(2);
    assert_eq!(pattern_notes(&harness), vec![(96, 64), (144, 60)]);

    // An undo during a drag ends the drag, which would go on with other notes.
    let (from, to) = (at(&harness, 100.0, 64), at(&harness, 300.0, 64));
    hold_drag(&mut harness, from, to);
    undo(&mut harness);
    harness.hover_at(to + vec2(40.0, 0.0));
    harness.run_steps(2);
    press(&mut harness, to, PointerButton::Primary, false);
    assert_eq!(pattern_notes(&harness), vec![(96, 64), (144, 60)]);

    // Clips: a click leaves one off the grid in place, a drag snaps it to the bar.
    let clips = |h: &Harness<'_, Rig>| -> Vec<(u64, u32)> {
        let song = h.state().studio.song();
        song.arrangement
            .iter()
            .map(|c| (c.start, c.repeats))
            .collect()
    };
    let studio = &mut harness.state_mut().studio;
    studio.edit_pattern(|p| p.length = 384);
    studio.edit(|song| song.arrangement[0].start = 96);
    harness.run_steps(2);
    let lane = |h: &Harness<'_, Rig>, tick| h.state().studio.views.arrangement.lane_pos(0, tick);
    let (clip, later) = (lane(&harness, 200.0), lane(&harness, 500.0));
    click(&mut harness, clip, PointerButton::Primary);
    assert_eq!(clips(&harness), [(96, 1)]);
    drag(&mut harness, clip, later);
    assert_eq!(clips(&harness), [(384, 1)]);

    // Its right edge repeats it, and Ctrl+D lays a copy after it; Delete takes that away.
    let edge = lane(&harness, 768.0) - vec2(3.0, 0.0);
    let further = lane(&harness, 1152.0);
    drag(&mut harness, edge, further);
    assert_eq!(clips(&harness), [(384, 2)]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run_steps(2);
    assert_eq!(clips(&harness), [(384, 2), (1152, 2)]);
    harness.key_press(Key::Delete);
    harness.run_steps(2);
    assert_eq!(clips(&harness), [(384, 2)]);

    // Zoomed out until the clip has no middle, a drag still moves it.
    harness
        .state_mut()
        .studio
        .views
        .arrangement
        .timeline
        .px_per_tick = 0.02;
    harness.run_steps(2);
    let (clip, later) = (lane(&harness, 760.0), lane(&harness, 2296.0));
    drag(&mut harness, clip, later);
    assert_eq!(clips(&harness), [(1920, 2)]);

    // Zoomed in, the view stays put while playing; Follow goes to the playhead and keeps up.
    let scroll = |h: &Harness<'_, Rig>| h.state().studio.views.arrangement.timeline.scroll;
    let studio = &mut harness.state_mut().studio;
    studio.views.arrangement.timeline.px_per_tick = 4.0;
    studio.views.arrangement.timeline.scroll = 0.0;
    studio.toggle_play();
    play_to(&mut harness, 400.0);
    assert_eq!(scroll(&harness), 0.0);
    harness.get_by_label("Follow").click();
    harness.run_steps(3);
    let shown = harness.state().studio.views.arrangement.lanes.width() as f64 / 4.0;
    for tick in [400.0, 400.0 + 2.0 * shown] {
        let (tick, _) = play_to(&mut harness, tick);
        harness.run_steps(1);
        let from = scroll(&harness);
        assert!(
            (from..from + shown).contains(&tick),
            "tick {tick} is not in the {shown} from {from}"
        );
    }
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
