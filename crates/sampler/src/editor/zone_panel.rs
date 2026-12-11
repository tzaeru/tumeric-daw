//! The selected zone: name and file, waveform, then its settings in small sections.
//!
//! Number fields keep a stored value outside their range (the importer writes some) until the
//! user changes it; the ranges cover what the importer writes.

use std::ops::RangeInclusive;

use plugin_ui::Section;
use plugin_ui::controls::dimmed;
use plugin_ui::egui::{self, DragValue, Grid, RichText, Ui, emath::Numeric, vec2};
use plugin_ui::theme::{SPACING, palette};
use sampler_core::{LoopRegion, Mode, SampleData, Zone};
use song::note_name;

use super::file_browser::expand_home;
use super::zone_list::PROBLEM;
use super::{EditorState, FileState, parse_note, waveform};

const WAVEFORM_HEIGHT: f32 = 200.0;
const LABEL_WIDTH: f32 = 58.0;
/// Sample BPM a zone starts with when it begins following the song tempo.
const DEFAULT_SAMPLE_BPM: f64 = 120.0;
const GAIN_DB: RangeInclusive<f32> = -96.0..=24.0;
const ENVELOPE_SECONDS: RangeInclusive<f32> = 0.0..=60.0;
const TUNE_SEMITONES: RangeInclusive<f32> = -96.0..=96.0;
const CHOKE_GROUPS: RangeInclusive<u32> = 0..=999;
const SAMPLE_BPM: RangeInclusive<f64> = 1.0..=999.0;

/// What the panel asks of the editor besides kit changes.
#[derive(Default)]
pub struct Requests {
    pub browse: bool,
    /// Read the zone's file again.
    pub reload: bool,
    /// The audition button is held down on this key.
    pub audition: Option<u8>,
}

pub fn show(
    ui: &mut Ui,
    zone: &mut Zone,
    file_state: &FileState,
    sample: Option<&SampleData>,
    state: &mut EditorState,
) -> Requests {
    let mut requests = Requests::default();
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.label("Name");
        let file_name = zone.file_name().to_string();
        ui.add(
            egui::TextEdit::singleline(&mut zone.name)
                .hint_text(file_name)
                .desired_width(130.0),
        );
        ui.label("File");
        file_field(ui, zone, state, width - 494.0);
        requests.browse = ui.button("Browse…").clicked();
        requests.reload = ui
            .add_enabled(!zone.file.is_empty(), egui::Button::new("Reload"))
            .on_hover_text("Read the file again, after it changed or turned up")
            .clicked();
        let play = ui
            .button("▶ Play")
            .on_hover_text("Hold to hear the zone's root key");
        if play.is_pointer_button_down_on() {
            requests.audition = Some(zone.root.clamp(zone.key_lo, zone.key_hi.max(zone.key_lo)));
        }
    });

    let message = match file_state {
        FileState::Problem(problem) => problem.as_str(),
        FileState::Loading => "loading…",
        FileState::Ready => "",
    };
    waveform::show(ui, zone, sample, message, vec2(width, WAVEFORM_HEIGHT));
    status_line(ui, zone, file_state, sample);

    let duration = sample.map(SampleData::seconds);
    let column = (width - 2.0 * SPACING) / 3.0;
    ui.horizontal_top(|ui| {
        Section::new("Keys")
            .min_size(vec2(column, 0.0))
            .show(ui, |ui| keys(ui, zone));
        Section::new("Playback")
            .min_size(vec2(column, 0.0))
            .show(ui, |ui| playback(ui, zone, duration));
        Section::new("Pitch and tempo")
            .min_size(vec2(column, 0.0))
            .show(ui, |ui| pitch(ui, zone));
    });
    let half = (width - SPACING) / 2.0;
    ui.horizontal_top(|ui| {
        Section::new("Level")
            .min_size(vec2(half, 0.0))
            .show(ui, |ui| level(ui, zone));
        Section::new("Envelope")
            .min_size(vec2(half, 0.0))
            .show(ui, |ui| envelope(ui, zone));
    });
    requests
}

/// The path field keeps what is typed until Enter or leaving it, so a half-typed path does
/// not load.
fn file_field(ui: &mut Ui, zone: &mut Zone, state: &mut EditorState, width: f32) {
    let mut text = state
        .file_draft
        .clone()
        .unwrap_or_else(|| zone.file.clone());
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .hint_text("/path/to/sample.wav or ~/…")
            .desired_width(width.max(80.0)),
    );
    if response.has_focus() {
        state.file_draft = Some(text);
    } else if response.lost_focus() {
        let typed = expand_home(&text).to_string_lossy().into_owned();
        if typed != zone.file {
            zone.file = typed;
        }
        state.file_draft = None;
    }
}

fn status_line(ui: &mut Ui, zone: &Zone, file_state: &FileState, sample: Option<&SampleData>) {
    let text = match (file_state, sample) {
        (FileState::Problem(problem), _) => {
            let name = zone.file_name();
            let text = if name.is_empty() {
                problem.clone()
            } else {
                format!("{name}: {problem}")
            };
            RichText::new(text).color(PROBLEM)
        }
        (FileState::Ready, Some(sample)) => {
            let channels = match sample.channels {
                1 => "mono".to_string(),
                2 => "stereo".to_string(),
                n => format!("{n} channels, first two used"),
            };
            RichText::new(format!(
                "{:.3} s · {:.1} kHz · {channels}",
                sample.seconds(),
                sample.sample_rate as f64 / 1000.0
            ))
            .color(palette::TEXT_DIM)
        }
        _ => RichText::new("loading…").color(palette::TEXT_DIM),
    };
    ui.horizontal(|ui| {
        ui.label(text.small());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("start, end, loop, mode and tempo apply from the next note")
                    .small()
                    .color(palette::TEXT_DIM),
            )
            .on_hover_text(LIVE_EDITS_HINT);
        });
    });
}

const LIVE_EDITS_HINT: &str = "Level, pan, tune, envelope and choke changes reach notes \
                               already sounding; the other settings apply from the next note.";

fn row(ui: &mut Ui, label: &str, hint: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_sized(
        vec2(LABEL_WIDTH, 18.0),
        egui::Label::new(RichText::new(label).small().color(palette::TEXT_DIM)),
    )
    .on_hover_text(hint);
    ui.horizontal(add);
    ui.end_row();
}

fn grid(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    Grid::new(id)
        .num_columns(2)
        .spacing(vec2(6.0, 4.0))
        .show(ui, add);
}

/// A 0..1 value as a percentage field.
fn percent(ui: &mut Ui, value: &mut f32) {
    let mut percent = *value * 100.0;
    let drag = number(&mut percent, 0.0..=100.0)
        .speed(0.5)
        .fixed_decimals(0)
        .suffix(" %");
    if ui.add(drag).changed() {
        *value = percent / 100.0;
    }
}

/// A number field for `range` that leaves a stored value outside it alone until edited.
fn number<N: Numeric>(value: &mut N, range: RangeInclusive<N>) -> DragValue<'_> {
    DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
}

fn note(value: &mut u8) -> DragValue<'_> {
    number(value, 0..=127)
        .speed(0.2)
        .custom_formatter(|v, _| note_name(v.round() as u8))
        .custom_parser(parse_note)
}

fn seconds(value: &mut f64, max: f64) -> DragValue<'_> {
    number(value, 0.0..=max)
        .speed(0.001)
        .max_decimals(4)
        .min_decimals(3)
        .suffix(" s")
}

fn keys(ui: &mut Ui, zone: &mut Zone) {
    grid(ui, "keys", |ui| {
        row(ui, "Low", "Lowest key that plays the zone", |ui| {
            if ui.add(note(&mut zone.key_lo)).changed() {
                zone.key_hi = zone.key_hi.max(zone.key_lo);
            }
        });
        row(ui, "High", "Highest key that plays the zone", |ui| {
            if ui.add(note(&mut zone.key_hi)).changed() {
                zone.key_lo = zone.key_lo.min(zone.key_hi);
            }
        });
        row(
            ui,
            "Root",
            "The key that plays the sample at its own pitch",
            |ui| {
                ui.add(note(&mut zone.root));
            },
        );
        row(
            ui,
            "Velocity",
            "Velocities (1–127) that play the zone",
            |ui| {
                if ui.add(number(&mut zone.vel_lo, 1..=127)).changed() {
                    zone.vel_hi = zone.vel_hi.max(zone.vel_lo);
                }
                ui.label("–");
                if ui.add(number(&mut zone.vel_hi, 1..=127)).changed() {
                    zone.vel_lo = zone.vel_lo.min(zone.vel_hi);
                }
            },
        );
    });
}

fn playback(ui: &mut Ui, zone: &mut Zone, duration: Option<f64>) {
    let longest = duration.unwrap_or(3600.0);
    grid(ui, "playback", |ui| {
        row(ui, "Mode", MODE_HINT, |ui| {
            ui.selectable_value(&mut zone.mode, Mode::OneShot, "One-shot")
                .on_hover_text("Plays to the end whatever the note length");
            ui.selectable_value(&mut zone.mode, Mode::Gate, "Gate")
                .on_hover_text("Stops with the release when the note ends");
        });
        row(ui, "Start", "Where playback starts in the file", |ui| {
            ui.add(seconds(&mut zone.start, longest));
        });
        row(ui, "End", "Where playback ends", |ui| {
            let to_file_end = zone.end.is_none();
            let mut end = zone.end.or(duration).unwrap_or(zone.start);
            let drag = number(&mut end, 0.0..=longest)
                .speed(0.001)
                .custom_formatter(move |v, _| {
                    if to_file_end {
                        "file end".into()
                    } else {
                        format!("{v:.3} s")
                    }
                })
                .custom_parser(|text| text.trim().trim_end_matches('s').trim().parse().ok());
            if ui.add(drag).changed() {
                zone.end = Some(end.max(zone.start));
                waveform::fit_loop_to_end(zone);
            }
            if zone.end.is_some()
                && ui
                    .small_button("×")
                    .on_hover_text("Play to the end of the file")
                    .clicked()
            {
                zone.end = None;
            }
        });
        row(ui, "Loop", LOOP_HINT, |ui| {
            let mut on = zone.loop_region.is_some();
            if ui.checkbox(&mut on, "").changed() {
                zone.loop_region = on.then(|| LoopRegion {
                    start: zone.start,
                    end: zone.end.unwrap_or(longest.min(duration.unwrap_or(1.0))),
                });
            }
            let end = zone.end.unwrap_or(f64::INFINITY);
            if let Some(l) = &mut zone.loop_region {
                let start_changed = ui.add(seconds(&mut l.start, longest)).changed();
                let end_changed = ui.add(seconds(&mut l.end, longest)).changed();
                if start_changed || end_changed {
                    // Playback never passes the end, so neither does the loop.
                    l.end = l.end.min(end).max(l.start);
                }
            }
        });
    });
}

const MODE_HINT: &str = "One-shot plays to the end whatever the note length.\n\
                         Gate stops with the release when the note ends.";
const LOOP_HINT: &str = "Playback wraps from the loop's end to its start while the key is held.\n\
                         Gate zones keep looping through the release; one-shots play on to the end.";

fn pitch(ui: &mut Ui, zone: &mut Zone) {
    grid(ui, "pitch", |ui| {
        row(ui, "Tune", "Semitones; fractions are fine", |ui| {
            ui.add(
                number(&mut zone.tune, TUNE_SEMITONES)
                    .speed(0.01)
                    .fixed_decimals(2)
                    .suffix(" st"),
            );
        });
        row(ui, "Tempo", TEMPO_HINT, |ui| {
            let mut follow = zone.sample_bpm.is_some();
            if ui.checkbox(&mut follow, "Follow song").changed() {
                zone.sample_bpm = follow.then_some(DEFAULT_SAMPLE_BPM);
            }
        });
        row(
            ui,
            "Sample BPM",
            "The tempo the sample was played at",
            |ui| {
                let following = zone.sample_bpm.is_some();
                let mut bpm = zone.sample_bpm.unwrap_or(DEFAULT_SAMPLE_BPM);
                let drag = ui.add_enabled(
                    following,
                    number(&mut bpm, SAMPLE_BPM).speed(0.1).max_decimals(2),
                );
                if drag.changed() {
                    zone.sample_bpm = Some(bpm);
                }
            },
        );
    });
}

const TEMPO_HINT: &str = "Follow the song tempo without changing pitch: \
                          the sample plays song BPM / sample BPM times faster.";

fn level(ui: &mut Ui, zone: &mut Zone) {
    grid(ui, "level", |ui| {
        row(ui, "Gain", "Zone level in dB", |ui| {
            ui.add(
                number(&mut zone.gain_db, GAIN_DB)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            );
            ui.add_space(SPACING);
            ui.label(RichText::new("Pan").small().color(palette::TEXT_DIM));
            ui.add(
                number(&mut zone.pan, -1.0..=1.0)
                    .speed(0.01)
                    .custom_formatter(|v, _| pan_text(v))
                    .custom_parser(parse_pan),
            );
        });
        row(
            ui,
            "Velocity",
            "How much velocity scales the level (0% = always full)",
            |ui| percent(ui, &mut zone.velocity),
        );
        row(ui, "Choke", CHOKE_HINT, |ui| {
            ui.add(
                number(&mut zone.choke, CHOKE_GROUPS)
                    .custom_formatter(|v, _| {
                        if v < 0.5 {
                            "off".into()
                        } else {
                            format!("{v:.0}")
                        }
                    })
                    .custom_parser(|s| {
                        if s.trim() == "off" {
                            Some(0.0)
                        } else {
                            s.trim().parse().ok()
                        }
                    }),
            );
        });
    });
}

const CHOKE_HINT: &str = "Zones in the same group cut each other off, like open and closed hats.";

fn time(value: &mut f32) -> DragValue<'_> {
    number(value, ENVELOPE_SECONDS)
        .speed(0.002)
        .max_decimals(3)
        .suffix(" s")
}

fn envelope(ui: &mut Ui, zone: &mut Zone) {
    grid(ui, "envelope", |ui| {
        row(ui, "Attack", "Fade-in time", |ui| {
            ui.add(time(&mut zone.attack));
            ui.add_space(SPACING);
            ui.label(RichText::new("Decay").small().color(palette::TEXT_DIM))
                .on_hover_text("Time to fall to the sustain level; 0 holds full level");
            ui.add(time(&mut zone.decay));
        });
        row(ui, "Sustain", SUSTAIN_HINT, |ui| {
            dimmed(ui, zone.decay <= 0.0, |ui| percent(ui, &mut zone.sustain));
            ui.add_space(SPACING);
            dimmed(ui, zone.mode == Mode::OneShot, |ui| {
                ui.label(RichText::new("Release").small().color(palette::TEXT_DIM))
                    .on_hover_text(RELEASE_HINT);
                ui.add(time(&mut zone.release)).on_hover_text(RELEASE_HINT);
            });
        });
    });
}

const RELEASE_HINT: &str = "Fade-out after the note ends. Only gate zones release; \
                            one-shots play to their end.";

const SUSTAIN_HINT: &str = "Level held after the decay. With a decay of 0 there is no decay \
                            stage and the level stays at full.";

fn pan_text(pan: f64) -> String {
    let percent = (pan * 100.0).round();
    if percent < 0.0 {
        format!("{:.0}L", -percent)
    } else if percent > 0.0 {
        format!("{percent:.0}R")
    } else {
        "C".into()
    }
}

fn parse_pan(text: &str) -> Option<f64> {
    let text = text.trim().to_uppercase();
    if text == "C" {
        return Some(0.0);
    }
    if let Some(left) = text.strip_suffix('L') {
        return left.trim().parse::<f64>().ok().map(|p| -p / 100.0);
    }
    if let Some(right) = text.strip_suffix('R') {
        return right.trim().parse::<f64>().ok().map(|p| p / 100.0);
    }
    text.parse::<f64>().ok()
}
