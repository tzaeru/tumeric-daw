//! The editor: the title with Load kit and Save kit, the zone list and output knobs on the left,
//! the selected zone on the right (file, waveform, settings), and a strip of keys along the
//! bottom.
//!
//! Each frame edits a copy of the kit; when the copy differs it replaces the stored kit and a
//! background load brings the change to the audio thread.
//!
//! The host's song is not marked as changed by kit edits: nih-plug offers no way to tell it.

mod file_browser;
mod keyboard;
mod waveform;
mod zone_list;
mod zone_panel;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nih_plug::prelude::{Editor, ParamSetter};
use nih_plug_egui::{EguiState, create_egui_editor};
use plugin_ui::egui::{self, RichText, Ui, vec2};
use plugin_ui::theme::{self, SPACING, palette};
use plugin_ui::{Knob, Section};
use sampler_core::{Kit, LoadError, LoadedKit, Zone, read_kit_file, write_kit_file};
use song::keys::KeyLayout;
use song::note_name;

use crate::params::SamplerParams;
use crate::shared::Shared;

use file_browser::{FileBrowser, Outcome, Purpose};
use zone_panel::Requests;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1000, 640);
const LIST_WIDTH: f32 = 260.0;
const KEYS_HEIGHT: f32 = 46.0;
const OUTPUT_HEIGHT: f32 = 118.0;
const AUDITION_VELOCITY: u8 = 100;

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(SIZE.0, SIZE.1)
}

/// The editor's own state between frames.
#[derive(Default)]
pub struct EditorState {
    pub selected: usize,
    browser: Option<FileBrowser>,
    /// Folder of the last sample chosen, where the browser opens next.
    last_dir: Option<PathBuf>,
    /// The kit file last loaded or saved, where the kit browsers open next.
    kit_file: Option<PathBuf>,
    /// What the last kit load or save did, shown beside its buttons.
    kit_note: Option<String>,
    /// The file path being typed, kept until Enter.
    file_draft: Option<String>,
    /// The key the editor is playing.
    held_key: Option<u8>,
    /// How the key strip looks, read from the shared preference each time the editor opens.
    key_layout: KeyLayout,
}

/// Whether a zone's file can play, as of the latest load.
#[derive(Clone, Debug, PartialEq)]
pub enum FileState {
    Ready,
    Loading,
    Problem(String),
}

pub fn create(params: Arc<SamplerParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        EditorState::default(),
        |ctx, state| {
            theme::apply(ctx);
            state.key_layout = KeyLayout::load();
        },
        move |ctx, setter, state| {
            draw(ctx, &params, &shared, setter, state);
        },
    )
}

/// What one frame did. A changed kit is already on its way to the audio thread.
pub struct Drawn {
    pub used: egui::Rect,
    pub kit_changed: bool,
}

pub fn draw(
    ctx: &egui::Context,
    params: &SamplerParams,
    shared: &Shared,
    setter: &ParamSetter,
    state: &mut EditorState,
) -> Drawn {
    let stored = params.kit();
    let mut kit = stored.clone();
    let loaded = shared.latest();
    state.selected = state.selected.min(kit.zones.len().saturating_sub(1));

    let mut requests = Requests::default();
    let used = egui::CentralPanel::default()
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Tumeric Sampler")
                        .heading()
                        .color(palette::TITLE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    kit_buttons(ui, &kit, state);
                });
            });
            let main_height = ui.available_height() - KEYS_HEIGHT - SPACING;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(LIST_WIDTH);
                    let list_height = main_height - OUTPUT_HEIGHT - SPACING;
                    Section::new("Zones")
                        .min_size(vec2(LIST_WIDTH, list_height))
                        .show(ui, |ui| {
                            let states: Vec<FileState> = (0..kit.zones.len())
                                .map(|i| file_state(&kit, &loaded, i))
                                .collect();
                            // Less the frame and the title.
                            let inner = list_height - 2.0 * (SPACING + 1.0) - 34.0;
                            zone_list::show(ui, &mut kit, &mut state.selected, &states, inner);
                        });
                    Section::new("Output")
                        .min_size(vec2(LIST_WIDTH, OUTPUT_HEIGHT))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(Knob::new(&params.volume, setter).diameter(32.0))
                                    .on_hover_text("Output level");
                                ui.add(Knob::new(&params.tune, setter).diameter(32.0))
                                    .on_hover_text("Tunes every zone, in semitones");
                            });
                        });
                });
                ui.vertical(|ui| {
                    ui.set_height(main_height);
                    requests = zone_area(ui, &mut kit, &loaded, state);
                });
            });
            let keys_size = vec2(ui.available_width(), KEYS_HEIGHT);
            let pressed = keyboard::show(
                ui,
                &kit,
                (state.selected < kit.zones.len()).then_some(state.selected),
                state.held_key,
                &mut state.key_layout,
                keys_size,
            );
            requests.audition = pressed.or(requests.audition);
            ui.min_rect()
        })
        .inner;

    let outcome = state.browser.as_mut().map(|b| (b.purpose, b.show(ctx)));
    match outcome {
        Some((_, Outcome::Cancelled)) => state.browser = None,
        Some((purpose, Outcome::Chosen(paths))) => {
            match use_chosen(purpose, &paths, &mut kit, state) {
                Ok(()) => state.browser = None,
                // The browser stays open to choose again.
                Err(problem) => {
                    if let Some(browser) = &mut state.browser {
                        browser.error = Some(problem);
                    }
                }
            }
        }
        Some((_, Outcome::Open)) | None => {}
    }

    if requests.audition != state.held_key {
        if let Some(key) = state.held_key {
            shared.audition.release(key);
        }
        if let Some(key) = requests.audition {
            shared.audition.press(key, AUDITION_VELOCITY);
        }
        state.held_key = requests.audition;
    }

    let kit_changed = kit != stored;
    let reload = kit
        .zones
        .get(state.selected)
        .filter(|_| requests.reload)
        .map(|zone| zone.file.clone());
    if kit_changed {
        params.edit_kit(|stored| *stored = kit);
    }
    match reload {
        Some(file) => shared.reload(params, &file),
        None if kit_changed => shared.request_load(params),
        None => {}
    }
    Drawn { used, kit_changed }
}

/// Load kit… and Save kit…, right to left, and what the last of them did.
fn kit_buttons(ui: &mut Ui, kit: &Kit, state: &mut EditorState) {
    let current = state
        .kit_file
        .as_deref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let save = ui
        .add_enabled(!kit.zones.is_empty(), egui::Button::new("Save kit…"))
        .on_hover_text(
            "Save every zone to a kit file; samples in its folder are stored relative to it",
        );
    if save.clicked() {
        let browser = FileBrowser::new(Purpose::SaveKit, &current, state.last_dir.as_deref());
        state.browser = Some(browser);
    }
    let load = ui
        .button("Load kit…")
        .on_hover_text("Replace every zone with a kit file's");
    if load.clicked() {
        let browser = FileBrowser::new(Purpose::LoadKit, &current, state.last_dir.as_deref());
        state.browser = Some(browser);
    }
    if let Some(note) = &state.kit_note {
        ui.label(RichText::new(note).small().color(palette::TEXT_DIM));
    }
}

/// Does what the browser was opened for with the paths it returned. A kit file that cannot be
/// read or written gives the reason.
fn use_chosen(
    purpose: Purpose,
    paths: &[PathBuf],
    kit: &mut Kit,
    state: &mut EditorState,
) -> Result<(), String> {
    let Some(path) = paths.first() else {
        return Ok(());
    };
    let name = file_name(path);
    match purpose {
        Purpose::Samples => {
            state.last_dir = path.parent().map(PathBuf::from);
            assign_files(kit, state.selected, paths);
        }
        Purpose::LoadKit => {
            *kit = read_kit_file(path).map_err(|e| format!("{name}: {e}"))?;
            state.selected = 0;
            state.file_draft = None;
            let zones = match kit.zones.len() {
                1 => "1 zone".to_string(),
                n => format!("{n} zones"),
            };
            state.kit_note = Some(format!("Loaded {name}, {zones}"));
            state.kit_file = Some(path.clone());
        }
        Purpose::SaveKit => {
            write_kit_file(path, kit).map_err(|e| format!("{name}: {e}"))?;
            state.kit_note = Some(format!("Saved {name}"));
            state.kit_file = Some(path.clone());
        }
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// Puts the first file in zone `selected`. Further files go to new zones on the keys above it,
/// one key each, with the zone's settings but their own start, end, loop and tempo.
fn assign_files(kit: &mut Kit, selected: usize, paths: &[PathBuf]) {
    let mut files = paths.iter().map(|p| p.to_string_lossy().into_owned());
    let (Some(zone), Some(first)) = (kit.zones.get_mut(selected), files.next()) else {
        return;
    };
    zone.file = first;
    if paths.len() == 1 {
        return;
    }
    zone.key_lo = zone.root;
    zone.key_hi = zone.root;
    let template = Zone {
        name: String::new(),
        start: 0.0,
        end: None,
        loop_region: None,
        sample_bpm: None,
        ..zone.clone()
    };
    for (offset, file) in files.enumerate() {
        let key = template.root as usize + 1 + offset;
        let Some(key) = u8::try_from(key).ok().filter(|&k| k <= 127) else {
            break;
        };
        let next = Zone {
            file,
            key_lo: key,
            key_hi: key,
            root: key,
            ..template.clone()
        };
        kit.zones.insert(selected + 1 + offset, next);
    }
}

/// The selected zone's panel, or a hint when there is none. Opens the file browser itself and
/// returns the panel's other requests.
fn zone_area(ui: &mut Ui, kit: &mut Kit, loaded: &LoadedKit, state: &mut EditorState) -> Requests {
    let index = state.selected;
    if index >= kit.zones.len() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Add a zone on the left, then choose its sample.")
                    .color(palette::TEXT_DIM),
            );
        });
        return Requests::default();
    }
    let status = file_state(kit, loaded, index);
    let sample = (status == FileState::Ready)
        .then(|| loaded.sample_of(index))
        .flatten()
        .map(|s| s.as_ref());
    let requests = zone_panel::show(ui, &mut kit.zones[index], &status, sample, state);
    if requests.browse {
        let fallback = state.last_dir.clone();
        state.browser = Some(FileBrowser::new(
            Purpose::Samples,
            &kit.zones[index].file,
            fallback.as_deref(),
        ));
    }
    requests
}

fn file_state(kit: &Kit, loaded: &LoadedKit, index: usize) -> FileState {
    let Some(zone) = kit.zones.get(index) else {
        return FileState::Loading;
    };
    match loaded.zones.get(index) {
        Some(done) if done.zone.file == zone.file => match &done.sample {
            Ok(_) => FileState::Ready,
            Err(error) => FileState::Problem(error.to_string()),
        },
        _ if zone.file.is_empty() => FileState::Problem(LoadError::NoFile.to_string()),
        _ => FileState::Loading,
    }
}

/// A note name ("C4", "f#2", "Db3") or a plain key number.
pub fn parse_note(text: &str) -> Option<f64> {
    let text = text.trim();
    if let Ok(key) = text.parse::<u8>() {
        return (key <= 127).then_some(key as f64);
    }
    let mut chars = text.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, octave) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok()?;
    let key = (octave + 1) * 12 + base + shift;
    (0..=127).contains(&key).then_some(key as f64)
}

/// "C2" for one key, "C2–G3" for a range.
pub fn key_range(zone: &Zone) -> String {
    if zone.key_lo == zone.key_hi {
        note_name(zone.key_lo)
    } else {
        format!("{}–{}", note_name(zone.key_lo), note_name(zone.key_hi))
    }
}
