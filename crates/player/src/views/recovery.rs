//! The question at the start after a crash: what to do with the work it interrupted.

use crate::studio::Studio;
use eframe::egui::{self, Key, RichText};
use std::time::SystemTime;

enum Answer {
    Open(usize),
    Discard(usize),
    Later,
}

/// Asks about the songs in `Dialogs::left_behind`, while there are any.
pub fn dialog(ctx: &egui::Context, studio: &mut Studio) {
    let left = &studio.views.dialogs.left_behind;
    if left.is_empty() {
        return;
    }
    let mut answer = None;
    egui::Modal::new(egui::Id::new("recover-work")).show(ctx, |ui| {
        ui.set_max_width(560.0);
        ui.heading("Unsaved work from last time");
        ui.label("Music Maker did not close as it should. It kept these songs with the changes you had not saved:");
        ui.add_space(6.0);
        for (index, song) in left.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Open").strong()).clicked() {
                    answer = Some(Answer::Open(index));
                }
                if ui.button("Discard").clicked() {
                    answer = Some(Answer::Discard(index));
                }
                ui.label(RichText::new(song.name()).strong());
                ui.weak(age(song.when));
            });
            if let Some(path) = &song.path {
                ui.weak(path.display().to_string());
            }
            ui.add_space(4.0);
        }
        ui.label("Opening one leaves its file as it is until you save.");
        ui.add_space(6.0);
        let later = ui
            .button("Later")
            .on_hover_text("Asks again at the next start");
        if later.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            answer = Some(Answer::Later);
        }
    });
    let left = &mut studio.views.dialogs.left_behind;
    match answer {
        Some(Answer::Open(index)) => {
            let song = left.remove(index);
            // The others are offered at the next start.
            left.clear();
            studio.open_left_behind(song);
        }
        Some(Answer::Discard(index)) => left.remove(index).discard(),
        Some(Answer::Later) => left.clear(),
        None => {}
    }
}

/// How long ago `when` was, in words.
fn age(when: SystemTime) -> String {
    let minutes = when.elapsed().map_or(0, |age| age.as_secs() / 60);
    let (count, unit) = match minutes {
        0 => return "less than a minute ago".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}
