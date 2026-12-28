//! The preset bar: previous/next, a list of factory and user presets, Save, Save As and Init.
//! Files are read and written here, on the editor thread.

use std::path::{Path, PathBuf};

use nih_plug::prelude::ParamSetter;

use crate::egui::{self, Color32, RichText, TextStyle, Ui};
use crate::presets::{self, Library, Preset, PresetParams, UserPreset};
use crate::theme::palette;

/// The preset list's width, unless a narrow editor sets its own with
/// [`list_width`](PresetBar::list_width).
const LIST_WIDTH: f32 = 170.0;
/// The Save As name field at its widest, and at its narrowest when the row is short of room.
/// The list gives up room first, down to its own narrowest.
const NAME_WIDTH: f32 = 140.0;
const MIN_NAME_WIDTH: f32 = 72.0;
const MIN_LIST_WIDTH: f32 = 90.0;

/// The preset bar and what it browses. Keep one as the editor's state, created with the
/// plugin, and draw it with [`ui`](Self::ui) inside a horizontal layout.
pub struct PresetBar {
    /// The plugin's folder name (see [`Library::plugin`]).
    plugin: &'static str,
    factory: Vec<Preset>,
    user: Vec<UserPreset>,
    dir: Option<PathBuf>,
    /// The name being typed for Save As.
    naming: Option<String>,
    status: String,
    list_width: f32,
}

/// One entry of the combined list: factory presets first, then the user's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Factory(usize),
    User(usize),
}

impl PresetBar {
    /// The library's factory presets and the user presets in its user folder.
    pub fn new(library: &Library) -> Self {
        Self::with_dir(library, library.user_dir())
    }

    /// The factory presets only, touching no files: for tests and screenshots.
    pub fn factory_only(library: &Library) -> Self {
        Self::with_dir(library, None)
    }

    /// The library's factory presets and the user presets in `dir`.
    pub fn with_dir(library: &Library, dir: Option<PathBuf>) -> Self {
        let mut bar = Self {
            plugin: library.plugin,
            factory: library.factory_presets(),
            user: Vec::new(),
            dir,
            naming: None,
            status: String::new(),
            list_width: LIST_WIDTH,
        };
        bar.rescan();
        bar
    }

    /// A narrower (or wider) preset list than the usual 170 points, for small editors.
    pub fn list_width(mut self, width: f32) -> Self {
        self.list_width = width;
        self
    }

    pub(crate) fn plugin(&self) -> &'static str {
        self.plugin
    }

    /// Rereads the user folder. Editors do this every time they open.
    pub fn rescan(&mut self) {
        self.user = self
            .dir
            .as_deref()
            .map(presets::load_user)
            .unwrap_or_default();
    }

    fn entries(&self) -> Vec<Entry> {
        (0..self.factory.len())
            .map(Entry::Factory)
            .chain((0..self.user.len()).map(Entry::User))
            .collect()
    }

    fn preset(&self, entry: Entry) -> &Preset {
        match entry {
            Entry::Factory(index) => &self.factory[index],
            Entry::User(index) => &self.user[index].preset,
        }
    }

    /// The loaded preset's entry: a user preset by its file, a factory one by its name.
    fn current(&self, params: &impl PresetParams) -> Option<Entry> {
        let state = params.preset_state();
        let file = state.file();
        if file.is_empty() {
            let name = state.name();
            return self
                .factory
                .iter()
                .position(|preset| preset.name == name)
                .map(Entry::Factory);
        }
        self.user
            .iter()
            .position(|user| user.path.file_name().is_some_and(|f| *f == *file))
            .map(Entry::User)
    }

    fn load(&mut self, entry: Entry, params: &impl PresetParams, setter: &ParamSetter) {
        let preset = self.preset(entry);
        preset.apply(params, setter);
        let file = match entry {
            Entry::Factory(_) => String::new(),
            Entry::User(index) => file_name(&self.user[index].path),
        };
        params.preset_state().set(&preset.name, &file);
        self.status.clear();
    }

    /// Loads the preset `delta` places from the current one, wrapping around.
    pub fn step(&mut self, delta: isize, params: &impl PresetParams, setter: &ParamSetter) {
        let entries = self.entries();
        if entries.is_empty() {
            return;
        }
        let count = entries.len() as isize;
        let next = match self.current(params) {
            Some(entry) => {
                let index = entries.iter().position(|e| *e == entry).unwrap_or(0) as isize;
                (index + delta).rem_euclid(count)
            }
            None if delta < 0 => count - 1,
            None => 0,
        };
        self.load(entries[next as usize], params, setter);
    }

    /// Every parameter to its default.
    pub fn init(&mut self, params: &impl PresetParams, setter: &ParamSetter) {
        Preset::init().apply(params, setter);
        params.preset_state().set(presets::INIT, "");
        self.status.clear();
    }

    /// Overwrites the loaded user preset. A factory preset or Init starts Save As instead, and
    /// so does a file that holds a preset of another name by now.
    pub fn save(&mut self, params: &impl PresetParams) {
        let name = params.preset_state().name();
        match self.current(params) {
            Some(Entry::User(index)) if self.user[index].preset.name == name => {
                let preset = Preset::capture(&name, params);
                self.status = match presets::overwrite_user(&self.user[index].path, &preset) {
                    Ok(()) => format!("Saved {name}"),
                    Err(error) => format!("Could not save: {error}"),
                };
                self.rescan();
            }
            _ => self.naming = Some(name),
        }
    }

    /// Saves the current settings as a user preset called `name`. Another preset whose name
    /// differs only in case or punctuation is kept: this one gets its own file.
    pub fn save_as(&mut self, name: &str, params: &impl PresetParams) {
        let name = name.trim();
        let Some(dir) = self.dir.clone() else {
            self.status = "No preset folder".into();
            return;
        };
        if name.is_empty() {
            self.status = "Give the preset a name".into();
            return;
        }
        let preset = Preset::capture(name, params);
        self.status = match presets::save_user(&dir, &preset) {
            Ok(path) => {
                params.preset_state().set(name, &file_name(&path));
                format!("Saved {name}")
            }
            Err(error) => format!("Could not save: {error}"),
        };
        self.naming = None;
        self.rescan();
    }

    /// Draws the bar on one line.
    pub fn ui(&mut self, ui: &mut Ui, params: &impl PresetParams, setter: &ParamSetter) {
        let current = params.preset_state().name();
        let current_entry = self.current(params);
        if ui.button("◀").on_hover_text("Previous preset").clicked() {
            self.step(-1, params, setter);
        }
        if ui.button("▶").on_hover_text("Next preset").clicked() {
            self.step(1, params, setter);
        }
        // While naming, the list shrinks to leave the name field its full width, OK and Cancel
        // beside it, so narrow editors fit.
        let buttons = button_width(ui, "OK") + button_width(ui, "Cancel");
        let spacing = ui.spacing().item_spacing.x;
        let list_width = match self.naming {
            Some(_) => (ui.available_width() - NAME_WIDTH - buttons - 2.0 * spacing)
                .clamp(MIN_LIST_WIDTH, self.list_width),
            None => self.list_width,
        };
        let mut chosen = None;
        let mut rescan = false;
        let entries = self.entries();
        let (factory, user) = entries.split_at(self.factory.len());
        egui::ComboBox::from_id_salt("preset")
            .selected_text(current.clone())
            .width(list_width)
            .show_ui(ui, |ui| {
                for (heading, entries) in [("Factory", factory), ("User", user)] {
                    if entries.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(heading).small().color(palette::TEXT_DIM));
                    for &entry in entries {
                        let name = &self.preset(entry).name;
                        let selected = current_entry == Some(entry);
                        if ui.selectable_label(selected, name).clicked() {
                            chosen = Some(entry);
                        }
                    }
                }
                if self.dir.is_some() {
                    ui.separator();
                    let hint = "Read the user preset folder again";
                    rescan = ui
                        .button("Rescan user folder")
                        .on_hover_text(hint)
                        .clicked();
                }
            });
        if rescan {
            self.rescan();
        }
        if let Some(entry) = chosen {
            self.load(entry, params, setter);
        }

        match self.naming.take() {
            Some(mut name) => {
                let room = ui.available_width() - buttons - spacing;
                let width = room.clamp(MIN_NAME_WIDTH, NAME_WIDTH);
                let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(width));
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("OK").clicked() || enter {
                    self.save_as(&name, params);
                } else if !ui.button("Cancel").clicked() {
                    self.naming = Some(name);
                }
            }
            None => {
                let save = "Overwrite this user preset, or name a new one";
                if ui.button("Save").on_hover_text(save).clicked() {
                    self.save(params);
                }
                if ui.button("Save As").clicked() {
                    self.naming = Some(current);
                }
                if ui
                    .button("Init")
                    .on_hover_text("Every setting to its default")
                    .clicked()
                {
                    self.init(params, setter);
                }
            }
        }
        if !self.status.is_empty() {
            // Shortened with "…" where the row ends, in small editors; hovering shows it all.
            let status = RichText::new(&self.status).small().color(palette::TEXT_DIM);
            ui.add(egui::Label::new(status).truncate());
        }
    }
}

/// The width of a button labelled `text`, with the gap after it.
fn button_width(ui: &Ui, text: &str) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    galley.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}
