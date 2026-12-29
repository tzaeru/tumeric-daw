//! Sidechains: the track a plugin listens to, picked under its row in the track panel and in
//! the plugin panel, and the plugins listening to a track, listed in that track's panel.

use super::colors;
use crate::edit::tracks;
use crate::studio::Studio;
use eframe::egui::{self, RichText};
use song::{PluginSlot, SidechainTap, TrackId};

const HINT: &str = "The sidechain: another track's sound this plugin reacts to, such as the \
                    kick for a ducker on the bass. It hears that track after its effects, before \
                    its fader or after it, as chosen at the bottom of this list.";

/// What each tap is called in the list, and what it means.
fn tap_text(tap: SidechainTap) -> (&'static str, &'static str) {
    match tap {
        SidechainTap::PreFader => (
            "Before its fader",
            "The track's volume, pan, mute and solo change nothing here, so a muted track can \
             be a silent trigger",
        ),
        SidechainTap::PostFader => (
            "After its fader",
            "As the track is heard in the mix: turning it down weakens the sidechain, and \
             muting it or soloing another track silences it",
        ),
    }
}

/// Whether `slot` gets a sidechain picker: its plugin has a sidechain input, or a sidechain is
/// set (kept while the plugin is missing).
pub fn has_picker(studio: &Studio, slot: &PluginSlot) -> bool {
    slot.sidechain.is_some()
        || studio
            .engine
            .plugin(slot.id)
            .is_some_and(|plugin| plugin.has_sidechain())
}

/// "Sidechain [track]": the track `slot` listens to, or a prompt to choose one.
pub fn picker(ui: &mut egui::Ui, studio: &mut Studio, slot: &PluginSlot) {
    let song = studio.song();
    let owner = song.slot(slot.id).map(|(track, _)| track.id);
    let choices: Vec<(TrackId, String, bool, usize)> = song
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| Some(track.id) != owner)
        .map(|(index, track)| {
            let allowed = song.can_listen(owner, track.id);
            (track.id, track.name.clone(), allowed, index)
        })
        .collect();
    let current = slot
        .sidechain
        .and_then(|key| choices.iter().find(|(id, ..)| *id == key.track));
    let tap = slot.sidechain.map(|s| s.tap).unwrap_or_default();
    let shown = match current {
        Some((_, name, _, index)) if tap == SidechainTap::PostFader => {
            RichText::new(format!("{name} (after fader)")).color(colors::track(*index))
        }
        Some((_, name, _, index)) => RichText::new(name).color(colors::track(*index)),
        None => RichText::new("Choose a track...").color(colors::ACCENT),
    };
    let mut chosen = None;
    let mut chosen_tap = None;
    ui.label("Sidechain").on_hover_text(HINT);
    egui::ComboBox::from_id_salt(("sidechain", slot.id))
        .selected_text(shown)
        .truncate()
        .width(ui.available_width() - 8.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(slot.sidechain.is_none(), "None (silent)")
                .clicked()
            {
                chosen = Some(None);
            }
            ui.separator();
            for (id, name, allowed, index) in &choices {
                let selected = slot.sidechain.is_some_and(|s| s.track == *id);
                let text = RichText::new(name).color(colors::track(*index));
                let response = ui
                    .add_enabled(*allowed, egui::Button::selectable(selected, text))
                    .on_disabled_hover_text(format!(
                        "{name} already listens to this track, directly or through other \
                         tracks: listening back would make a loop"
                    ));
                if response.clicked() {
                    chosen = Some(Some(*id));
                }
            }
            if choices.is_empty() {
                ui.weak("No other tracks yet.");
            }
            ui.separator();
            for option in SidechainTap::ALL {
                let (text, hint) = tap_text(option);
                let response = ui
                    .add_enabled(
                        slot.sidechain.is_some(),
                        egui::Button::selectable(tap == option, text),
                    )
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Choose a track first");
                if response.clicked() {
                    chosen_tap = Some(option);
                }
            }
        })
        .response
        .on_hover_text(HINT);
    if let Some(choice) = chosen {
        studio.edit(|song| tracks::set_sidechain(song, slot.id, choice));
    }
    if let Some(tap) = chosen_tap {
        studio.edit(|song| tracks::set_sidechain_tap(song, slot.id, tap));
    }
}

/// The plugins listening to `track` on their sidechain, each a link to select it. Nothing when
/// none does.
pub fn listeners(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId) {
    let listening: Vec<(String, song::SlotId)> = studio
        .song()
        .listeners(track)
        .into_iter()
        .map(|(owner, slot)| {
            let owner = owner.map_or("Master", |id| {
                studio.song().track(id).map_or("?", |t| t.name.as_str())
            });
            let after = match slot.sidechain.map(|s| s.tap) {
                Some(SidechainTap::PostFader) => " (after fader)",
                _ => "",
            };
            (
                format!("{owner}: {}{after}", studio.slot_name(slot)),
                slot.id,
            )
        })
        .collect();
    if listening.is_empty() {
        return;
    }
    ui.separator();
    ui.label(RichText::new("Heard by sidechains").strong())
        .on_hover_text(
            "These plugins react to this track's sound after its effects. Those marked \
             (after fader) follow its fader and mute too; the others do not.",
        );
    for (name, slot) in listening {
        if ui.link(name).on_hover_text("Show its settings").clicked() {
            studio.select_slot(slot);
        }
    }
}
