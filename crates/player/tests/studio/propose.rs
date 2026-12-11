//! Proposing a pattern through the real window, a stand-in answering for Claude: from the
//! piano roll, undone in one step.

use crate::common::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::edit::insert::{CHORDS, Direction, SCALES};
use player::propose::{Setup, prompt};
use player::studio::LogLevel;
use song::{Highlight, HighlightKind, TrackId};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ONE: TrackId = TrackId(1);

/// Puts a stand-in for the `claude` command in the studio: it gives `answers` in turn, and
/// keeps the prompts it was asked.
fn answers(
    harness: &mut Harness<'_, Rig>,
    answers: Vec<Result<String, &'static str>>,
) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (record, queue) = (asked.clone(), Mutex::new(VecDeque::from(answers)));
    let stand_in = move |system: &str, request: &str, _: &AtomicBool| -> anyhow::Result<String> {
        assert_eq!(system, prompt::system(), "the standing instructions");
        record.lock().unwrap().push(request.to_owned());
        let answer = queue.lock().unwrap().pop_front();
        answer
            .expect("an answer for every request")
            .map_err(anyhow::Error::msg)
    };
    harness.state_mut().studio.assistant = Arc::new(stand_in);
    asked
}

/// The C major scale up from middle C, a note every `step` ticks, as an answer.
fn scale_answer(step: u64) -> String {
    let scale = SCALES[0].notes(60, Direction::Up, 0, step, 0.8);
    let notes: Vec<String> = scale
        .iter()
        .map(|n| {
            format!(
                r#"{{"start":{},"length":{},"key":{},"velocity":{}}}"#,
                n.start, n.length, n.key, n.velocity
            )
        })
        .collect();
    format!(r#"{{"notes":[{}]}}"#, notes.join(","))
}

fn dialog(harness: &Harness<'_, Rig>) -> Option<Setup> {
    harness.state().studio.views.dialogs.propose.clone()
}

/// Runs frames until the request out has come back.
fn finish(harness: &mut Harness<'_, Rig>) {
    let started = Instant::now();
    while harness.state().studio.propose.is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the request finishes"
        );
        std::thread::sleep(Duration::from_millis(5));
        harness.run_steps(1);
    }
    harness.run_steps(3);
}

/// The newest message that starts with `start`; plugins may have logged after it.
fn logged(harness: &Harness<'_, Rig>, start: &str) -> (LogLevel, String) {
    let log = &harness.state().studio.log;
    let mut entries = log.entries().rev();
    let entry = entries.find(|e| e.text.starts_with(start));
    let entry = entry.unwrap_or_else(|| panic!("no message starts with {start:?}"));
    (entry.level, entry.text.clone())
}

#[test]
fn a_proposed_pattern_is_added_and_opened_as_one_undo_step() {
    // The open pattern holds a C major triad and highlights the C major scale.
    let mut song = sine_song();
    let open = &mut song.tracks[0].patterns[0];
    open.notes = CHORDS[0].notes(60, 0, 384, 0.8);
    let c_major = Highlight {
        root: 0,
        kind: HighlightKind::Scale,
        name: "Major".into(),
    };
    open.highlight = Some(c_major.clone());
    let first = open.id;
    let mut harness = harness(song, window);
    let asked = answers(&mut harness, vec![Ok(scale_answer(48))]);
    let before = harness.state().studio.song().clone();

    // The piano roll's button opens the dialog for the selected track, as long as its open
    // pattern, with nothing to send yet.
    harness.get_by_label("Propose...").click();
    harness.run_steps(3);
    harness.get_by_label("Propose a pattern");
    harness.get_by_label("A new pattern on Test Sine");
    harness.get_by_label("This track's other patterns (1)");
    harness.get_by_label("Stay in C Major, the open pattern's highlight");
    harness.get_by_label("say what the pattern is about");
    assert!(
        harness
            .query_by_label_contains("What the other tracks play")
            .is_none(),
        "only from the arrangement"
    );
    let setup = dialog(&harness).expect("the dialog is open");
    assert_eq!(
        (setup.track, setup.open, setup.place_at, setup.bars),
        (ONE, Some(first), None, 1)
    );

    // The description field has the keyboard; then Propose asks.
    harness
        .get_by(|node| node.is_focused())
        .type_text("C major scale, going up");
    harness.run_steps(2);
    assert_eq!(dialog(&harness).unwrap().about, "C major scale, going up");
    harness.get_by_label("Propose").click();
    harness.run_steps(2);
    finish(&mut harness);

    // One new pattern, named from the description, open in the piano roll; no clip.
    let studio = &harness.state().studio;
    let song = studio.song();
    assert_eq!(song.tracks[0].patterns.len(), 2);
    let made = &song.tracks[0].patterns[1];
    assert_eq!((made.name.as_str(), made.length), ("C major scale", 384));
    let keys: Vec<u8> = made.notes.iter().map(|n| n.key).collect();
    assert_eq!(keys, [60, 62, 64, 65, 67, 69, 71, 72]);
    assert!(
        made.notes
            .iter()
            .all(|n| n.length == 48 && n.velocity == 0.8)
    );
    assert_eq!(
        made.highlight,
        Some(c_major),
        "the scale it was asked to stay in"
    );
    assert_eq!(studio.selected_pattern(), Some((ONE, made.id)));
    assert_eq!(song.arrangement, before.arrangement);
    assert!(dialog(&harness).is_none(), "the dialog closed");
    assert_eq!(
        logged(&harness, "proposed"),
        (
            LogLevel::Info,
            "proposed \"C major scale\" on Test Sine: 8 notes".to_owned()
        )
    );

    // What was asked: the description, the time, the track, the scale and the open pattern.
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    let expected = "Propose one pattern for the track \"Test Sine\", played by Test Sine.\n\
        Time: 96 ticks per beat, 4 beats per bar, 120 bpm.\n\
        Length: 1 bar, which is 384 ticks: notes start at tick 0 or later and end by tick 384.\n\
        \n\
        What it is about, in the composer's words:\n\
        <<<\n\
        C major scale, going up\n\
        >>>\n\
        \n\
        Stay in the C Major scale: use only the notes C D E F G A B, in any octave.\n\
        \n\
        The track's patterns so far, one note per line as \"start length key velocity\":\n\
        \n\
        \"Pattern 1\", 384 ticks:\n\
        0 384 60 0.80\n\
        0 384 64 0.80\n\
        0 384 67 0.80";
    assert_eq!(asked[0], expected);

    // One undo step takes it away again.
    undo(&mut harness);
    let studio = &harness.state().studio;
    assert_eq!(studio.song().tracks[0].patterns, before.tracks[0].patterns);
    assert_eq!(studio.selected_pattern(), Some((ONE, first)));
    assert!(!studio.session.can_undo(), "it was one step");
    redo(&mut harness);
    assert_eq!(harness.state().studio.song().tracks[0].patterns.len(), 2);
}
