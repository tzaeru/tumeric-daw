//! The Propose dialog: what a new pattern is about, how long it is and what of the song is
//! sent along; then the wait for Claude's answer, with a way to stop it.

use crate::edit::insert::highlight_label;
use crate::propose::{MAX_ABOUT_CHARS, MAX_BARS};
use crate::studio::Studio;
use eframe::egui::{self, Color32, Key, RichText};

enum Answer {
    Propose,
    /// Stop the request that is running; the dialog stays for another try.
    Stop,
    Close,
}

/// The dialog, while one is open: its fields, or once sent, the wait.
pub fn dialog(ctx: &egui::Context, studio: &mut Studio) {
    let Some(mut setup) = studio.views.dialogs.propose.take() else {
        return;
    };
    let song = studio.song();
    let Some(track) = song.track(setup.track) else {
        // The track went (an undo): there is nothing to propose for.
        studio.cancel_propose();
        return;
    };
    let heading = match setup.place_at {
        Some(tick) => format!(
            "A new pattern on {}, with a clip at bar {}",
            track.name,
            song.timing().position(tick).bar + 1
        ),
        None => format!("A new pattern on {}", track.name),
    };
    let with_notes = track.patterns.iter().filter(|p| !p.notes.is_empty());
    let own_patterns = match with_notes.count() {
        0 => None,
        count => Some(format!("This track's other patterns ({count})")),
    };
    let highlight = setup.highlight(song).map(highlight_label);
    let asking = studio.propose.as_ref().map(|job| job.started.elapsed());

    let mut answer = None;
    egui::Modal::new(egui::Id::new("propose-pattern")).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading("Propose a pattern");
        ui.label(heading);
        ui.add_space(4.0);
        ui.add_enabled_ui(asking.is_none(), |ui| {
            ui.label("What it's about");
            let about = egui::TextEdit::multiline(&mut setup.about)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .char_limit(MAX_ABOUT_CHARS)
                .hint_text("What it plays, its mood, how busy it is...");
            let response = ui.add(about);
            if !setup.focused {
                // Ready for typing.
                response.request_focus();
                setup.focused = true;
            }
            ui.horizontal(|ui| {
                ui.label("Length");
                ui.add(egui::DragValue::new(&mut setup.bars).range(1..=MAX_BARS));
                ui.label(if setup.bars == 1 { "bar" } else { "bars" });
            });
            ui.add_space(4.0);
            ui.label("Sent along");
            match &own_patterns {
                Some(label) => ui.checkbox(&mut setup.own_patterns, label),
                None => ui.add_enabled(
                    false,
                    egui::Checkbox::new(&mut false, "This track's other patterns (none has notes)"),
                ),
            };
            if setup.place_at.is_some() {
                ui.checkbox(
                    &mut setup.other_tracks,
                    "What the other tracks play over these bars",
                );
            }
            if let Some(label) = &highlight {
                ui.checkbox(
                    &mut setup.stay_in_highlight,
                    format!("Stay in {label}, the open pattern's highlight"),
                );
            }
        });
        ui.add_space(4.0);
        ui.weak(
            "Sent through the claude command to Anthropic: your description, the tempo and \
             time signature, the track's name and instrument, and the names and notes of \
             what is ticked above. No audio is sent.",
        );
        if let Some(error) = &setup.error {
            ui.add_space(4.0);
            ui.colored_label(Color32::LIGHT_RED, format!("Nothing was added: {error}"));
        }
        ui.add_space(4.0);
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        ui.horizontal(|ui| match asking {
            Some(waited) => {
                ui.spinner();
                ui.label(format!("Asking Claude... {} s", waited.as_secs()));
                if ui.button("Cancel").clicked() || escape {
                    answer = Some(Answer::Stop);
                }
            }
            None => {
                let problem = setup.problem();
                let propose = egui::Button::new(RichText::new("Propose").strong());
                let clicked = ui
                    .add_enabled(problem.is_none(), propose)
                    .on_hover_text("Ctrl+Enter")
                    .clicked();
                let keys = ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
                if clicked || (keys && problem.is_none()) {
                    answer = Some(Answer::Propose);
                }
                if ui.button("Cancel").clicked() || escape {
                    answer = Some(Answer::Close);
                }
                if let Some(problem) = problem {
                    ui.weak(problem);
                }
            }
        });
    });
    match answer {
        Some(Answer::Propose) => {
            studio.views.dialogs.propose = Some(setup);
            studio.start_propose();
        }
        Some(Answer::Stop) => {
            studio.cancel_propose();
            studio.views.dialogs.propose = Some(setup);
        }
        Some(Answer::Close) => {}
        None => studio.views.dialogs.propose = Some(setup),
    }
}
