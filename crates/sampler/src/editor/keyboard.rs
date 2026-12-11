//! A strip of all 128 keys: every zone's range above it, the selected zone's range and root
//! marked on it. Press a key to hear it; right-click to show the keys as a piano or as even
//! semitones.

use plugin_ui::egui::{
    self, Align2, Color32, CursorIcon, FontId, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use plugin_ui::theme::palette;
use sampler_core::{Kit, Zone};
use song::keys::{KeyLayout, is_black};
use song::note_name;

const RANGE_BAR: f32 = 5.0;
const LABELS: f32 = 13.0;

/// Draws the strip; returns the key the pointer holds down, if any. A right-click offers the
/// other `layout`, and a choice is remembered for the next editor.
pub fn show(
    ui: &mut Ui,
    kit: &Kit,
    selected: Option<usize>,
    held: Option<u8>,
    layout: &mut KeyLayout,
    size: Vec2,
) -> Option<u8> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let width = rect.width() / 128.0;
    let keys_rect = Rect::from_min_max(
        pos2(rect.left(), rect.top() + RANGE_BAR + 2.0),
        pos2(rect.right(), rect.bottom() - LABELS),
    );
    let key_rect = |key: u8| {
        let left = rect.left() + key as f32 * width;
        Rect::from_x_y_ranges(left..=left + width, keys_rect.y_range())
    };
    let range_bar = |zone: &Zone| {
        let left = rect.left() + zone.key_lo as f32 * width;
        let right = rect.left() + (zone.key_hi.max(zone.key_lo) as f32 + 1.0) * width;
        Rect::from_x_y_ranges(left..=right, rect.top()..=rect.top() + RANGE_BAR)
    };

    for zone in &kit.zones {
        painter.rect_filled(range_bar(zone), 1.0, palette::TEXT_DIM.gamma_multiply(0.6));
    }
    let chosen = selected.and_then(|i| kit.zones.get(i));
    for key in 0..128u8 {
        let in_zone = chosen.is_some_and(|z| (z.key_lo..=z.key_hi).contains(&key));
        let dark = *layout == KeyLayout::Piano && is_black(key);
        let fill = match (held == Some(key), in_zone, dark) {
            (true, _, _) => palette::ACCENT_BRIGHT,
            (false, true, false) => palette::ACCENT,
            (false, true, true) => palette::SELECTION,
            (false, false, false) => palette::TEXT,
            (false, false, true) => palette::WELL,
        };
        painter.rect_filled(key_rect(key).shrink2(vec2(0.5, 0.0)), 0.0, fill);
        if key % 12 == 0 {
            let x = key_rect(key).left();
            // Even keys have no dark keys to count octaves by: a wider gap marks each C.
            let edge = match layout {
                KeyLayout::Piano => Stroke::new(1.0_f32, palette::PANEL_EDGE),
                KeyLayout::Semitones => Stroke::new(2.0_f32, palette::BACKGROUND),
            };
            painter.line_segment(
                [pos2(x, keys_rect.top()), pos2(x, keys_rect.bottom())],
                edge,
            );
            painter.text(
                pos2(x + 1.0, rect.bottom()),
                Align2::LEFT_BOTTOM,
                note_name(key),
                FontId::proportional(10.0),
                palette::TEXT_DIM,
            );
        }
    }
    if let Some(zone) = chosen {
        let root = key_rect(zone.root);
        painter.circle_filled(
            pos2(root.center().x, root.bottom() - 4.0),
            (width / 2.0 - 0.5).clamp(1.5, 3.0),
            Color32::from_rgb(150, 200, 110),
        );
        painter.rect_filled(range_bar(zone), 1.0, palette::ACCENT_BRIGHT);
    }

    let key_at = |x: f32| ((x - rect.left()) / width).clamp(0.0, 127.0) as u8;
    if let Some(pointer) = response.hover_pos() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let key = key_at(pointer.x);
        let names: Vec<&str> = kit
            .zones
            .iter()
            .filter(|z| (z.key_lo..=z.key_hi).contains(&key))
            .map(|z| z.display_name())
            .collect();
        let text = if names.is_empty() {
            format!("{}: no zone", note_name(key))
        } else {
            format!("{}: {}", note_name(key), names.join(", "))
        };
        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), response.id.with("tip"), |ui| {
            ui.label(text);
        });
    }
    response.context_menu(|ui| {
        ui.label(egui::RichText::new("Show keys as").color(palette::TEXT_DIM));
        for choice in KeyLayout::ALL {
            if ui.radio(*layout == choice, choice.label()).clicked() {
                *layout = choice;
                // Not remembering it only costs choosing it again next time.
                let _ = choice.save();
                ui.close_menu();
            }
        }
    });
    let primary = ui.input(|i| i.pointer.primary_down());
    if primary && response.is_pointer_button_down_on() {
        response.interact_pointer_pos().map(|p| key_at(p.x))
    } else {
        None
    }
}
