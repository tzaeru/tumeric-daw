//! The track inspector: name, mixer, sound source and effect chain of the selected track, or
//! the master bus's fader and effect chain.

use super::effect_moves::{self, DRAG_HINT};
use super::signal::{default_signal, signal_editor};
use super::{colors, mixer_slider, rename_field, toggle, toggle_lit};
use super::{routing, sidechain};
use crate::edit::chains::Chain;
use crate::edit::tracks;
use crate::studio::Studio;
use eframe::egui::{self, CursorIcon, PointerButton, Rect, RichText, Sense, Vec2, pos2};
use song::{PluginSlot, SlotId, Source, Track, TrackId};

#[derive(Default)]
pub struct TracksState {
    /// The name being typed, committed when the field loses focus.
    name: Option<(TrackId, String)>,
    /// The layer being typed, likewise.
    layer: Option<(TrackId, String)>,
    /// The slot being renamed and the label typed so far.
    pub label: Option<Renaming>,
}

pub struct Renaming {
    pub slot: SlotId,
    pub text: String,
    focused: bool,
}

/// Starts renaming `slot` in the track panel, its current name typed.
pub fn rename_slot(studio: &mut Studio, slot: SlotId) {
    let Some(plugin) = studio.song().plugin_slot(slot) else {
        return;
    };
    let text = studio.slot_name(plugin);
    studio.views.tracks.label = Some(Renaming {
        slot,
        text,
        focused: false,
    });
}

pub fn show(ui: &mut egui::Ui, studio: &mut Studio) {
    if studio.sel.master {
        master(ui, studio);
        return;
    }
    let Some(track) = studio.selected_track().cloned() else {
        ui.weak("No track selected.");
        ui.add_space(8.0);
        super::transport::add_track_menu(ui, studio);
        return;
    };
    let id = track.id;

    ui.heading("Track");
    let typing = &mut studio.views.tracks.name;
    if let Some(name) = rename_field(ui, typing, id, &track.name, f32::INFINITY) {
        studio.edit(|song| song.track_mut(id).map(|t| t.name = name));
    }

    ui.horizontal(|ui| {
        let mut mute = track.mute;
        if toggle_lit(ui, &mut mute, "Mute", colors::MUTE).changed() {
            studio.edit(|song| song.track_mut(id).map(|t| t.mute = mute));
        }
        let mut solo = track.solo;
        if toggle_lit(ui, &mut solo, "Solo", colors::SOLO).changed() {
            studio.edit(|song| song.track_mut(id).map(|t| t.solo = solo));
        }
    });
    egui::Grid::new("mixer").num_columns(2).show(ui, |ui| {
        ui.label("Volume");
        if let Some(volume) = mixer_slider(ui, track.volume_db, -60.0..=12.0, 1, " dB") {
            studio.change(|song| song.track_mut(id).map(|t| t.volume_db = volume));
        }
        ui.end_row();
        ui.label("Pan");
        if let Some(pan) = mixer_slider(ui, track.pan, -1.0..=1.0, 2, "") {
            studio.change(|song| song.track_mut(id).map(|t| t.pan = pan));
        }
        ui.end_row();
        ui.label("Layer").on_hover_text(LAYER_HINT);
        layer_field(ui, studio, &track);
        ui.end_row();
    });

    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Source").strong());
        source_picker(ui, studio, &track);
    });
    match &track.source {
        Source::Instrument(slot) => {
            slot_row(ui, studio, slot, None);
        }
        Source::TestSignal(_) => signal_editor(ui, studio, id),
        Source::None => {
            let hears = studio.song().fed_by(id).next().is_some();
            ui.weak(match (hears, track.plays.is_empty()) {
                (true, _) => "A bus: the effects get what other tracks send here.",
                (false, false) => "Its notes play other tracks' instruments.",
                (false, true) => "Silent: effects get no input.",
            });
        }
    }

    ui.separator();
    ui.label(RichText::new("Effects").strong());
    effect_list(ui, studio, Chain::Track(id), &track.effects);
    add_effect_menu(ui, studio, Some(id));
    sidechain::listeners(ui, studio, id);
    routing::rows(ui, studio, &track);

    ui.separator();
    ui.horizontal(|ui| {
        let index = studio.song().track_index(id).unwrap_or(0);
        let last = studio.song().tracks.len().saturating_sub(1);
        if ui
            .add_enabled(index > 0, egui::Button::new("Move up"))
            .clicked()
        {
            studio.edit(|song| tracks::move_track(song, id, index - 1));
        }
        if ui
            .add_enabled(index < last, egui::Button::new("Move down"))
            .clicked()
        {
            studio.edit(|song| tracks::move_track(song, id, index + 1));
        }
        if ui.button("Remove track").clicked() {
            studio.remove_track(id);
        }
    });
}

const LAYER_HINT: &str = "The layer of File > Export layers this track plays in: a lowercase \
                          word (a-z, 0-9, _). Empty is main";

/// The track's layer: typed, set when the field loses focus. Empty or "main" is the main layer.
fn layer_field(ui: &mut egui::Ui, studio: &mut Studio, track: &song::Track) {
    let id = track.id;
    let current = track.layer.clone().unwrap_or_default();
    let typing = &mut studio.views.tracks.layer;
    let mut text = match typing {
        Some((typed, text)) if *typed == id => text.clone(),
        _ => current.clone(),
    };
    let field = egui::TextEdit::singleline(&mut text)
        .hint_text(song::MAIN_LAYER)
        .desired_width(f32::INFINITY);
    let response = ui.add(field).on_hover_text(LAYER_HINT);
    if response.changed() {
        *typing = Some((id, text.clone()));
    }
    if !response.lost_focus() {
        return;
    }
    *typing = None;
    let typed = text.trim().to_lowercase();
    let layer = (!typed.is_empty() && typed != song::MAIN_LAYER).then_some(typed);
    if layer.as_deref().unwrap_or_default() == current {
        return;
    }
    match layer.as_deref().map(song::check_layer) {
        Some(Err(why)) => studio.log.warn(why),
        _ => {
            studio.edit(|song| song.track_mut(id).map(|t| t.layer = layer));
        }
    }
}

/// The master bus: its fader and effect chain.
fn master(ui: &mut egui::Ui, studio: &mut Studio) {
    let master = studio.song().master.clone();
    ui.heading("Master");
    ui.weak("Every track is summed here, then runs through these effects and the fader.");
    egui::Grid::new("master-mixer")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Volume");
            if let Some(volume) = mixer_slider(ui, master.volume_db, -60.0..=12.0, 1, " dB") {
                studio.change(|song| song.master.volume_db = volume);
            }
            ui.end_row();
        });

    ui.separator();
    ui.label(RichText::new("Effects").strong());
    effect_list(ui, studio, Chain::Master, &master.effects);
    add_effect_menu(ui, studio, None);
    ui.add_space(4.0);
    ui.weak("Master effects cannot be automated yet. Export includes the master; the transport's Monitor level does not.");
}

/// The rows of `chain`'s effects; a dragged effect drops into the gaps between them.
fn effect_list(ui: &mut egui::Ui, studio: &mut Studio, chain: Chain, effects: &[PluginSlot]) {
    let count = effects.len();
    let rows: Vec<Rect> = effects
        .iter()
        .enumerate()
        .map(|(index, slot)| slot_row(ui, studio, slot, Some((index, count))))
        .collect();
    effect_moves::chain_rows(ui, studio, chain, &rows);
    if effects.is_empty() {
        ui.weak("No effects.");
    }
}

/// The "+ Add effect" menu for a track's chain, or the master's (`None`).
fn add_effect_menu(ui: &mut egui::Ui, studio: &mut Studio, track: Option<TrackId>) {
    let effects: Vec<_> = studio.catalog.effects().map(|e| e.plugin_ref()).collect();
    ui.menu_button("+ Add effect", |ui| {
        if effects.is_empty() {
            ui.label("No effect plugins found");
        }
        for plugin in effects {
            if !ui.button(&plugin.name).clicked() {
                continue;
            }
            let added = studio.edit(|song| match track {
                Some(id) => tracks::add_effect(song, id, &plugin, None),
                None => Some(tracks::add_master_effect(song, &plugin, None)),
            });
            if let Some(slot) = added {
                studio.select_slot(slot);
            }
        }
    });
}

/// The menu of instruments. Those the track had before are marked: they come back as they were.
fn source_picker(ui: &mut egui::Ui, studio: &mut Studio, track: &Track) {
    let source = &track.source;
    let mut wanted = None;
    let mut forget = false;
    let current = match source {
        Source::Instrument(slot) => studio.catalog.name_of(&slot.plugin_id).to_owned(),
        Source::TestSignal(_) => "Test signal".to_owned(),
        Source::None => "None".to_owned(),
    };
    let instruments: Vec<_> = studio
        .catalog
        .instruments()
        .map(|e| e.plugin_ref())
        .collect();
    egui::ComboBox::from_id_salt(("source", track.id))
        .selected_text(current)
        .width(ui.available_width() - 8.0)
        .height(480.0)
        .show_ui(ui, |ui| {
            let mut option = |ui: &mut egui::Ui, name: &str, option: Source| {
                let kept = track.earlier_like(&option).is_some();
                let selected = option.same_kind(source);
                let text = match kept {
                    true => format!("{name}  ·  kept"),
                    false => name.to_owned(),
                };
                let mut response = ui.selectable_label(selected, text);
                if kept {
                    response = response.on_hover_text("Comes back as you left it on this track");
                }
                if response.clicked() && !selected {
                    wanted = Some(option);
                }
            };
            for plugin in &instruments {
                option(ui, &plugin.name, tracks::instrument(studio.song(), plugin));
            }
            ui.separator();
            option(ui, "Test signal", Source::TestSignal(default_signal()));
            let is_none = matches!(source, Source::None);
            if ui.selectable_label(is_none, "None").clicked() && !is_none {
                wanted = Some(Source::None);
            }
            ui.separator();
            let kept = !track.earlier.is_empty();
            forget = ui
                .add_enabled(kept, egui::Button::new("Forget the kept ones"))
                .on_hover_text("The instruments this track had before start afresh")
                .on_disabled_hover_text(
                    "Instruments this track had before are kept as you left them",
                )
                .clicked();
        });
    if let Some(source) = wanted {
        studio.change_source(track.id, source);
    }
    if forget {
        studio.edit(|song| tracks::forget_earlier(song, track.id));
    }
}

/// The field that renames a slot, its text selected: Enter or a click elsewhere sets the label
/// (blank goes back to the plugin's name), Esc leaves it as it was.
fn label_field(ui: &mut egui::Ui, studio: &mut Studio, plugin: &PluginSlot) {
    let Some(renaming) = studio.views.tracks.label.as_mut() else {
        return;
    };
    let field = egui::TextEdit::singleline(&mut renaming.text)
        .char_limit(song::limits::MAX_LABEL_CHARS)
        .hint_text(studio.catalog.name_of(&plugin.plugin_id))
        .desired_width(ui.available_width() - 8.0);
    let mut output = field.show(ui);
    let response = output.response;
    if !renaming.focused {
        // Ready for typing a new name over the old one.
        response.request_focus();
        let all = egui::text::CCursorRange::select_all(&output.galley);
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), response.id);
        renaming.focused = true;
        return;
    }
    if response.has_focus() {
        return;
    }
    let Some(renaming) = studio.views.tracks.label.take() else {
        return;
    };
    // Esc, or the focus never arrived: nothing changes.
    if !response.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return;
    }
    let plugin_name = studio.catalog.name_of(&plugin.plugin_id).to_owned();
    studio.edit(|song| tracks::set_label(song, renaming.slot, &renaming.text, &plugin_name));
}

/// One plugin of the chain: select it, bypass it, and for effects reorder, move (by dragging
/// or from its context menu) or remove it. A plugin with a sidechain input gets its sidechain
/// picker on a second line. Returns the rectangle of both.
fn slot_row(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    plugin: &PluginSlot,
    effect: Option<(usize, usize)>,
) -> Rect {
    let row = plugin_row(ui, studio, plugin, effect);
    if !sidechain::has_picker(studio, plugin) {
        return row;
    }
    let indent = if effect.is_some() { 12.0 } else { 0.0 };
    let line = ui.horizontal(|ui| {
        ui.add_space(indent);
        sidechain::picker(ui, studio, plugin);
    });
    row.union(line.response.rect)
}

fn plugin_row(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    plugin: &PluginSlot,
    effect: Option<(usize, usize)>,
) -> Rect {
    let (slot, bypass) = (plugin.id, plugin.bypass);
    let row = ui.horizontal(|ui| {
        if effect.is_some() {
            grip(ui, studio, slot);
        }
        if studio
            .views
            .tracks
            .label
            .as_ref()
            .is_some_and(|r| r.slot == slot)
        {
            label_field(ui, studio, plugin);
            return;
        }
        // The buttons first: a name too long for the room they leave is cut off.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if effect.is_some() && ui.small_button("x").on_hover_text("Remove").clicked() {
                studio.edit(|song| tracks::remove_slot(song, slot));
                studio.fix_selection();
            }
            bypass_toggle(ui, studio, slot, bypass).on_hover_text("Bypass");
            editor_toggle(ui, studio, slot);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                plugin_name(ui, studio, plugin, effect);
            });
        });
    });
    row.response.rect
}

/// A plugin's name: a click shows it, a double-click renames it, a drag moves it.
fn plugin_name(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    plugin: &PluginSlot,
    effect: Option<(usize, usize)>,
) {
    let slot = plugin.id;
    let plugin_name = studio.catalog.name_of(&plugin.plugin_id).to_owned();
    let name = studio.slot_name(plugin);
    let failed = studio.engine.slot_error(slot).map(str::to_owned);
    let mut text = RichText::new(&name);
    if plugin.bypass {
        text = text.weak().strikethrough();
    }
    if failed.is_some() {
        text = text.color(egui::Color32::LIGHT_RED);
    }
    let label = egui::Button::selectable(studio.sel.slot == Some(slot), text);
    let mut response = ui.add(label.truncate());
    if effect.is_some() {
        response = response.interact(Sense::drag());
        if response.drag_started_by(PointerButton::Primary) {
            effect_moves::start_drag(studio, slot);
        }
    }
    let what = if plugin.label.is_some() {
        format!("{plugin_name}. ")
    } else {
        String::new()
    };
    let drag = if effect.is_some() {
        ", drag to move it (Ctrl copies)"
    } else {
        ""
    };
    let response = match &failed {
        Some(error) => response.on_hover_text(format!("{what}{error}")),
        None => response.on_hover_text(format!(
            "{what}Click to show its parameters, double-click to rename{drag}"
        )),
    };
    if response.clicked() {
        studio.select_slot(slot);
    }
    if response.double_clicked() {
        rename_slot(studio, slot);
    }
    response.context_menu(|ui| {
        if ui.button("Rename...").clicked() {
            rename_slot(studio, slot);
        }
        if plugin.label.is_some()
            && ui
                .button(format!("Use the plugin's name ({plugin_name})"))
                .clicked()
        {
            studio.edit(|song| tracks::set_label(song, slot, "", &plugin_name));
        }
        if let Some((index, count)) = effect {
            ui.separator();
            let earlier = egui::Button::new("Earlier in the chain");
            if ui.add_enabled(index > 0, earlier).clicked() {
                studio.edit(|song| tracks::move_effect(song, slot, index - 1));
            }
            let later = egui::Button::new("Later in the chain");
            if ui.add_enabled(index + 1 < count, later).clicked() {
                studio.edit(|song| tracks::move_effect(song, slot, index + 1));
            }
            effect_moves::move_menu(ui, studio, slot);
        }
    });
}

/// Opens or closes the plugin's own window. Nothing for a plugin without one.
fn editor_toggle(ui: &mut egui::Ui, studio: &mut Studio, slot: SlotId) {
    let Some(plugin) = studio.engine.plugin_mut(slot) else {
        return;
    };
    if !plugin.has_gui() {
        return;
    }
    let mut open = plugin.is_gui_open();
    if toggle(ui, &mut open, "Edit")
        .on_hover_text("The plugin's own window")
        .changed()
    {
        studio.select_slot(slot);
        studio.toggle_editor(slot);
    }
}

/// The "On" toggle of a plugin: switched off, it bypasses the plugin.
pub fn bypass_toggle(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    slot: SlotId,
    bypass: bool,
) -> egui::Response {
    let mut on = !bypass;
    let response = toggle(ui, &mut on, "On");
    if response.changed() {
        studio.edit(|song| tracks::set_bypass(song, slot, !on));
    }
    response
}

/// The handle an effect is dragged by (its name drags it too): two columns of dots.
fn grip(ui: &mut egui::Ui, studio: &mut Studio, slot: SlotId) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(8.0, 16.0), Sense::drag());
    let active = response.hovered() || response.dragged();
    let color = if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let painter = ui.painter();
    for row in 0..3 {
        for column in 0..2 {
            let dot = pos2(
                rect.left() + 2.0 + column as f32 * 4.0,
                rect.center().y + (row as f32 - 1.0) * 4.0,
            );
            painter.circle_filled(dot, 1.0, color);
        }
    }
    let response = response
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text(DRAG_HINT);
    if response.drag_started_by(PointerButton::Primary) {
        effect_moves::start_drag(studio, slot);
    }
}
