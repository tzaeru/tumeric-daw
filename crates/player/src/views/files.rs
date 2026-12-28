//! File commands (new, open, save, export, export again) and their dialogs: the built-in file
//! chooser and the unsaved-changes question.

use crate::files::{FileChooser, Purpose};
use crate::import::ImportSetup;
use crate::propose;
use crate::recovery::LeftBehind;
use crate::studio::Studio;
use crate::templates;
use eframe::egui::{self, Key};
use song::{SignalKind, Source, TrackId};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Something waiting for the user to confirm discarding unsaved changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Discard {
    NewEmpty,
    NewWithTrack,
    Open,
    /// Open a song from File > Recent.
    OpenRecent(PathBuf),
    /// Import a Live set: choose one, or set up the import of this one (dropped on the window).
    Import(Option<PathBuf>),
    /// Open the song an import has just written.
    OpenImported,
    Quit,
}

#[derive(Default)]
pub struct Dialogs {
    pub chooser: Option<FileChooser>,
    /// The unsaved-changes question on screen.
    asking: Option<Discard>,
    /// Actions that came while a question was open, in order. Each is asked about (or run)
    /// in turn, so none replaces another.
    waiting: VecDeque<Discard>,
    /// What goes ahead once the song, never saved before, has been saved in the chooser.
    after_save: Option<Discard>,
    /// The import dialog, once the set is chosen.
    pub import: Option<ImportSetup>,
    /// The Propose dialog: a pattern being described, or asked for.
    pub propose: Option<propose::Setup>,
    /// The track whose test signal gets the audio file chosen in the chooser.
    pub signal_track: Option<TrackId>,
    /// Songs that crashed sessions left behind, to ask about.
    pub left_behind: Vec<LeftBehind>,
    /// Quitting was confirmed; the app closes the window.
    pub quit: bool,
    last_dir: Option<PathBuf>,
}

impl Dialogs {
    /// The unsaved-changes question on screen.
    pub fn question(&self) -> Option<&Discard> {
        self.asking.as_ref()
    }

    /// Actions waiting for the question on screen to be answered.
    pub fn waiting(&self) -> impl Iterator<Item = &Discard> {
        self.waiting.iter()
    }

    /// Queues `action` unless it is already asked about or waiting.
    fn queue(&mut self, action: Discard) {
        if self.asking.as_ref() != Some(&action) && !self.waiting.contains(&action) {
            self.waiting.push_back(action);
        }
    }
}

fn start_dir(studio: &Studio) -> PathBuf {
    studio
        .views
        .dialogs
        .last_dir
        .clone()
        .or_else(|| {
            let path = studio.session.path.as_ref()?;
            path.parent().map(PathBuf::from)
        })
        .filter(|d| d.is_dir())
        .or_else(music_dir)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `~/Music`, where file dialogs start until a song or folder has been opened.
fn music_dir() -> Option<PathBuf> {
    let dir = crate::files::home()?.join("Music");
    dir.is_dir().then_some(dir)
}

fn song_stem(studio: &Studio) -> String {
    studio
        .session
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| studio.song().name.clone())
}

fn choose(studio: &mut Studio, purpose: Purpose, name: String) {
    let dir = start_dir(studio);
    studio.views.dialogs.chooser = Some(FileChooser::new(purpose, dir, name));
}

/// Chooses a folder, starting in `current` (as typed) or the nearest folder above it that
/// exists.
pub fn choose_folder(studio: &mut Studio, purpose: Purpose, current: &str) {
    let typed = crate::files::resolve(Path::new(""), current, "");
    let dir = std::path::absolute(&typed)
        .unwrap_or(typed)
        .ancestors()
        .find(|dir| dir.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| start_dir(studio));
    studio.views.dialogs.chooser = Some(FileChooser::new(purpose, dir, String::new()));
}

/// Runs `action` now, or after asking when it would lose unsaved changes. While a question
/// is open, it waits its turn.
pub fn guarded(studio: &mut Studio, action: Discard) {
    studio.views.dialogs.queue(action);
    next_question(studio);
}

/// When no question is open, takes the next waiting action and asks about it, or runs it if
/// nothing would be lost (any more).
fn next_question(studio: &mut Studio) {
    if studio.views.dialogs.asking.is_some() || studio.views.dialogs.after_save.is_some() {
        return;
    }
    let Some(action) = studio.views.dialogs.waiting.pop_front() else {
        return;
    };
    if needs_asking(studio, &action) {
        studio.views.dialogs.asking = Some(action);
    } else {
        discard_and(studio, action);
    }
}

/// Whether `action` would lose unsaved changes, or for quitting, a running import or export.
fn needs_asking(studio: &mut Studio, action: &Discard) -> bool {
    let running = studio.import.is_some() || studio.export.is_some();
    studio.unsaved_changes() || (*action == Discard::Quit && running)
}

/// Logs what becomes of an action that will not run.
fn dropped(studio: &mut Studio, action: &Discard) {
    match action {
        Discard::OpenImported => {
            if let Some(import) = &studio.last_import {
                let path = import.song_path.display().to_string();
                studio.log.info(format!(
                    "the imported song was not opened; it is saved as {path}"
                ));
            }
        }
        Discard::Import(Some(set)) => {
            let set = set.display().to_string();
            studio.log.info(format!("{set} was not imported"));
        }
        _ => {}
    }
}

fn discard_and(studio: &mut Studio, action: Discard) {
    match action {
        Discard::NewEmpty => studio.replace_song(templates::empty(), None),
        Discard::NewWithTrack => {
            let instrument = studio.catalog.default_instrument().map(|e| e.plugin_ref());
            studio.replace_song(templates::one_track(instrument.as_ref()), None);
        }
        Discard::Open => choose(studio, Purpose::OpenSong, String::new()),
        Discard::OpenRecent(path) => {
            let result = studio.open(&path);
            if result.is_ok() {
                studio.views.dialogs.last_dir = path.parent().map(PathBuf::from);
            }
            studio.log.failed(result);
        }
        Discard::Import(None) => choose(studio, Purpose::ImportSet, String::new()),
        Discard::Import(Some(set)) => studio.views.dialogs.import = Some(ImportSetup::new(set)),
        Discard::OpenImported => studio.open_imported(),
        Discard::Quit => {
            for action in std::mem::take(&mut studio.views.dialogs.waiting) {
                dropped(studio, &action);
            }
            studio.views.dialogs.quit = true;
        }
    }
}

pub fn new_song(studio: &mut Studio, with_track: bool) {
    let action = if with_track {
        Discard::NewWithTrack
    } else {
        Discard::NewEmpty
    };
    guarded(studio, action);
}

pub fn open(studio: &mut Studio) {
    guarded(studio, Discard::Open);
}

pub fn open_recent(studio: &mut Studio, path: PathBuf) {
    guarded(studio, Discard::OpenRecent(path));
}

/// Asks before quitting when unsaved changes or a running import would be lost; returns
/// whether quitting may go ahead now.
pub fn request_quit(studio: &mut Studio) -> bool {
    if !studio.views.dialogs.quit {
        guarded(studio, Discard::Quit);
    }
    studio.views.dialogs.quit
}

pub fn save(studio: &mut Studio) {
    match studio.session.path.clone() {
        Some(path) => {
            let result = studio.save(&path);
            studio.log.failed(result);
        }
        None => save_as(studio),
    }
}

pub fn save_as(studio: &mut Studio) {
    let name = song_stem(studio);
    choose(studio, Purpose::SaveSong, name);
}

/// File > Export: the dialog starts at the song's last export, when its folder is still there.
pub fn export(studio: &mut Studio) {
    export_to(studio, Purpose::Export(studio.export_settings.format));
}

/// File > Export layers: as [`export`], for the Godot resource of a layered export.
pub fn export_layers(studio: &mut Studio) {
    export_to(studio, Purpose::ExportLayers);
}

fn export_to(studio: &mut Studio, purpose: Purpose) {
    let last = studio.song().last_export.as_ref().map(|last| &last.path);
    if let Some(dir) = last
        .and_then(|path| path.parent())
        .filter(|dir| dir.is_dir())
    {
        let stem = last.and_then(|path| path.file_stem()).unwrap_or_default();
        let name = stem.to_string_lossy().into_owned();
        studio.views.dialogs.chooser = Some(FileChooser::new(purpose, dir.to_path_buf(), name));
    } else {
        let name = song_stem(studio);
        choose(studio, purpose, name);
    }
}

/// File > Export again: to the file of the song's last export, with its settings.
pub fn export_again(studio: &mut Studio) {
    let result = studio.export_again();
    studio.log.failed(result);
}

pub fn choose_signal_file(studio: &mut Studio, track: TrackId) {
    studio.views.dialogs.signal_track = Some(track);
    choose(studio, Purpose::SignalFile, String::new());
}

fn finish(studio: &mut Studio, purpose: Purpose, path: PathBuf) {
    if !purpose.picks_folder() {
        studio.views.dialogs.last_dir = path.parent().map(PathBuf::from);
    }
    let result = match purpose {
        Purpose::ImportSet => {
            studio.views.dialogs.import = Some(ImportSetup::new(path));
            Ok(())
        }
        Purpose::ImportFolder | Purpose::SampleFolder => {
            if let Some(setup) = &mut studio.views.dialogs.import {
                let field = match purpose {
                    Purpose::ImportFolder => &mut setup.out,
                    _ => &mut setup.samples,
                };
                *field = path.display().to_string();
            }
            Ok(())
        }
        Purpose::OpenSong => studio.open(&path),
        Purpose::SaveSong => {
            let result = studio.save(&path);
            match studio.views.dialogs.after_save.take() {
                Some(action) if result.is_ok() => discard_and(studio, action),
                Some(action) => dropped(studio, &action),
                None => {}
            }
            result
        }
        Purpose::Export(_) => studio.start_export(path),
        Purpose::ExportLayers => studio.start_layer_export(path),
        Purpose::SignalFile => {
            if let Some(track) = studio.views.dialogs.signal_track.take() {
                studio.edit(|song| {
                    if let Some(Source::TestSignal(signal)) =
                        song.track_mut(track).map(|t| &mut t.source)
                    {
                        signal.kind = SignalKind::Wav { path };
                    }
                });
            }
            Ok(())
        }
    };
    studio.log.failed(result);
}

/// The question's heading, text and the button that goes ahead without saving. Worked out every
/// frame, as an import may finish or the song be saved while it is open.
fn question_text(studio: &Studio, action: &Discard) -> (&'static str, String, &'static str) {
    let unsaved = studio.session.is_dirty();
    let go_ahead = match action {
        _ if unsaved => "Discard",
        Discard::Quit => "Quit",
        _ => "Continue",
    };
    let also = if unsaved {
        " The song also has changes that are not saved."
    } else {
        ""
    };
    if *action == Discard::Quit && studio.import.is_some() {
        let text = format!(
            "An import is still running; quitting stops it before it has written the song.{also}"
        );
        return ("Import running", text, go_ahead);
    }
    if *action == Discard::Quit
        && let Some(job) = &studio.export
    {
        let name = job.path.file_name().unwrap_or_default().to_string_lossy();
        let text = format!(
            "{name} is still being exported ({}); quitting stops the export and the file is \
             not written.{also}",
            job.progress_text()
        );
        return ("Export running", text, go_ahead);
    }
    let text = match action {
        _ if !unsaved => "Nothing unsaved would be lost now.",
        Discard::OpenImported => {
            "The import has finished, but the song has changes that are not saved. Save them \
             before the imported song opens?"
        }
        _ => "The song has changes that are not saved. Save them first?",
    };
    ("Unsaved changes", text.to_owned(), go_ahead)
}

enum Answer {
    Save,
    /// Go on without saving.
    GoAhead,
    Cancel,
}

/// The unsaved-changes question, if one is open.
fn question(ctx: &egui::Context, studio: &mut Studio) {
    next_question(studio);
    let Some(action) = studio.views.dialogs.asking.clone() else {
        return;
    };
    let (heading, text, go_ahead) = question_text(studio, &action);
    let unsaved = studio.session.is_dirty();
    let mut answer = None;
    egui::Modal::new(egui::Id::new("confirm-discard")).show(ctx, |ui| {
        ui.heading(heading);
        ui.label(text);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let save = egui::Button::new(egui::RichText::new("Save").strong());
            if unsaved && ui.add(save).clicked() {
                answer = Some(Answer::Save);
            }
            if ui.button(go_ahead).clicked() {
                answer = Some(Answer::GoAhead);
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(Answer::Cancel);
            }
        });
    });
    let Some(answer) = answer else { return };
    studio.views.dialogs.asking = None;
    match answer {
        Answer::Save if studio.session.path.is_none() => {
            studio.views.dialogs.after_save = Some(action);
            save_as(studio);
        }
        Answer::Save => {
            save(studio);
            // Not saved: the log says why, and the song stays open.
            if studio.session.is_dirty() {
                dropped(studio, &action);
            } else {
                discard_and(studio, action);
            }
        }
        Answer::GoAhead => discard_and(studio, action),
        Answer::Cancel => dropped(studio, &action),
    }
}

/// Draws whichever dialog is open.
pub fn show(ctx: &egui::Context, studio: &mut Studio) {
    question(ctx, studio);

    let Some(chooser) = studio.views.dialogs.chooser.as_mut() else {
        return;
    };
    let mut done: Option<Option<PathBuf>> = None;
    let mut enter: Option<String> = None;
    let mut entered_by_click = false;
    egui::Modal::new(egui::Id::new("file-chooser")).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading(chooser.purpose.title());
        ui.horizontal(|ui| {
            if ui.button("Up").clicked() {
                enter = Some("..".into());
            }
            ui.label(chooser.dir.display().to_string());
        });
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in &chooser.entries {
                    let label = if entry.is_dir {
                        format!("{}/", entry.name)
                    } else {
                        entry.name.clone()
                    };
                    let selected = !entry.is_dir && chooser.name == entry.name;
                    let response = ui.selectable_label(selected, label);
                    if !response.clicked() {
                        continue;
                    }
                    if std::mem::take(&mut chooser.entered_by_click) && response.double_clicked() {
                        continue;
                    }
                    if entry.is_dir {
                        enter = Some(entry.name.clone());
                        entered_by_click = true;
                        continue;
                    }
                    chooser.name = entry.name.clone();
                    if response.double_clicked()
                        && let Ok(path) = chooser.chosen()
                    {
                        done = Some(Some(path));
                    }
                }
                if chooser.entries.is_empty() {
                    ui.weak(match chooser.purpose.listed_files() {
                        None => "no folders here".to_owned(),
                        Some(files) => format!("no folders or {files} here"),
                    });
                }
            });
        let folder = chooser.purpose.picks_folder();
        ui.horizontal(|ui| {
            ui.label(if folder { "Subfolder" } else { "Name" });
            let mut field = egui::TextEdit::singleline(&mut chooser.name).desired_width(380.0);
            if folder {
                field = field.hint_text("optional; made if it does not exist");
            }
            let mut output = field.show(ui);
            let response = output.response;
            if !chooser.focused {
                // Ready for typing a name over the proposed one.
                response.request_focus();
                let all = egui::text::CCursorRange::select_all(&output.galley);
                output.state.cursor.set_char_range(Some(all));
                output.state.store(ui.ctx(), response.id);
                chooser.focused = true;
            }
            if response.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter))
                && let Ok(path) = chooser.chosen()
            {
                done = Some(Some(path));
            }
        });
        let problem = chooser.chosen().err();
        if let Some(error) = &chooser.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        ui.horizontal(|ui| {
            let ok = if folder {
                "Use this folder"
            } else if chooser.purpose.opens() {
                "Open"
            } else if matches!(chooser.purpose, Purpose::Export(_) | Purpose::ExportLayers) {
                "Export"
            } else {
                "Save"
            };
            if ui
                .add_enabled(problem.is_none(), egui::Button::new(ok))
                .clicked()
                && let Ok(path) = chooser.chosen()
            {
                done = Some(Some(path));
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                done = Some(None);
            }
            if let Some(problem) = &problem {
                ui.weak(problem);
            } else if !chooser.purpose.opens()
                && !folder
                && let Ok(path) = chooser.chosen()
                && path.exists()
            {
                ui.colored_label(egui::Color32::YELLOW, "replaces the existing file");
            }
        });
    });
    if let Some(name) = enter {
        chooser.enter(&name);
        chooser.entered_by_click = entered_by_click;
    }
    match done {
        Some(Some(path)) => {
            let purpose = chooser.purpose;
            studio.views.dialogs.chooser = None;
            finish(studio, purpose, path);
        }
        Some(None) => {
            studio.views.dialogs.chooser = None;
            if let Some(action) = studio.views.dialogs.after_save.take() {
                dropped(studio, &action);
            }
        }
        None => {}
    }
}
