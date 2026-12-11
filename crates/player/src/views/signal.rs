//! Editing a track's test signal: kind, its settings, level and gate.

use super::song_value;
use crate::studio::Studio;
use eframe::egui;
use song::{SignalGate, SignalKind, Source, TestSignal, TrackId};

/// A new test-signal track's signal: a quiet 1 kHz sine that sounds while playing.
pub fn default_signal() -> TestSignal {
    TestSignal {
        kind: SignalKind::Sine { hz: 1000.0 },
        amplitude: 0.25,
        gate: SignalGate::Playing,
    }
}

/// Each kind of signal with its settings when first picked.
fn kinds() -> [(SignalKind, &'static str); 5] {
    [
        (SignalKind::Sine { hz: 1000.0 }, "Sine"),
        (
            SignalKind::Sweep {
                start_hz: 20.0,
                end_hz: 20_000.0,
                seconds: 10.0,
            },
            "Sweep",
        ),
        (SignalKind::Noise, "Noise"),
        (SignalKind::Impulses { hz: 2.0 }, "Impulses"),
        (
            SignalKind::Wav {
                path: Default::default(),
            },
            "File",
        ),
    ]
}

fn hz_value(ui: &mut egui::Ui, value: &mut f32, label: &str) {
    ui.label(label);
    let speed = *value * 0.005 + 0.1;
    ui.add(
        song_value(value, 1.0..=24_000.0)
            .speed(speed)
            .max_decimals(1)
            .suffix(" Hz"),
    );
}

/// Controls for `track`'s test signal; nothing if its source is not one.
pub fn signal_editor(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId) {
    let Some(Source::TestSignal(signal)) = studio.song().track(track).map(|t| t.source.clone())
    else {
        return;
    };
    let mut edited = signal.clone();
    let current = std::mem::discriminant(&signal.kind);
    ui.horizontal_wrapped(|ui| {
        for (kind, label) in kinds() {
            let selected = std::mem::discriminant(&kind) == current;
            if ui.selectable_label(selected, label).clicked() && !selected {
                edited.kind = kind;
            }
        }
    });
    let mut choose_file = false;
    ui.horizontal_wrapped(|ui| match &mut edited.kind {
        SignalKind::Sine { hz } => {
            hz_value(ui, hz, "Frequency");
        }
        SignalKind::Sweep {
            start_hz,
            end_hz,
            seconds,
        } => {
            hz_value(ui, start_hz, "From");
            hz_value(ui, end_hz, "to");
            ui.label("over");
            ui.add(song_value(seconds, 0.1..=120.0).speed(0.05).suffix(" s"));
        }
        SignalKind::Noise => {
            ui.weak("white noise, fixed seed");
        }
        SignalKind::Impulses { hz } => {
            ui.label("Rate");
            ui.add(song_value(hz, 0.1..=1000.0).speed(0.05).suffix(" /s"));
        }
        SignalKind::Wav { path } => {
            let name = if path.as_os_str().is_empty() {
                "no file".to_owned()
            } else {
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            };
            ui.label(name).on_hover_text(path.display().to_string());
            choose_file = ui
                .button("Choose...")
                .on_hover_text("A WAV, FLAC, MP3, Ogg Vorbis or AIFF file, looped")
                .clicked();
        }
    });
    ui.horizontal(|ui| {
        ui.label("Level");
        let mut db = analysis::to_db(edited.amplitude);
        if ui
            .add(
                song_value(&mut db, -60.0..=0.0)
                    .speed(0.1)
                    .max_decimals(1)
                    .suffix(" dBFS"),
            )
            .changed()
        {
            edited.amplitude = analysis::from_db(db);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Sounds");
        egui::ComboBox::from_id_salt(("gate", track))
            .selected_text(gate_label(edited.gate))
            .show_ui(ui, |ui| {
                for gate in [SignalGate::Always, SignalGate::Playing, SignalGate::Notes] {
                    ui.selectable_value(&mut edited.gate, gate, gate_label(gate));
                }
            });
    });
    if edited != signal {
        studio.change(|song| {
            if let Some(t) = song.track_mut(track) {
                t.source = Source::TestSignal(edited);
            }
        });
    }
    if choose_file {
        crate::views::files::choose_signal_file(studio, track);
    }
}

fn gate_label(gate: SignalGate) -> &'static str {
    match gate {
        SignalGate::Always => "always",
        SignalGate::Playing => "while playing",
        SignalGate::Notes => "while notes are held",
    }
}
