//! Where the selected track's sound and notes go, in the track panel. The same cables are
//! drawn in the Wiring tab ([`super::wiring`]).

use super::colors;
use crate::edit::wiring;
use crate::studio::Studio;
use eframe::egui::{self, RichText, Ui};
use song::limits::VOLUME_DB;
use song::{Song, Track, TrackId};

pub const OUTPUT_HINT: &str = "Where the track's sound goes after its fader: the master bus, or another \
                               track, whose effects it then shares";
pub const SEND_HINT: &str = "A copy of the track's sound for another track's effects, a shared reverb \
                             for example. The track itself still goes to its output";
pub const PLAYS_HINT: &str = "The track's notes also play the instruments of these tracks, so that \
                              several parts can share a stack of synths";

pub fn rows(ui: &mut Ui, studio: &mut Studio, track: &Track) {
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Output").strong())
            .on_hover_text(OUTPUT_HINT);
        output_picker(ui, studio, track);
    });
    for send in &track.sends {
        let mut level = send.level_db;
        let mut removed = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                removed = ui.button("x").on_hover_text("Remove this send").clicked();
                level_field(ui, &mut level);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label("Send to").on_hover_text(SEND_HINT);
                    track_link(ui, studio, send.track);
                });
            });
        });
        if removed {
            studio.edit(|song| wiring::remove_send(song, track.id, send.track));
        } else if level != send.level_db {
            studio.change(|song| wiring::set_send(song, track.id, send.track, level));
        }
    }
    for to in &track.plays {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("x").on_hover_text("Play it no more").clicked() {
                    studio.edit(|song| wiring::set_plays(song, track.id, *to, false));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label("Notes play").on_hover_text(PLAYS_HINT);
                    track_link(ui, studio, *to);
                });
            });
        });
    }
    let song = studio.song();
    let fed_by: Vec<TrackId> = song.fed_by(track.id).map(|t| t.id).collect();
    let players = song.tracks.iter().filter(|t| t.plays.contains(&track.id));
    let played_by: Vec<TrackId> = players.map(|t| t.id).collect();
    for (what, tracks) in [("Hears", fed_by), ("Played by", played_by)] {
        if !tracks.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(what);
                for id in tracks {
                    track_link(ui, studio, id);
                }
            });
        }
    }
    ui.menu_button("+ Send or play", |ui| cable_menu(ui, studio, track.id));
}

/// A send's level in dB, dragged or typed.
pub fn level_field(ui: &mut Ui, level_db: &mut f32) -> egui::Response {
    ui.add(
        egui::DragValue::new(level_db)
            .range(VOLUME_DB)
            .clamp_existing_to_range(false)
            .speed(0.2)
            .fixed_decimals(1)
            .suffix(" dB"),
    )
}

fn track_link(ui: &mut Ui, studio: &mut Studio, id: TrackId) {
    let Some((text, _)) = name(studio.song(), id) else {
        return;
    };
    let link = egui::Label::new(text).truncate();
    let link = ui.add(link.sense(egui::Sense::click()));
    if link.on_hover_text("Show this track").clicked() {
        studio.select_track(id);
    }
}

/// A track's name in its colour, and its place.
fn name(song: &Song, id: TrackId) -> Option<(RichText, usize)> {
    let index = song.track_index(id)?;
    let text = RichText::new(&song.tracks[index].name).color(colors::track(index));
    Some((text, index))
}

fn output_picker(ui: &mut Ui, studio: &mut Studio, track: &Track) {
    let song = studio.song();
    let current = track.output.and_then(|to| name(song, to));
    let shown = current.map_or(RichText::new("Master"), |(text, _)| text);
    let mut chosen = None;
    let mut new_bus = false;
    egui::ComboBox::from_id_salt(("output", track.id))
        .selected_text(shown)
        .truncate()
        .width(ui.available_width() - 8.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(track.output.is_none(), "Master")
                .clicked()
            {
                chosen = Some(None);
            }
            ui.separator();
            for other in song.tracks.iter().filter(|t| t.id != track.id) {
                let Some((text, _)) = name(song, other.id) else {
                    continue;
                };
                let on = track.output == Some(other.id);
                let option = egui::Button::selectable(on, text);
                let allowed = song.can_feed(track.id, other.id);
                let response = ui
                    .add_enabled(allowed, option)
                    .on_disabled_hover_text("This track already hears that one: a loop");
                if response.clicked() {
                    chosen = Some(Some(other.id));
                }
            }
            ui.separator();
            new_bus = ui
                .button("New bus")
                .on_hover_text("A new track without a sound of its own, for effects to share")
                .clicked();
        })
        .response
        .on_hover_text(OUTPUT_HINT);
    if let Some(to) = chosen {
        studio.edit(|song| wiring::set_output(song, track.id, to));
    }
    if new_bus && let Some(bus) = studio.edit(|song| wiring::into_new_bus(song, track.id)) {
        studio.select_track(bus);
    }
}

/// Entries that add a cable from `track`, for the track panel and the Wiring tab.
pub fn cable_menu(ui: &mut Ui, studio: &mut Studio, track: TrackId) {
    let others = |song: &Song, allowed: &dyn Fn(TrackId) -> bool| -> Vec<(TrackId, RichText)> {
        let others = song.tracks.iter().filter(|t| allowed(t.id));
        others
            .filter_map(|t| Some((t.id, name(song, t.id)?.0)))
            .collect()
    };
    let song = studio.song();
    let Some(from) = song.track(track) else {
        return;
    };
    let sends = others(song, &|to| {
        wiring::can_send(song, track, to) && !from.sends.iter().any(|s| s.track == to)
    });
    let plays = others(song, &|to| {
        song.can_play(track, to) && !from.plays.contains(&to)
    });
    for (title, hint, targets, is_send) in [
        ("Send a copy to", SEND_HINT, sends, true),
        ("Play the notes on", PLAYS_HINT, plays, false),
    ] {
        ui.menu_button(title, |ui| {
            if targets.is_empty() {
                ui.weak("No other track to choose");
            }
            for (to, text) in targets {
                if ui.button(text).clicked() {
                    studio.edit(|song| match is_send {
                        true => wiring::set_send(song, track, to, 0.0),
                        false => wiring::set_plays(song, track, to, true),
                    });
                }
            }
        })
        .response
        .on_hover_text(hint);
    }
}
