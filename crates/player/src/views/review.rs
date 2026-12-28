//! The window of the walk through the interface ([`crate::review`]): what to try, questions
//! and notes, beside the main window or inside it.

use super::{Area, colors, toggle_lit};
use crate::review::Review;
use crate::review::notes::{Rating, StepNotes};
use crate::review::steps::{STEPS, Step};
use crate::studio::Studio;
use eframe::egui::{self, Color32, Key, Modifiers, RichText, Stroke, StrokeKind, Ui};
use std::path::Path;

/// How long a part of the window is pointed at, in seconds.
const POINTING: f64 = 4.0;

/// A picture that was asked for, on its way through egui.
struct Picture {
    step: &'static Step,
    name: String,
}

pub fn show(ctx: &egui::Context, review: &mut Review, studio: &mut Studio) {
    keep_pictures(ctx, review, studio);
    point(ctx, review, studio);
    let screen = describe_screen(ctx);
    if review.notes().screen != screen {
        let result = review.note(|notes| notes.screen = screen);
        studio.log.failed(result);
    }
    ctx.set_embed_viewports(review.notes().embedded);
    let window = egui::ViewportBuilder::default()
        .with_title("Music Maker: your notes")
        .with_app_id("music-maker")
        .with_inner_size([480.0, 860.0])
        .with_min_inner_size([360.0, 400.0])
        .with_always_on_top();
    let id = egui::ViewportId::from_hash_of("ui-review");
    ctx.show_viewport_immediate(id, window, |ui, _| {
        if ui.input(|i| i.viewport().close_requested()) && !review.notes().embedded {
            review.closed = true;
        }
        egui::Frame::central_panel(ui.style()).show(ui, |ui| match review.done {
            true => last_page(ui, review, studio),
            false => step_page(ui, review, studio),
        });
    });
    if review.closed {
        studio.log.info(
            "The walk through the interface is closed; the next just ui-analysis goes on from here",
        );
    }
}

fn step_page(ui: &mut Ui, review: &mut Review, studio: &mut Studio) {
    let mut target = None;
    // Before the text fields, which would take it as a new line.
    if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
        target = Some(review.index() + 1);
    }
    egui::Panel::bottom("review-steps").show(ui, |ui| {
        ui.add_space(6.0);
        footer(ui, review, studio, &mut target);
    });
    header(ui, review, &mut target);
    ui.separator();
    let step = review.step();
    egui::ScrollArea::vertical()
        .id_salt(step.id)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.label(step.about);
            ui.add_space(6.0);
            ui.strong("Try this");
            for (index, text) in step.tries.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.weak(format!("{}.", index + 1));
                    ui.add(egui::Label::new(*text).wrap());
                });
            }
            ui.add_space(6.0);
            example_row(ui, review, studio);
            ui.separator();
            notes_form(ui, review, studio);
        });
    if let Some(index) = target {
        let result = match index < STEPS.len() {
            true => review.go_to(index, studio),
            false => review.finish(),
        };
        studio.log.failed(result);
    }
}

fn header(ui: &mut Ui, review: &Review, target: &mut Option<usize>) {
    let progress = (review.index() + 1) as f32 / STEPS.len() as f32;
    ui.horizontal(|ui| {
        ui.weak(format!("Step {} of {}", review.index() + 1, STEPS.len()));
        ui.add(egui::ProgressBar::new(progress).desired_height(6.0));
    });
    ui.horizontal(|ui| {
        ui.heading(review.step().title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_button("All steps", |ui| {
                for (index, step) in STEPS.iter().enumerate() {
                    let noted = if review.notes().has(step) {
                        "✔"
                    } else {
                        "  "
                    };
                    let text = format!("{noted} {}. {}", index + 1, step.title);
                    if ui.selectable_label(index == review.index(), text).clicked() {
                        *target = Some(index);
                        ui.close();
                    }
                }
            });
        });
    });
}

fn example_row(ui: &mut Ui, review: &mut Review, studio: &mut Studio) {
    if review.waiting {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Your own song is open, with changes you have not saved.",
        );
    }
    ui.horizontal_wrapped(|ui| {
        let open = match review.waiting {
            true => "Open the example anyway",
            false => "Start this step afresh",
        };
        let hover = "Opens a new copy of the step's example. The example itself never changes";
        if ui.button(open).on_hover_text(hover).clicked() {
            let result = review.set_up(studio);
            studio.log.failed(result);
        }
        if review.step().area.is_some() && ui.button("Show me where").clicked() {
            review.point();
        }
    });
}

fn notes_form(ui: &mut Ui, review: &mut Review, studio: &mut Studio) {
    let step = review.step();
    let mut notes = review.notes().steps.get(step.id).cloned();
    let before = notes.clone();
    let form = notes.get_or_insert_default();
    ui.horizontal(|ui| {
        ui.strong("How was it?");
        for rating in Rating::ALL {
            let mut on = form.rating == Some(rating);
            if toggle_lit(ui, &mut on, rating.name(), rating_color(rating)).changed() {
                form.rating = on.then_some(rating);
            }
        }
    });
    for question in step.questions {
        ui.add_space(4.0);
        ui.label(*question);
        let answer = form.answers.entry((*question).to_owned()).or_default();
        text_field(ui, answer, 1, (step.id, question));
    }
    ui.add_space(4.0);
    ui.label("Anything else?");
    text_field(ui, &mut form.other, 3, (step.id, "other"));
    ui.add_space(4.0);
    pictures(ui, form, &review.round().folder, || Picture {
        step,
        name: review.picture_name(),
    });
    let form = std::mem::take(form);
    // Fields drawn but left empty are no notes.
    let something = !form.is_empty() || review.notes().has(step);
    if something && before.unwrap_or_default() != form {
        let result = review.note(|notes| *notes.of(step) = form);
        studio.log.failed(result);
    }
}

fn text_field(
    ui: &mut Ui,
    text: &mut String,
    rows: usize,
    id: impl std::hash::Hash + std::fmt::Debug,
) {
    ui.add(
        egui::TextEdit::multiline(text)
            .id_salt(id)
            .desired_rows(rows)
            .desired_width(f32::INFINITY),
    );
}

fn pictures(ui: &mut Ui, notes: &mut StepNotes, folder: &Path, picture: impl Fn() -> Picture) {
    ui.horizontal_wrapped(|ui| {
        let button = ui.button("Add a picture").on_hover_text(
            "Keeps a picture of the main window as it is now with your notes. A plugin's own \
             window is not in it",
        );
        if button.clicked() {
            let request = egui::UserData::new(picture());
            ui.ctx().send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Screenshot(request),
            );
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        let mut removed = None;
        for (index, picture) in notes.pictures.iter().enumerate() {
            ui.label(picture);
            if ui.small_button("x").on_hover_text("Remove it").clicked() {
                removed = Some(index);
            }
        }
        if let Some(index) = removed {
            let _ = std::fs::remove_file(folder.join(notes.pictures.remove(index)));
        }
    });
}

fn footer(ui: &mut Ui, review: &mut Review, studio: &mut Studio, target: &mut Option<usize>) {
    ui.horizontal(|ui| {
        let index = review.index();
        if ui
            .add_enabled(index > 0, egui::Button::new("Back"))
            .clicked()
        {
            *target = Some(index - 1);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let next = match index + 1 < STEPS.len() {
                true => "Next step",
                false => "Finish",
            };
            let next = egui::Button::new(RichText::new(next).strong());
            if ui.add(next).on_hover_text("Ctrl+Enter").clicked() {
                *target = Some(index + 1);
            }
            let mut embedded = review.notes().embedded;
            let changed = ui
                .checkbox(&mut embedded, "In the main window")
                .on_hover_text("Shows these notes inside the main window, for a single screen")
                .changed();
            if changed {
                let result = review.note(|notes| notes.embedded = embedded);
                studio.log.failed(result);
            }
        });
    });
    let file = review.round().notes_file();
    ui.add(
        egui::Label::new(RichText::new(format!("Kept in {}", file.display())).weak()).truncate(),
    )
    .on_hover_text("Written as you type; skip whatever you have nothing to say about");
}

fn last_page(ui: &mut Ui, review: &mut Review, studio: &mut Studio) {
    let file = review.round().notes_file();
    let said = STEPS.iter().filter(|s| review.notes().has(s)).count();
    ui.heading("That was all of it");
    ui.label(format!(
        "You have notes on {said} of {} steps. They are in:",
        STEPS.len()
    ));
    ui.monospace(file.display().to_string());
    ui.add_space(8.0);
    ui.label("To have them worked on, tell Claude Code:");
    let request = format!("Work through my interface notes in {}", file.display());
    ui.horizontal_wrapped(|ui| {
        ui.monospace(&request);
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(request.clone());
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Back to the steps").clicked() {
            let result = review.go_to(review.index(), studio);
            studio.log.failed(result);
        }
        if ui.button("Close").clicked() {
            review.closed = true;
        }
    });
}

fn rating_color(rating: Rating) -> Color32 {
    match rating {
        Rating::Good => colors::LOOP,
        Rating::Okay => colors::SOLO,
        Rating::NeedsWork => colors::MUTE,
    }
}

/// Outlines the part of the window the step is about, fading out.
fn point(ctx: &egui::Context, review: &mut Review, studio: &Studio) {
    let Some((area, since)) = &mut review.pointing else {
        return;
    };
    let now = ctx.input(|i| i.time);
    let age = now - *since.get_or_insert(now);
    let rect = find(&studio.views.areas, *area);
    if age > POINTING {
        review.pointing = None;
        return;
    }
    let Some(rect) = rect else { return };
    let strength = (1.0 - age / POINTING).sqrt() as f32;
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("review-pointer"));
    ctx.layer_painter(layer).rect_stroke(
        rect.shrink(2.0),
        4.0,
        Stroke::new(4.0, colors::SELECTED.gamma_multiply(strength)),
        StrokeKind::Inside,
    );
}

fn find(areas: &[(Area, egui::Rect)], area: Area) -> Option<egui::Rect> {
    areas
        .iter()
        .find(|(a, _)| *a == area)
        .map(|(_, rect)| *rect)
}

/// Writes the pictures that have arrived beside the notes.
fn keep_pictures(ctx: &egui::Context, review: &mut Review, studio: &mut Studio) {
    let arrived: Vec<_> = ctx.input(|i| {
        let pictures = i.events.iter().filter_map(|event| match event {
            egui::Event::Screenshot {
                user_data, image, ..
            } => {
                let asked = user_data.data.as_ref()?.downcast_ref::<Picture>()?;
                Some((asked.step, asked.name.clone(), image.clone()))
            }
            _ => None,
        });
        pictures.collect()
    });
    for (step, name, image) in arrived {
        let result = write_png(&review.round().folder.join(&name), &image)
            .and_then(|()| review.note(|notes| notes.of(step).pictures.push(name)));
        studio.log.failed(result);
    }
}

fn write_png(path: &Path, image: &egui::ColorImage) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let [width, height] = image.size.map(|side| side as u32);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    encoder.write_header()?.write_image_data(&bytes)?;
    Ok(())
}

fn describe_screen(ctx: &egui::Context) -> String {
    let size = ctx.content_rect().size();
    format!(
        "Window {:.0} by {:.0} points, {:.2} pixels to a point (interface size {:.0} %).",
        size.x,
        size.y,
        ctx.pixels_per_point(),
        ctx.zoom_factor() * 100.0
    )
}
