//! The editors' size: a zoom the user picks in the editor's header, on top of the scale the
//! host sets for the screen. The choice is remembered per plugin, for every song and host, in
//! `tumeric-daw/editor-sizes` in the config folder; "Use for every plugin" makes it the size of
//! all of them.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::ParamSetter;
use nih_plug_egui::EguiState;

use crate::egui::{self, Id, RichText, Ui, ViewportCommand, vec2};
use crate::theme::{self, palette};

/// The sizes the menu offers, in percent.
pub const SIZES: [u32; 8] = [50, 75, 100, 125, 150, 200, 300, 400];
const NORMAL: u32 = 100;
/// The line of the file that holds the size of plugins without one of their own.
const EVERY_PLUGIN: &str = "*";
/// How long the header says that a size did not fit.
const NOTE_SECONDS: f64 = 4.0;

/// One editor's size. The window's [`EguiState`] always holds the zoomed size, which is what
/// nih-plug tells the host.
pub struct EditorSize {
    state: Arc<EguiState>,
    /// The layout's size at 100 %, in logical pixels.
    base: (u32, u32),
    plugin: &'static str,
    file: Option<PathBuf>,
    percent: AtomicU32,
}

impl EditorSize {
    /// The size of `plugin`'s editor, whose layout is as large as `state` is now, as chosen in
    /// `file` (kept only in memory for `None`).
    pub fn new(state: Arc<EguiState>, plugin: &'static str, file: Option<PathBuf>) -> Self {
        Self {
            base: state.size(),
            state,
            plugin,
            file,
            percent: AtomicU32::new(NORMAL),
        }
    }

    pub fn percent(&self) -> u32 {
        self.percent.load(Ordering::Relaxed)
    }

    /// The factor for egui.
    pub fn zoom(&self) -> f32 {
        self.percent() as f32 / 100.0
    }

    /// Takes on the remembered size, which another editor may have changed, unless the window
    /// is open. Reads a file: main thread only.
    pub fn recall(&self) {
        if self.state.is_open() {
            return;
        }
        let text = self.file.as_ref().map(std::fs::read_to_string);
        let sizes = Sizes::parse(&text.and_then(Result::ok).unwrap_or_default());
        self.apply(sizes.of(self.plugin));
    }

    /// The window's size at `percent`, in logical pixels.
    fn at(&self, percent: u32) -> (u32, u32) {
        let scaled = |length: u32| (length * percent).div_ceil(100).max(1);
        (scaled(self.base.0), scaled(self.base.1))
    }

    fn apply(&self, percent: u32) {
        self.percent.store(percent, Ordering::Relaxed);
        let (width, height) = self.at(percent);
        if let Some(size) = Arc::into_inner(EguiState::from_size(width, height)) {
            PersistentField::set(&self.state, size);
        }
    }

    /// Resizes the open editor to `percent` and remembers it. Returns false, leaving the editor
    /// as it was, when the host refuses the window's size.
    fn choose(&self, percent: u32, ctx: &egui::Context, setter: &ParamSetter) -> bool {
        let before = self.percent();
        if percent == before {
            return true;
        }
        self.apply(percent);
        // The host asks for the size, which is the new one by now.
        if !setter.raw_context.request_resize() {
            self.apply(before);
            return false;
        }
        let (width, height) = self.at(percent);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(
            width as f32,
            height as f32,
        )));
        // Not `set_zoom_factor`, which scales the next pass's window size by itself.
        ctx.options_mut(|options| options.zoom_factor = self.zoom());
        ctx.request_repaint();
        let _ = self.remember(|sizes| sizes.set(self.plugin, percent));
        true
    }

    /// Makes this editor's size the one of every plugin.
    fn use_for_all(&self) {
        let percent = self.percent();
        let _ = self.remember(|sizes| *sizes = Sizes::all(percent));
    }

    fn remember(&self, change: impl FnOnce(&mut Sizes)) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut sizes = Sizes::parse(&std::fs::read_to_string(file).unwrap_or_default());
        change(&mut sizes);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(file, sizes.to_text())
    }

    /// Prepares a new editor window: its zoom, and the menu's access to this.
    pub(crate) fn install(self: &Arc<Self>, ctx: &egui::Context) {
        ctx.options_mut(|options| {
            options.zoom_factor = self.zoom();
            // egui's own Ctrl and + would zoom without resizing the window.
            options.zoom_with_keyboard = false;
        });
        ctx.data_mut(|data| data.insert_temp(Id::NULL, Handle(self.clone())));
    }
}

/// How the header finds the editor's size in egui's memory.
#[derive(Clone)]
struct Handle(Arc<EditorSize>);

/// When the header last said that a size did not fit, and which.
#[derive(Clone, Copy)]
struct TooLarge {
    percent: u32,
    until: f64,
}

/// The remembered sizes, a line each: the plugin's name (or `*`) and the percent.
#[derive(Debug, Default, PartialEq)]
struct Sizes(Vec<(String, u32)>);

impl Sizes {
    fn all(percent: u32) -> Self {
        Self(vec![(EVERY_PLUGIN.to_owned(), percent)])
    }

    /// Lines that make no sense are left out.
    fn parse(text: &str) -> Self {
        let line = |line: &str| {
            let (name, percent) = line.trim().rsplit_once(' ')?;
            let percent: u32 = percent.parse().ok()?;
            let known = SIZES[0]..=SIZES[SIZES.len() - 1];
            known.contains(&percent).then(|| (name.to_owned(), percent))
        };
        Self(text.lines().filter_map(line).collect())
    }

    fn get(&self, name: &str) -> Option<u32> {
        let found = self.0.iter().find(|(known, _)| known == name);
        found.map(|(_, percent)| *percent)
    }

    fn of(&self, plugin: &str) -> u32 {
        let own = self.get(plugin).or_else(|| self.get(EVERY_PLUGIN));
        own.unwrap_or(NORMAL)
    }

    fn set(&mut self, plugin: &str, percent: u32) {
        self.0.retain(|(known, _)| known != plugin);
        self.0.push((plugin.to_owned(), percent));
    }

    fn to_text(&self) -> String {
        let line = |(name, percent): &(String, u32)| format!("{name} {percent}\n");
        self.0.iter().map(line).collect()
    }
}

/// `tumeric-daw/editor-sizes` in `$XDG_CONFIG_HOME`, else in `~/.config`, else in `%APPDATA%`.
pub fn sizes_file() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = |home: OsString| PathBuf::from(home).join(".config");
    let config = var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(home))
        .or_else(|| var("APPDATA").map(PathBuf::from))?;
    Some(config.join("tumeric-daw/editor-sizes"))
}

/// The size menu for the right end of an editor's header. In a headless editor (tests,
/// screenshots) it shows 100 % and changes nothing. There are no shortcut keys: baseview names
/// keys as on a US keyboard, where other keyboards have + and - elsewhere.
pub fn menu(ui: &mut Ui, setter: &ParamSetter) {
    let ctx = ui.ctx().clone();
    let size = ctx.data(|data| data.get_temp::<Handle>(Id::NULL));
    let size = size.map(|handle| handle.0);
    let percent = size.as_ref().map_or(NORMAL, |size| size.percent());
    let mut chosen = None;
    let mut for_all = false;
    ui.scope(|ui| {
        // Lower than the line's other controls, so that it never makes the line higher.
        ui.spacing_mut().button_padding.y = 1.0;
        egui::ComboBox::from_id_salt("editor-size")
            .selected_text(format!("{percent}%"))
            .width(56.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                ui.spacing_mut().button_padding = theme::BUTTON_PADDING;
                for option in SIZES {
                    let label = format!("{option}%");
                    if ui.selectable_label(option == percent, label).clicked() {
                        chosen = Some(option);
                    }
                }
                ui.separator();
                for_all = ui
                    .button("Use for all")
                    .on_hover_text("Every Tumeric plugin opens at this size from now on")
                    .clicked();
            })
            .response
            .on_hover_text(
                "Editor size, remembered for this plugin. At 100% it follows the screen's \
                 scale, where the host passes that on",
            );
    });
    let Some(size) = size else { return };
    let now = ctx.input(|input| input.time);
    if let Some(percent) = chosen {
        let refused = !size.choose(percent, &ctx, setter);
        let until = if refused { now + NOTE_SECONDS } else { now };
        ctx.data_mut(|data| data.insert_temp(Id::NULL, TooLarge { percent, until }));
    }
    if for_all {
        size.use_for_all();
    }
    let note = ctx.data(|data| data.get_temp::<TooLarge>(Id::NULL));
    if let Some(note) = note.filter(|note| now < note.until) {
        let text = format!("{}% does not fit here", note.percent);
        ui.label(RichText::new(text).small().color(palette::ACCENT_BRIGHT));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditorState;

    /// Sizes are remembered per plugin and for all of them, apart from the song: the state an
    /// editor saves is the same at every size.
    #[test]
    fn sizes_are_remembered_outside_the_song() {
        let folder = std::env::temp_dir().join(format!("editor-sizes-{}", std::process::id()));
        let file = folder.join("sizes");
        let editor = |plugin| {
            let state = EditorState::new((301, 200));
            let size = EditorSize::new(state.egui_state(), plugin, Some(file.clone()));
            size.recall();
            (state, size)
        };
        let saved = |state: &EditorState| {
            PersistentField::map(state, |state: &EguiState| ron::to_string(state).unwrap())
        };

        let (state, size) = editor("one");
        assert_eq!(state.egui_state().size(), (301, 200));
        let normal = saved(&state);
        size.remember(|sizes| sizes.set("one", 150)).unwrap();
        size.recall();
        assert_eq!(state.egui_state().size(), (452, 300));
        assert_eq!(size.zoom(), 1.5);
        assert_eq!(saved(&state), normal);
        assert_eq!(editor("two").1.percent(), 100);

        size.use_for_all();
        assert_eq!(editor("two").1.percent(), 150);
        size.remember(|sizes| sizes.set("two", 75)).unwrap();
        assert_eq!(editor("two").1.percent(), 75);
        assert_eq!(editor("one").1.percent(), 150);

        std::fs::write(&file, "one 9000\nnonsense\n* 200\n").unwrap();
        assert_eq!(editor("one").1.percent(), 200);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
