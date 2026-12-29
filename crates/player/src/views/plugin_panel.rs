//! The selected plugin: generic parameter controls built from its parameter list, its own
//! editor window, bypass and automation shortcuts.

use crate::edit::automation;
use crate::studio::Studio;
use eframe::egui::{self, RichText, Vec2};
use host::ParamInfo;
use song::{ParamTarget, SlotId};

#[derive(Default)]
pub struct PluginPanelState {
    pub filter: String,
}

const NAME_WIDTH: f32 = 128.0;
const VALUE_WIDTH: f32 = 72.0;

/// Stepped parameters with at most this many values get a drop-down.
const MAX_MENU_STEPS: f64 = 24.0;

pub fn show(ui: &mut egui::Ui, studio: &mut Studio) {
    let Some(slot) = studio.sel.slot else {
        ui.weak("Select an instrument or effect in the track panel.");
        return;
    };
    // The track it belongs to, or `None` on the master bus.
    let song = studio.song();
    let found = match song.slot(slot) {
        Some((track, s)) => Some((Some((track.id, track.name.clone())), s.clone())),
        None => song.master_slot(slot).map(|s| (None, s.clone())),
    };
    let Some((track, slot_info)) = found else {
        ui.weak("Select an instrument or effect in the track panel.");
        return;
    };
    let owner = track.as_ref().map_or("Master", |(_, name)| name.as_str());
    let plugin = studio.catalog.name_of(&slot_info.plugin_id).to_owned();
    let name = studio.slot_name(&slot_info);
    ui.heading(&name);
    let place = match name == plugin {
        true => format!("on {owner}"),
        false => format!("{plugin}, on {owner}"),
    };
    ui.label(RichText::new(place).weak())
        .on_hover_text(&slot_info.plugin_id);
    if let Some(error) = studio.engine.slot_error(slot) {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
        return;
    }
    if let Some(problem) = studio.engine.state_problem(slot).map(str::to_owned) {
        ui.colored_label(
            egui::Color32::YELLOW,
            format!(
                "The saved settings did not load ({problem}). The plugin runs with its \
                 defaults; saving keeps the old settings in the song."
            ),
        );
        if ui
            .button("Save the current settings instead")
            .on_hover_text("Replace the saved settings with these when the song is saved")
            .clicked()
        {
            studio.engine.accept_plugin_state(slot);
            studio.session.mark_plugins_dirty();
        }
    }
    let Some(plugin) = studio.engine.plugin_mut(slot) else {
        ui.weak("Loading...");
        return;
    };
    let open = plugin.is_gui_open();
    let has_gui = plugin.has_gui();
    let latency = plugin.latency();
    let params: Vec<ParamInfo> = plugin
        .params()
        .iter()
        .filter(|p| !p.hidden)
        .cloned()
        .collect();

    ui.horizontal(|ui| {
        let label = if open { "Close editor" } else { "Open editor" };
        if ui
            .add_enabled(has_gui, egui::Button::new(label))
            .on_hover_text("The plugin's own window")
            .clicked()
        {
            studio.toggle_editor(slot);
        }
        super::tracks::bypass_toggle(ui, studio, slot, slot_info.bypass).on_hover_text("Bypass");
        if latency > 0 {
            ui.label(format!("latency {latency} smp"));
        }
    });
    if super::sidechain::has_picker(studio, &slot_info) {
        ui.horizontal(|ui| super::sidechain::picker(ui, studio, &slot_info));
    }
    if let Some(change) = studio.editor_change.filter(|c| c.slot == slot) {
        let param = params
            .iter()
            .find(|p| p.id == change.param_id)
            .map(|p| p.name.clone());
        let text = studio.param_text(slot, change.param_id, change.value);
        ui.label(
            RichText::new(format!(
                "Editor: {} = {text} ({} changes)",
                param.unwrap_or_else(|| change.param_id.to_string()),
                change.count
            ))
            .small()
            .weak(),
        );
    }

    ui.add(
        egui::TextEdit::singleline(&mut studio.views.plugin.filter)
            .hint_text("Find a parameter")
            .desired_width(f32::INFINITY),
    );
    let filter = studio.views.plugin.filter.to_lowercase();
    let track_id = track.as_ref().map(|(id, _)| *id);
    let lanes: Vec<u32> = studio
        .selected_pattern()
        .filter(|(t, _)| Some(*t) == track_id)
        .and_then(|_| studio.pattern())
        .map(|p| {
            p.automation
                .iter()
                .filter(|l| l.target.slot == slot)
                .map(|l| l.target.param_id)
                .collect()
        })
        .unwrap_or_default();

    let groups = super::by_module(params.iter().filter(|p| {
        filter.is_empty()
            || p.name.to_lowercase().contains(&filter)
            || p.module.to_lowercase().contains(&filter)
    }));

    // Fixed column widths: content sized from the available width would widen the panel.
    let slider =
        ui.available_width() - NAME_WIDTH - VALUE_WIDTH - 3.0 * ui.spacing().item_spacing.x - 24.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().slider_width = slider.max(50.0);
            ui.spacing_mut().combo_width = slider.max(50.0);
            let single = groups.len() == 1;
            for (module, list) in &groups {
                let title = if module.is_empty() {
                    "Parameters"
                } else {
                    *module
                };
                let mut body = |ui: &mut egui::Ui| {
                    egui::Grid::new(("params", slot, module))
                        .num_columns(3)
                        .striped(true)
                        .show(ui, |ui| {
                            for param in list {
                                let automated = lanes.contains(&param.id);
                                let automatable = track_id.is_some();
                                param_row(ui, studio, slot, param, automated, automatable);
                                ui.end_row();
                            }
                        });
                };
                if single || !filter.is_empty() {
                    body(ui);
                } else {
                    egui::CollapsingHeader::new(title)
                        .id_salt(("module", slot, module))
                        .default_open(groups.len() <= 3)
                        .show(ui, body);
                }
            }
            if groups.is_empty() {
                ui.weak("No parameters.");
            }
        });
}

fn param_row(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    slot: SlotId,
    param: &ParamInfo,
    automated: bool,
    automatable: bool,
) {
    let Some(plugin) = studio.engine.plugin_mut(slot) else {
        return;
    };
    let value = plugin.param_value(param.id).unwrap_or(param.default);
    let text = plugin
        .value_to_text(param.id, value)
        .unwrap_or_else(|| format!("{value:.3}"));
    let label = if automated {
        RichText::new(format!("{} (A)", param.name)).color(super::colors::ACCENT)
    } else {
        RichText::new(&param.name)
    };
    let label = ui
        .allocate_ui_with_layout(
            Vec2::new(NAME_WIDTH, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(NAME_WIDTH);
                ui.add(egui::Label::new(label).truncate())
            },
        )
        .inner
        .on_hover_text(&param.name);
    if automated {
        label.on_hover_text("Automated in the pattern being edited");
    }

    let steps = param.max - param.min;
    let mut new_value = None;
    let response = if param.read_only {
        ui.label("")
    } else if param.stepped && steps == 1.0 && is_switch(plugin, param) {
        let mut on = value >= param.max;
        let response = ui.checkbox(&mut on, "");
        if response.changed() {
            new_value = Some(if on { param.max } else { param.min });
        }
        response
    } else if param.stepped && steps <= MAX_MENU_STEPS {
        let texts: Vec<(f64, String)> = (0..=steps as i64)
            .map(|step| {
                let v = param.min + step as f64;
                let label = plugin.value_to_text(param.id, v);
                (v, label.unwrap_or_else(|| v.to_string()))
            })
            .collect();
        let mut chosen = value;
        let response = egui::ComboBox::from_id_salt(("param", slot, param.id))
            .selected_text(&text)
            .show_ui(ui, |ui| {
                for (v, label) in &texts {
                    ui.selectable_value(&mut chosen, *v, label);
                }
            })
            .response;
        if chosen != value {
            new_value = Some(chosen);
        }
        response
    } else {
        // Whole steps, and nothing but edits clamped: a slider that rounds the value it is given
        // would set the parameter again on every frame.
        let (mut position, most) = match param.stepped {
            true => (value - param.min, steps.max(1.0)),
            false => (param.normalize(value), 1.0),
        };
        let mut slider = egui::Slider::new(&mut position, 0.0..=most)
            .show_value(false)
            .clamping(egui::SliderClamping::Edits);
        if param.stepped {
            slider = slider.step_by(1.0);
        }
        let response = ui.add(slider);
        if response.changed() {
            new_value = Some(match param.stepped {
                true => param.min + position,
                false => param.denormalize(position),
            });
        }
        if response.double_clicked() {
            new_value = Some(param.default);
        }
        response
    };
    response.context_menu(|ui| {
        if ui
            .add_enabled(
                automatable,
                egui::Button::new("Automate in the current pattern"),
            )
            .on_disabled_hover_text(
                "Master effects cannot be automated yet: automation lives in a track's patterns",
            )
            .clicked()
        {
            studio.automate(slot, param.id);
        }
        if ui.button("Reset to default").clicked() {
            new_value = Some(param.default);
        }
        if automated && ui.button("Remove automation lane").clicked() {
            let target = ParamTarget {
                slot,
                param_id: param.id,
            };
            studio.edit_pattern(|pattern| automation::remove_lane(pattern, target));
        }
    });
    ui.allocate_ui_with_layout(
        Vec2::new(VALUE_WIDTH, 18.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| ui.add(egui::Label::new(RichText::new(text).monospace()).truncate()),
    );
    if let Some(v) = new_value {
        studio.set_param(slot, param.id, v);
    }
}

/// Whether a two-valued parameter reads as off/on (a checkbox) rather than two named
/// choices (a drop-down).
fn is_switch(plugin: &mut host::PluginInstance, param: &ParamInfo) -> bool {
    let text = |plugin: &mut host::PluginInstance, v: f64| {
        plugin
            .value_to_text(param.id, v)
            .unwrap_or_default()
            .to_lowercase()
    };
    let (low, high) = (text(plugin, param.min), text(plugin, param.max));
    matches!(
        (low.as_str(), high.as_str()),
        ("off", "on") | ("false", "true") | ("no", "yes") | ("0", "1") | ("", "")
    )
}
