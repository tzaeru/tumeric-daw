//! The effect bench: the selected track's effect chain input (pre) and output (post) side by
//! side on an oscilloscope, a spectrum analyser and level meters, with an A/B bypass of the
//! whole chain. Works with any source; a test-signal source makes measurements repeatable.

use super::signal::{default_signal, signal_editor};
use super::{colors, db_text, meter};
use crate::analyser::{SILENCE_DB, trigger};
use crate::bench::FFT_SIZES;
use crate::edit::tracks;
use crate::studio::Studio;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, UiBuilder,
    Vec2, pos2,
};
use song::{Source, Track};

const CONTROLS: f32 = 320.0;
const MIN_HZ: f32 = 20.0;
const TOP_DB: f32 = 6.0;
const BOTTOM_DB: f32 = -126.0;

pub fn show(ui: &mut egui::Ui, studio: &mut Studio) {
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let controls = Rect::from_min_max(area.min, pos2(area.left() + CONTROLS, area.bottom()));
    let displays = Rect::from_min_max(pos2(controls.right() + 8.0, area.top()), area.max);
    let scope_rect = Rect::from_min_max(
        displays.min,
        pos2(displays.right(), displays.top() + displays.height() * 0.42),
    );
    let spectrum_rect = Rect::from_min_max(
        pos2(displays.left(), scope_rect.bottom() + 8.0),
        displays.max,
    );

    let track = studio.selected_track().cloned();
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(controls)
            .id_salt("bench-controls"),
    );
    egui::ScrollArea::vertical()
        .id_salt("bench-scroll")
        .show(&mut child, |ui| match &track {
            Some(track) => controls_ui(ui, studio, track),
            None => {
                ui.weak("Select a track to analyse its effect chain.");
                add_signal_track_button(ui, studio);
            }
        });

    studio.bench.update_spectra();
    let latency = track.as_ref().map_or(0, |t| chain_latency(studio, t));
    scope_ui(ui, studio, scope_rect, latency);
    spectrum_ui(ui, studio, spectrum_rect);
}

fn chain_latency(studio: &mut Studio, track: &Track) -> u32 {
    if studio.track_chain_bypassed() {
        return 0;
    }
    track
        .effects
        .iter()
        .filter(|s| !s.bypass)
        .filter_map(|s| studio.engine.plugin_mut(s.id).map(|p| p.latency()))
        .sum()
}

fn add_signal_track_button(ui: &mut egui::Ui, studio: &mut Studio) {
    if ui.button("Add a test-signal track").clicked() {
        super::transport::add_signal_track(studio);
    }
}

/// A small grey note on a display.
fn caption(painter: &egui::Painter, pos: Pos2, align: Align2, text: String) {
    let color = Color32::from_gray(140);
    painter.text(pos, align, text, FontId::proportional(11.0), color);
}

fn controls_ui(ui: &mut egui::Ui, studio: &mut Studio, track: &Track) {
    ui.heading(format!("Bench: {}", track.name));
    match &track.source {
        Source::TestSignal(signal) => {
            ui.label(RichText::new("Test signal").strong());
            signal_editor(ui, studio, track.id);
            if !studio.is_playing() && signal.gate == song::SignalGate::Playing {
                ui.weak("Press Play (Space) to hear and measure it.");
            }
        }
        Source::Instrument(_) => {
            ui.weak("The source is an instrument: play notes (keys, MIDI or the roll's keyboard).");
            add_signal_track_button(ui, studio);
        }
        Source::None => {
            ui.weak("The track has no source.");
            if ui.button("Use a test signal").clicked() {
                studio.edit(|song| {
                    tracks::set_source(song, track.id, Source::TestSignal(default_signal()))
                });
            }
        }
    }

    ui.separator();
    let bypassed = studio.track_chain_bypassed();
    let (text, fill) = if bypassed {
        ("A: chain bypassed", Color32::from_rgb(0x3a, 0x5a, 0x80))
    } else {
        ("B: chain on", Color32::from_rgb(0x80, 0x5a, 0x1a))
    };
    let button = egui::Button::new(RichText::new(text).strong().size(15.0))
        .fill(fill)
        .min_size(Vec2::new(ui.available_width(), 30.0));
    if ui
        .add(button)
        .on_hover_text("Compare with and without the effects (Ctrl+B); not saved")
        .clicked()
    {
        studio.set_track_chain_bypassed(!bypassed);
    }
    if track.effects.is_empty() {
        ui.weak("No effects on this track yet: add them in the track panel.");
    }
    for slot in &track.effects {
        ui.horizontal(|ui| {
            super::tracks::bypass_toggle(ui, studio, slot.id, slot.bypass);
            let name = studio.slot_name(slot);
            if ui
                .selectable_label(studio.sel.slot == Some(slot.id), name)
                .clicked()
            {
                studio.select_slot(slot.id);
            }
        });
    }

    ui.separator();
    ui.label(RichText::new("Levels").strong());
    let bench = &studio.bench;
    egui::Grid::new("bench-levels")
        .num_columns(4)
        .show(ui, |ui| {
            ui.label("");
            ui.label("peak");
            ui.label("RMS");
            ui.label("");
            ui.end_row();
            for (name, level, color) in [
                ("In", bench.pre_level, colors::PRE),
                ("Out", bench.post_level, colors::POST),
            ] {
                ui.colored_label(color, name);
                ui.monospace(db_text(level.peak_db));
                ui.monospace(db_text(level.rms_db));
                meter(ui, &level, Vec2::new(110.0, 10.0));
                ui.end_row();
            }
        });
    let gain = if bench.pre_level.rms_db > SILENCE_DB && bench.post_level.rms_db > SILENCE_DB {
        format!(
            "{:+.1} dB",
            bench.post_level.rms_db - bench.pre_level.rms_db
        )
    } else {
        "-".into()
    };
    ui.label(format!("Out - In (RMS): {gain}"));
    if bench.post_level.rms_db > SILENCE_DB {
        let peak = bench.post_spectrum.peak_hz(MIN_HZ);
        let residual = bench.post_spectrum.residual_db(MIN_HZ, 8);
        ui.label(format!("Strongest output frequency: {peak:.0} Hz"));
        ui.label(format!("Output beside that peak: {residual:.1} dB"))
            .on_hover_text("Power outside the strongest peak relative to it: noise and distortion added to a pure tone");
    }

    ui.separator();
    ui.label(RichText::new("Analyser").strong());
    let bench = &mut studio.bench;
    ui.horizontal(|ui| {
        ui.label("FFT");
        let mut size = bench.fft_size();
        egui::ComboBox::from_id_salt("fft-size")
            .selected_text(size.to_string())
            .show_ui(ui, |ui| {
                for option in FFT_SIZES {
                    ui.selectable_value(&mut size, option, option.to_string());
                }
            });
        bench.set_fft_size(size);
        ui.toggle_value(&mut bench.frozen, "Freeze");
    });
    ui.horizontal(|ui| {
        ui.label("Smoothing");
        ui.add(egui::Slider::new(&mut bench.smoothing, 0.0..=0.95).fixed_decimals(2));
    });
    ui.horizontal(|ui| {
        ui.label("Scope");
        ui.add(
            egui::Slider::new(&mut bench.scope_ms, 1.0..=100.0)
                .logarithmic(true)
                .suffix(" ms")
                .fixed_decimals(1),
        );
    });
    ui.checkbox(
        &mut bench.align_latency,
        "Align input with the chain's latency",
    );
    ui.horizontal(|ui| {
        ui.checkbox(&mut bench.show_pre, RichText::new("In").color(colors::PRE));
        ui.checkbox(
            &mut bench.show_post,
            RichText::new("Out").color(colors::POST),
        );
    });
}

fn scope_ui(ui: &mut egui::Ui, studio: &Studio, rect: Rect, latency: u32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(3), Color32::from_gray(16));
    let bench = &studio.bench;
    let window = ((bench.scope_ms / 1000.0 * bench.sample_rate()) as usize).max(16);
    let search = window * 2;
    let post: Vec<f32> = bench.post.latest(window + search).collect();
    let pre: Vec<f32> = bench
        .pre
        .latest(window + search + latency as usize)
        .collect();
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 6.0;
    for level in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        let y = mid - level * half;
        let color = if level == 0.0 {
            Color32::from_gray(70)
        } else {
            Color32::from_gray(38)
        };
        painter.hline(rect.x_range(), y, Stroke::new(1.0, color));
    }
    let ms_step = [0.1f32, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0]
        .into_iter()
        .find(|s| bench.scope_ms / s <= 12.0)
        .unwrap_or(20.0);
    let mut t = ms_step;
    while t < bench.scope_ms {
        let x = rect.left() + t / bench.scope_ms * rect.width();
        painter.vline(x, rect.y_range(), Stroke::new(1.0, Color32::from_gray(32)));
        t += ms_step;
    }
    let scale = format!("{:.1} ms, grid {ms_step} ms", bench.scope_ms);
    caption(
        &painter,
        rect.right_top() + Vec2::new(-6.0, 4.0),
        Align2::RIGHT_TOP,
        scale,
    );
    if post.len() < window {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "no signal yet",
            FontId::proportional(13.0),
            Color32::from_gray(110),
        );
        return;
    }
    // Trigger on the output, or the input when the output is silent.
    let silent = post.iter().all(|s| s.abs() < 1e-6);
    let start = if silent {
        let offset = pre.len() - post.len();
        trigger(&pre[offset..], window)
    } else {
        trigger(&post, window)
    };
    let to_points = |samples: &[f32]| -> Vec<Pos2> {
        let step = (samples.len() as f32 / rect.width()).max(1.0) as usize;
        samples
            .iter()
            .enumerate()
            .step_by(step)
            .map(|(i, s)| {
                pos2(
                    rect.left() + i as f32 / window as f32 * rect.width(),
                    mid - s.clamp(-1.2, 1.2) * half,
                )
            })
            .collect()
    };
    if bench.show_pre {
        // `pre` holds `latency` extra samples at the front; the input that produced
        // output sample `i` is `latency` samples earlier.
        let shift = if bench.align_latency {
            0
        } else {
            latency as usize
        };
        let from = (start + shift).min(pre.len().saturating_sub(window));
        let samples = &pre[from..(from + window).min(pre.len())];
        painter.add(egui::Shape::line(
            to_points(samples),
            Stroke::new(1.0, colors::PRE),
        ));
    }
    if bench.show_post {
        let samples = &post[start..(start + window).min(post.len())];
        painter.add(egui::Shape::line(
            to_points(samples),
            Stroke::new(1.5, colors::POST),
        ));
    }
    if latency > 0 {
        let note = if bench.align_latency {
            format!("input shifted by the chain's latency, {latency} samples")
        } else {
            format!("chain latency {latency} samples")
        };
        caption(
            &painter,
            rect.left_top() + Vec2::new(6.0, 4.0),
            Align2::LEFT_TOP,
            note,
        );
    }
}

fn spectrum_ui(ui: &mut egui::Ui, studio: &Studio, rect: Rect) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(3), Color32::from_gray(16));
    let bench = &studio.bench;
    let nyquist = bench.sample_rate() / 2.0;
    let plot = rect
        .shrink2(Vec2::new(36.0, 14.0))
        .translate(Vec2::new(14.0, -2.0));
    let ratio = (nyquist / MIN_HZ).ln();
    let x_of = |hz: f32| plot.left() + (hz / MIN_HZ).ln() / ratio * plot.width();
    let y_of = |db: f32| plot.top() + (TOP_DB - db) / (TOP_DB - BOTTOM_DB) * plot.height();
    for hz in [
        50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 20_000.0,
    ] {
        if hz > nyquist {
            continue;
        }
        let x = x_of(hz);
        painter.vline(x, plot.y_range(), Stroke::new(1.0, Color32::from_gray(34)));
        let label = if hz >= 1000.0 {
            format!("{}k", hz / 1000.0)
        } else {
            format!("{hz}")
        };
        painter.text(
            pos2(x, plot.bottom() + 2.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(10.0),
            Color32::from_gray(130),
        );
    }
    let mut db = 0.0;
    while db >= BOTTOM_DB {
        let y = y_of(db);
        let color = if db == 0.0 {
            Color32::from_gray(60)
        } else {
            Color32::from_gray(34)
        };
        painter.hline(plot.x_range(), y, Stroke::new(1.0, color));
        painter.text(
            pos2(plot.left() - 4.0, y),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
            FontId::proportional(10.0),
            Color32::from_gray(130),
        );
        db -= 12.0;
    }
    let points = plot.width().max(2.0) as usize / 2;
    let draw = |spectrum: &crate::analyser::Spectrum, color: Color32, width: f32| {
        let curve = spectrum.curve(points, MIN_HZ, nyquist);
        let line: Vec<Pos2> = curve
            .iter()
            .enumerate()
            .map(|(i, db)| {
                pos2(
                    plot.left() + (i as f32 + 0.5) / points as f32 * plot.width(),
                    y_of(db.clamp(BOTTOM_DB, TOP_DB)),
                )
            })
            .collect();
        painter
            .with_clip_rect(plot)
            .add(egui::Shape::line(line, Stroke::new(width, color)));
    };
    // The input goes on top, thinner, so it stays visible where the two coincide.
    if bench.show_post {
        draw(&bench.post_spectrum, colors::POST, 2.0);
    }
    if bench.show_pre {
        draw(&bench.pre_spectrum, colors::PRE, 1.0);
    }
    let scale = format!("dBFS, FFT {} (Hann)", bench.fft_size());
    caption(
        &painter,
        rect.right_top() + Vec2::new(-6.0, 4.0),
        Align2::RIGHT_TOP,
        scale,
    );
    painter.text(
        rect.left_top() + Vec2::new(6.0, 4.0),
        Align2::LEFT_TOP,
        "In",
        FontId::proportional(12.0),
        colors::PRE,
    );
    painter.text(
        rect.left_top() + Vec2::new(28.0, 4.0),
        Align2::LEFT_TOP,
        "Out",
        FontId::proportional(12.0),
        colors::POST,
    );
}
