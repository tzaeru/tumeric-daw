//! The list of zones with add, duplicate and remove. A zone whose file is missing or broken
//! shows in red.

use plugin_ui::egui::{self, Align2, Color32, FontId, Sense, Ui, text::LayoutJob, vec2};
use plugin_ui::theme::palette;
use sampler_core::{Kit, Zone};

use super::{FileState, key_range};

pub const PROBLEM: Color32 = Color32::from_rgb(235, 105, 85);
const ROW_HEIGHT: f32 = 22.0;

/// Draws the list into `height` points, with each zone's file state from `states`; changes
/// `selected` and the kit's zones.
pub fn show(ui: &mut Ui, kit: &mut Kit, selected: &mut usize, states: &[FileState], height: f32) {
    let width = ui.available_width();
    let buttons_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    egui::ScrollArea::vertical()
        .max_height(height - buttons_height)
        .min_scrolled_height(height - buttons_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (index, zone) in kit.zones.iter().enumerate() {
                let row_width = width - 12.0;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(row_width, ROW_HEIGHT), Sense::click());
                if index == *selected {
                    ui.painter().rect(
                        rect,
                        3.0,
                        palette::WELL,
                        egui::Stroke::new(1.0_f32, palette::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 3.0, palette::PANEL_EDGE);
                }
                let galley = ui.fonts(|f| f.layout_job(row_text(zone, &states[index], row_width)));
                let at = Align2::LEFT_CENTER
                    .anchor_size(rect.left_center() + vec2(6.0, 0.0), galley.size());
                ui.painter().galley(at.min, galley, palette::TEXT);
                if response.clicked() {
                    *selected = index;
                }
                if let FileState::Problem(problem) = &states[index] {
                    response.on_hover_text(problem.as_str());
                }
            }
        });
    ui.horizontal(|ui| {
        if ui
            .button("Add")
            .on_hover_text("A new zone on the next free key")
            .clicked()
        {
            let key = kit
                .zones
                .iter()
                .map(|z| z.key_hi.saturating_add(1).min(127))
                .max()
                .unwrap_or(60);
            kit.zones.push(Zone {
                key_lo: key,
                key_hi: key,
                root: key,
                ..Zone::default()
            });
            *selected = kit.zones.len() - 1;
        }
        let has_zone = *selected < kit.zones.len();
        if ui
            .add_enabled(has_zone, egui::Button::new("Duplicate"))
            .clicked()
        {
            let copy = kit.zones[*selected].clone();
            kit.zones.insert(*selected + 1, copy);
            *selected += 1;
        }
        if ui
            .add_enabled(has_zone, egui::Button::new("Remove"))
            .clicked()
        {
            kit.zones.remove(*selected);
            *selected = selected.saturating_sub(1);
        }
    });
}

/// "Kick   C2   kick.wav": the name, its keys and the file, the file in red when it cannot play.
fn row_text(zone: &Zone, state: &FileState, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let body = FontId::proportional(13.0);
    let small = FontId::proportional(11.0);
    let problem = matches!(state, FileState::Problem(_));
    let name_colour = if problem { PROBLEM } else { palette::TEXT };
    job.append(
        zone.display_name(),
        0.0,
        egui::TextFormat::simple(body.clone(), name_colour),
    );
    job.append(
        &key_range(zone),
        10.0,
        egui::TextFormat::simple(small.clone(), palette::ACCENT),
    );
    let file = match state {
        FileState::Problem(_) if zone.file.is_empty() => "no file".to_string(),
        _ => zone.file_name().to_string(),
    };
    let file_colour = if problem { PROBLEM } else { palette::TEXT_DIM };
    job.append(&file, 10.0, egui::TextFormat::simple(small, file_colour));
    job.wrap.max_width = width - 20.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job
}
