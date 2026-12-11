//! Importing Ableton Live sets: File > Import, dropping a set on the window, the dialog that
//! sets the import up, and the report window.

use super::files::{self, Discard};
use crate::files::Purpose;
use crate::import::{Block, is_live_set, song_file, spans};
use crate::studio::Studio;
use eframe::egui::{self, Color32, Key, RichText, text::LayoutJob};
use std::path::PathBuf;

/// File > Import Ableton Live set: asks about unsaved changes, then chooses the set.
pub fn import(studio: &mut Studio) {
    start(studio, None);
}

/// Imports `set`, or a set chosen first, unless an import is running.
fn start(studio: &mut Studio, set: Option<PathBuf>) {
    if studio.import.is_some() {
        studio.log.error("an import is already running");
        return;
    }
    files::guarded(studio, Discard::Import(set));
}

/// A Live set dropped on the window starts its import; while files hover, says so.
pub fn dropped_files(ctx: &egui::Context, studio: &mut Studio) {
    let (hovering, dropped) = ctx.input(|i| {
        let dropped: Vec<PathBuf> = i
            .raw
            .dropped_files
            .iter()
            .filter_map(|f| f.path.clone())
            .collect();
        (!i.raw.hovered_files.is_empty(), dropped)
    });
    if hovering {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-overlay"));
        let painter = ctx.layer_painter(layer);
        let rect = ctx.content_rect();
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(170));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop an Ableton Live set (.als) to import it",
            egui::FontId::proportional(22.0),
            Color32::WHITE,
        );
    }
    if dropped.is_empty() {
        return;
    }
    match dropped.into_iter().find(|path| is_live_set(path)) {
        Some(set) => start(studio, Some(set)),
        None => studio
            .log
            .warn("only Ableton Live sets (.als) can be dropped on the window"),
    }
}

enum Answer {
    Import,
    Cancel,
    Browse(Purpose),
}

/// The import dialog: the set, the folder the song goes to, and an optional sample folder.
pub fn setup_dialog(ctx: &egui::Context, studio: &mut Studio) {
    // The folder chooser opened from here replaces the dialog while it is up.
    if studio.views.dialogs.chooser.is_some() {
        return;
    }
    let Some(setup) = studio.views.dialogs.import.as_mut() else {
        return;
    };
    let mut answer = None;
    let request = setup.request();
    egui::Modal::new(egui::Id::new("import-setup")).show(ctx, |ui| {
        ui.set_width(620.0);
        ui.heading("Import Ableton Live set");
        ui.add_space(4.0);
        egui::Grid::new("import-setup-fields")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Set");
                ui.label(setup.set.display().to_string());
                ui.end_row();
                folder_field(ui, &mut setup.out, "", Purpose::ImportFolder, &mut answer);
                folder_field(
                    ui,
                    &mut setup.samples,
                    "optional",
                    Purpose::SampleFolder,
                    &mut answer,
                );
            });
        let name = setup.set.file_stem().unwrap_or_default().to_string_lossy();
        ui.add_space(4.0);
        ui.weak(format!(
            "The song ({name}.ron), the samples it uses (in samples/) and the import report \
             ({name}.import.md) are written to Song folder. Samples the set cannot find are \
             looked up by file name in the Samples folder, then around the set."
        ));
        if let Ok(request) = &request
            && song_file(&setup.set, &request.out).exists()
        {
            ui.colored_label(
                Color32::YELLOW,
                format!("replaces the {name}.ron already in that folder"),
            );
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let ready = request.is_ok();
            if ui
                .add_enabled(ready, egui::Button::new(RichText::new("Import").strong()))
                .clicked()
                || (ready && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                answer = Some(Answer::Import);
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(Answer::Cancel);
            }
            if let Err(problem) = &request {
                ui.weak(problem);
            }
        });
    });
    match answer {
        Some(Answer::Import) => {
            studio.views.dialogs.import = None;
            if let Ok(request) = request {
                let result = studio.start_import(request);
                studio.log.failed(result);
            }
        }
        Some(Answer::Cancel) => studio.views.dialogs.import = None,
        Some(Answer::Browse(purpose)) => {
            let current = match purpose {
                Purpose::ImportFolder => setup.out.clone(),
                _ => setup.samples.clone(),
            };
            files::choose_folder(studio, purpose, &current);
        }
        None => {}
    }
}

/// A grid row: label, folder field and Browse button.
fn folder_field(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    purpose: Purpose,
    answer: &mut Option<Answer>,
) {
    let (label, tip) = match purpose {
        Purpose::ImportFolder => (
            "Song folder",
            "Where the song, its samples and the report go; made if it does not exist",
        ),
        _ => (
            "Samples folder",
            "A folder with the set's samples, e.g. Ableton's Core Library, searched by file name",
        ),
    };
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(420.0),
        )
        .on_hover_text(tip);
        if ui.button("Browse...").clicked() {
            *answer = Some(Answer::Browse(purpose));
        }
    });
    ui.end_row();
}

/// The import report, while File > Import report (or a finished import) has it open.
pub fn report_window(ctx: &egui::Context, studio: &mut Studio) {
    let Some(summary) = &studio.report else {
        return;
    };
    let mut open = studio.views.show_import_report;
    egui::Window::new("Import report")
        .open(&mut open)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .default_size([720.0, 640.0])
        .vscroll(false)
        .show(ctx, |ui| {
            ui.label(&summary.heading);
            ui.horizontal(|ui| {
                ui.weak(format!("Song: {}", summary.song_path.display()));
                if ui
                    .small_button("Copy report")
                    .on_hover_text(format!(
                        "Copies the Markdown, saved as {}",
                        summary.report_path.display()
                    ))
                    .clicked()
                {
                    ui.ctx().copy_text(summary.report.clone());
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for block in &summary.blocks {
                        draw_block(ui, block);
                    }
                });
        });
    studio.views.show_import_report = open;
}

fn draw_block(ui: &mut egui::Ui, block: &Block) {
    match block {
        Block::Heading { level, text } => {
            let size = match level {
                1 => 20.0,
                2 => 17.0,
                _ => 14.5,
            };
            if *level <= 2 {
                ui.add_space(6.0);
            }
            ui.label(RichText::new(text).size(size).strong());
        }
        Block::Bullet(text) => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(8.0);
                ui.label("•");
                ui.add(egui::Label::new(rich_line(ui, text, false)).wrap());
            });
        }
        Block::Text(text) => {
            ui.add(egui::Label::new(rich_line(ui, text, false)).wrap());
        }
        Block::Table(rows) => {
            egui::Grid::new(ui.next_auto_id())
                .striped(true)
                .spacing([12.0, 3.0])
                .show(ui, |ui| {
                    for (index, row) in rows.iter().enumerate() {
                        for cell in row {
                            ui.add(egui::Label::new(rich_line(ui, cell, index == 0)));
                        }
                        ui.end_row();
                    }
                });
        }
        Block::Gap => ui.add_space(4.0),
    }
}

/// A line of report text with its `code` spans in the monospace font.
fn rich_line(ui: &egui::Ui, text: &str, strong: bool) -> LayoutJob {
    let style = ui.style();
    let color = if strong {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let mut job = LayoutJob::default();
    for (part, code) in spans(text) {
        let format = egui::TextFormat {
            font_id: if code {
                egui::TextStyle::Monospace.resolve(style)
            } else {
                egui::TextStyle::Body.resolve(style)
            },
            color,
            background: if code {
                ui.visuals().code_bg_color
            } else {
                Color32::TRANSPARENT
            },
            ..Default::default()
        };
        job.append(part, 0.0, format);
    }
    job
}
