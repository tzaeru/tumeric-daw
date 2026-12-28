//! The walk through the interface: every step opens and points at something, and what is said
//! is there to read and to go on from.

use crate::common::*;
use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use player::review::notes::Rating;
use player::review::steps::STEPS;
use player::review::{Folders, Review};
use player::views;
use std::path::Path;

#[test]
fn a_walk_through_the_interface_keeps_its_notes() {
    let notes = std::env::temp_dir().join(format!("player-review-{}", std::process::id()));
    let folders = Folders {
        examples: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        notes: notes.clone(),
    };
    let mut review = Review::open(&folders).unwrap();
    let mut harness = harness(sine_song(), window);

    // Every step opens its example, and points at a part of the window that is there.
    for (index, step) in STEPS.iter().enumerate() {
        let studio = &mut harness.state_mut().studio;
        review.go_to(index, studio).unwrap();
        assert!(!review.waiting, "{}", step.id);
        assert!(studio.session.path.is_none(), "{}", step.id);
        studio.edit(|song| song.bpm = 99.0);
        assert!(!studio.session.is_dirty(), "{}: only a copy", step.id);
        harness.run_steps(2);
        let areas = &harness.state().studio.views.areas;
        if let Some(area) = step.area {
            let (_, rect) = areas.iter().find(|(a, _)| *a == area).unwrap();
            assert!(rect.area() > 1000.0, "{}: {rect:?}", step.id);
        }
    }

    // A song of the user's own with unsaved changes is not replaced unasked.
    let studio = &mut harness.state_mut().studio;
    studio.replace_song(sine_song(), None);
    studio.edit(|song| song.bpm = 99.0);
    review.go_to(0, studio).unwrap();
    assert!(review.waiting && studio.song().bpm == 99.0);
    review.set_up(studio).unwrap();
    assert_ne!(studio.song().bpm, 99.0);
    drop(harness);

    // The window itself: a rating, an answer typed in, and on to the next step.
    let rig = (rig(sine_song()), review);
    let mut window = egui_kittest::Harness::builder()
        .with_size([1600.0, 980.0])
        .build_ui_state(
            |ui, (rig, review): &mut (Rig, Review)| {
                frame(ui, rig, crate::common::window);
                views::review::show(ui.ctx(), review, &mut rig.studio);
            },
            rig,
        );
    window.run_steps(3);
    window.get_by_label("Needs work").click();
    window.run_steps(2);
    let fields = window.get_all_by_role(eframe::egui::accesskit::Role::MultilineTextInput);
    fields.into_iter().next().unwrap().focus();
    window.run_steps(2);
    let typed = "The play button z";
    window.event(eframe::egui::Event::Text(typed.into()));
    window.run_steps(2);
    window.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    window.run_steps(3);
    let review = &window.state().1;
    assert_eq!(review.index(), 1);
    let first = &STEPS[0];
    let said = &review.notes().steps[first.id];
    assert_eq!(said.rating, Some(Rating::NeedsWork));
    assert_eq!(said.answers[first.questions[0]], typed);
    drop(window);

    // The next start goes on from there; a finished round is followed by a new one.
    let mut review = Review::open(&folders).unwrap();
    assert_eq!((review.round().number, review.index()), (1, 1));
    let text = std::fs::read_to_string(review.round().notes_file()).unwrap();
    assert!(text.contains(typed) && text.contains("First look: needs work"));
    review.finish().unwrap();
    let review = Review::open(&folders).unwrap();
    assert_eq!((review.round().number, review.index()), (2, 0));
    std::fs::remove_dir_all(&notes).unwrap();
}
