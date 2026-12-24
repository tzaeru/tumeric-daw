//! Help > Keys and mouse: what the keys and the mouse do, by editor.

use super::colors;
use eframe::egui::{self, RichText};

const SECTIONS: [(&str, &[(&str, &str)]); 5] = [
    (
        "Everywhere",
        &[
            ("Space", "Play or stop"),
            ("Home", "Back to the start"),
            ("Ctrl+P", "Play the song or the pattern"),
            ("Ctrl+L", "Loop on or off"),
            ("Ctrl+R", "Record on or off"),
            ("Ctrl+B", "Effects on or off (A/B)"),
            ("Ctrl+Z, Ctrl+Shift+Z", "Undo, redo"),
            ("Ctrl+N, Ctrl+O", "New song, open"),
            ("Ctrl+S, Ctrl+Shift+S", "Save, save as"),
            ("Ctrl+E, Ctrl+Shift+E", "Export, export again"),
        ],
    ),
    (
        "Playing notes",
        &[
            ("Z S X D C ... M", "One octave of piano keys"),
            ("Q 2 W 3 E ... P", "The octave above"),
            ("PgUp, PgDn", "Octave up, down"),
        ],
    ),
    (
        "Piano roll",
        &[
            ("Click", "Draw a note"),
            ("Drag a note", "Move it"),
            ("Drag its right edge", "Make it longer or shorter"),
            ("Right-click a note", "Erase it"),
            (
                "Right-click empty space",
                "Paste, chords, scales, highlight",
            ),
            ("Shift-drag, Ctrl-drag", "Add to the selection, select anew"),
            ("Arrows", "Move the selected notes"),
            ("Shift+Up, Shift+Down", "Move them an octave"),
            ("Ctrl+X, Ctrl+C, Ctrl+V", "Cut, copy, paste"),
            ("Ctrl+D, Ctrl+A", "Duplicate, select all"),
            ("Delete, Esc", "Remove, select none"),
        ],
    ),
    (
        "Arrangement",
        &[
            ("Double-click a lane", "New pattern there"),
            ("Right-click a lane", "Place or paste a pattern"),
            ("Drag a clip", "Move it"),
            ("Drag its right edge", "Repeat it"),
            ("Right-click a clip", "Remove it"),
            ("Ctrl+X, Ctrl+C, Ctrl+V", "Cut, copy, paste"),
            ("Ctrl+D", "Repeat the clip after itself"),
            ("Click the ruler", "Move the playhead there"),
            ("Drag the loop markers", "Set the loop"),
        ],
    ),
    (
        "Both timelines",
        &[
            ("Wheel", "Scroll up and down"),
            ("Shift+wheel", "Scroll in time"),
            ("Ctrl+wheel", "Zoom"),
            ("Middle-button drag", "Pan"),
            ("Alt while dragging", "No snapping"),
        ],
    ),
];

pub fn window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keys and mouse")
        .open(open)
        .default_pos(ctx.content_rect().center() - egui::vec2(230.0, 300.0))
        .default_width(460.0)
        .default_height(560.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (title, rows) in SECTIONS {
                    ui.add_space(6.0);
                    ui.label(RichText::new(title).strong().size(15.0));
                    egui::Grid::new(title)
                        .num_columns(2)
                        .min_col_width(180.0)
                        .spacing([16.0, 6.0])
                        .show(ui, |ui| {
                            for (keys, what) in rows {
                                ui.label(RichText::new(*keys).color(colors::ACCENT));
                                ui.label(*what);
                                ui.end_row();
                            }
                        });
                }
            });
        });
}
