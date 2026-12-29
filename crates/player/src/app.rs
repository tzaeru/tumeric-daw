//! The eframe application: window layout, global shortcuts, the computer-keyboard piano,
//! MIDI, and the per-frame engine service.

use crate::automation::{Request, Runner};
use crate::config::InterfaceSize;
use crate::keys::qwerty_note;
use crate::midi::{Changes, MidiInput, MidiNote};
use crate::playback::PlayMode;
use crate::review::Review;
use crate::studio::{LogLevel, NoteSource, Studio};
use crate::views::{self, Area, BottomTab, Focus};
use audio_out::{AudioOutput, AudioState, MasterGain};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use std::time::{Duration, Instant};

pub struct PlayerApp {
    pub studio: Studio,
    audio: Option<AudioOutput>,
    audio_status: String,
    audio_state: AudioState,
    gain: MasterGain,
    midi: Option<MidiInput>,
    midi_ports: Vec<String>,
    last_frame: Instant,
    title: String,
    script: Option<Runner>,
    /// Not in scripted runs, which keep to the usual size.
    size: Option<InterfaceSize>,
    review: Option<Review>,
    shut_down: bool,
}

impl PlayerApp {
    /// `script`, if any, plays its input into the window, for automated runs; `review` walks
    /// through the interface.
    pub fn new(
        studio: Studio,
        audio: AudioOutput,
        gain: MasterGain,
        script: Option<Runner>,
        review: Option<Review>,
        ctx: &egui::Context,
    ) -> Self {
        let size = match script {
            Some(_) => None,
            None => InterfaceSize::restore(ctx),
        };
        let mut app = Self {
            audio_status: audio.description.clone(),
            audio_state: AudioState::Running,
            studio,
            audio: Some(audio),
            gain,
            midi: None,
            midi_ports: Vec::new(),
            last_frame: Instant::now(),
            title: String::new(),
            script,
            size,
            review,
            shut_down: false,
        };
        if let Some(review) = &mut app.review {
            let started = review.go_to(review.index(), &mut app.studio);
            app.studio.log.failed(started);
        }
        app.connect_midi(ctx);
        app
    }

    fn connect_midi(&mut self, ctx: &egui::Context) {
        self.studio.release(NoteSource::Midi);
        self.midi = None;
        let ctx = ctx.clone();
        match MidiInput::connect_all(move || ctx.request_repaint()) {
            Ok(midi) => {
                self.midi_ports = midi.ports();
                if !self.midi_ports.is_empty() {
                    let ports = self.midi_ports.join(", ");
                    self.studio.log.info(format!("MIDI input: {ports}"));
                }
                self.midi = Some(midi);
            }
            Err(e) => {
                self.midi_ports.clear();
                self.studio.log.info(format!("no MIDI input: {e}"));
            }
        }
    }

    fn drain_midi(&mut self) {
        let Some(midi) = &mut self.midi else { return };
        let (played, changes) = midi.poll();
        for note in played {
            match note {
                MidiNote::On { key, velocity } => {
                    self.studio.note_on(NoteSource::Midi, key, velocity)
                }
                MidiNote::Off { key } => self.studio.note_off(NoteSource::Midi, key),
                MidiNote::AllOff => self.studio.release(NoteSource::Midi),
            }
        }
        if changes != Changes::default() {
            self.midi_ports = midi.ports();
        }
        let log = &mut self.studio.log;
        for name in changes.unplugged {
            log.warn(format!("the MIDI keyboard {name} is gone"));
        }
        for name in changes.plugged_in {
            log.info(format!("MIDI input: {name}"));
        }
    }

    fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        // Plugins go back to the main thread while the audio still runs; then the audio
        // (and with it the engine) stops before the handle is dropped.
        self.studio.shut_down(Duration::from_secs(1));
        self.audio = None;
    }
}

impl Drop for PlayerApp {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn shortcut(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
}

/// Shortcuts that work everywhere, except under a dialog, which has the keys to itself. While
/// typing, Space, the piano keys and undo belong to the text field. Public for interaction tests.
pub fn global_shortcuts(ctx: &egui::Context, studio: &mut Studio) {
    if shortcut(ctx, Modifiers::COMMAND, Key::Q) && views::files::request_quit(studio) {
        studio.views.dialogs.quit = true;
    }
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        return;
    }
    if shortcut(ctx, Modifiers::NONE, Key::F1) {
        studio.views.show_help = !studio.views.show_help;
    }
    let shift_command = Modifiers::COMMAND | Modifiers::SHIFT;
    if shortcut(ctx, shift_command, Key::S) {
        views::files::save_as(studio);
    } else if shortcut(ctx, Modifiers::COMMAND, Key::S) {
        views::files::save(studio);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::O) {
        views::files::open(studio);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::N) {
        views::files::new_song(studio, true);
    }
    // Ctrl+E also matches Ctrl+Shift+E, so the latter goes first.
    if shortcut(ctx, shift_command, Key::E) {
        if studio.export.is_none() && studio.song().last_export.is_some() {
            views::files::export_again(studio);
        }
    } else if shortcut(ctx, Modifiers::COMMAND, Key::E) && studio.export.is_none() {
        views::files::export(studio);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::P) {
        let mode = match studio.playback.mode {
            PlayMode::Song => PlayMode::Pattern,
            PlayMode::Pattern => PlayMode::Song,
        };
        studio.set_mode(mode);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::R) {
        let armed = !studio.recording;
        studio.set_recording(armed);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::L) {
        let enabled = !studio.loop_enabled;
        studio.set_loop_enabled(enabled);
    }
    if shortcut(ctx, Modifiers::COMMAND, Key::B) {
        let bypassed = !studio.chain_bypassed();
        studio.set_chain_bypassed(bypassed);
    }
    if views::keys_taken(ctx) {
        return;
    }
    if shortcut(ctx, shift_command, Key::Z) || shortcut(ctx, Modifiers::COMMAND, Key::Y) {
        studio.redo();
    } else if shortcut(ctx, Modifiers::COMMAND, Key::Z) {
        studio.undo();
    }
    if shortcut(ctx, Modifiers::NONE, Key::Space) {
        studio.toggle_play();
    }
    if shortcut(ctx, Modifiers::NONE, Key::Home) {
        studio.seek(0);
    }
    // Held keys would be let go an octave away from where they sound.
    if shortcut(ctx, Modifiers::NONE, Key::PageUp) {
        studio.release(NoteSource::Keyboard);
        studio.octave = (studio.octave + 1).min(8);
    }
    if shortcut(ctx, Modifiers::NONE, Key::PageDown) {
        studio.release(NoteSource::Keyboard);
        studio.octave = (studio.octave - 1).max(0);
    }
    if studio.views.focus == Focus::Arrangement
        && !ctx.input(|i| i.pointer.any_down())
        && let Some(index) = studio.sel.clip
        && (shortcut(ctx, Modifiers::NONE, Key::Delete)
            || shortcut(ctx, Modifiers::NONE, Key::Backspace))
    {
        studio.remove_clip(index);
    }
}

/// The two letter rows as a piano, by physical key position. Typing in a text field and
/// keys with Ctrl, Alt or Cmd do not play.
fn computer_keyboard(ctx: &egui::Context, studio: &mut Studio) {
    let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
    if !focused || views::keys_taken(ctx) {
        studio.release(NoteSource::Keyboard);
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        let egui::Event::Key {
            key,
            physical_key,
            pressed,
            repeat,
            modifiers,
        } = event
        else {
            continue;
        };
        // A key let go ends its note even when a modifier has come down meanwhile.
        if repeat || (pressed && (modifiers.command || modifiers.alt || modifiers.ctrl)) {
            continue;
        }
        let Some(note) = qwerty_note(physical_key.unwrap_or(key), studio.octave) else {
            continue;
        };
        if pressed {
            if !studio.holds(NoteSource::Keyboard, note) {
                let velocity = studio.velocity;
                studio.note_on(NoteSource::Keyboard, note, velocity);
            }
        } else {
            studio.note_off(NoteSource::Keyboard, note);
        }
    }
}

fn status_bar(ui: &mut egui::Ui, studio: &mut Studio, audio: &AudioInfo) {
    ui.horizontal(|ui| {
        if let Some(job) = &studio.export {
            ui.spinner();
            let name = job.path.file_name().unwrap_or_default().to_string_lossy();
            ui.label(format!("exporting {name}"))
                .on_hover_text(job.path.display().to_string());
            let fraction = job.progress.fraction().unwrap_or(0.0);
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(110.0)
                    .text(job.progress_text()),
            );
            ui.separator();
        }
        if let Some(job) = &studio.import {
            ui.spinner();
            ui.label(format!("importing {}", job.request.set.display()));
            ui.separator();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = match audio.state {
                AudioState::Running => ui.visuals().weak_text_color(),
                AudioState::Recovering => egui::Color32::YELLOW,
                AudioState::Lost => egui::Color32::LIGHT_RED,
            };
            let label = egui::Label::new(egui::RichText::new(audio.status).color(color))
                .sense(egui::Sense::click());
            if ui
                .add(label)
                .on_hover_text(format!(
                    "{}\nClick to restart the audio output",
                    audio.device
                ))
                .clicked()
            {
                studio.views.restart_audio = true;
            }
            ui.separator();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                message_and_hint(ui, studio);
            });
        });
    });
}

/// The latest message, and what the mouse and keys do in the focused editor where there is
/// room for both.
fn message_and_hint(ui: &mut egui::Ui, studio: &mut Studio) {
    let hint = match studio.views.focus {
        Focus::Roll if studio.views.bottom != views::BottomTab::Pattern => "F1: all keys",
        Focus::Arrangement => {
            "Arrangement: double-click makes a pattern, drag a clip to move it, its right edge \
             to repeat it, right-click removes it. F1: all keys"
        }
        Focus::Roll => {
            "Piano roll: click draws a note, drag its right edge to resize, right-click erases, \
             Shift-drag selects. F1: all keys"
        }
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |ui: &egui::Ui, text: &str| {
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE);
        galley.size().x
    };
    let message = studio.log.status().filter(|entry| {
        entry.time.elapsed() < Duration::from_secs(20) || entry.level > LogLevel::Info
    });
    let room = ui.available_width();
    let mut taken = 0.0;
    if let Some(entry) = message {
        taken = width(ui, &entry.text) + 24.0;
        let color = log_color(entry.level, ui.visuals().text_color());
        let label = egui::Label::new(egui::RichText::new(&entry.text).color(color))
            .truncate()
            .sense(egui::Sense::click());
        if ui.add(label).clicked() {
            studio.views.show_log = true;
        }
    }
    if taken == 0.0 || taken + width(ui, hint) <= room {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(hint).weak()).truncate());
        });
    }
}

/// The colour of a message at `level`, with `info` for plain information.
fn log_color(level: LogLevel, info: egui::Color32) -> egui::Color32 {
    match level {
        LogLevel::Info => info,
        LogLevel::Warning => egui::Color32::YELLOW,
        LogLevel::Error => egui::Color32::LIGHT_RED,
    }
}

fn log_window(ctx: &egui::Context, studio: &mut Studio) {
    let mut open = studio.views.show_log;
    egui::Window::new("Messages")
        .open(&mut open)
        .default_width(560.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for entry in studio.log.entries() {
                        let color = log_color(entry.level, ui.visuals().text_color());
                        ui.colored_label(color, &entry.text);
                    }
                });
        });
    studio.views.show_log = open;
}

fn window_title(studio: &Studio) -> String {
    let name = studio
        .session
        .path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| studio.song().name.clone());
    let dirty = if studio.session.is_dirty() { " *" } else { "" };
    format!("Music Maker - {name}{dirty}")
}

/// Height a song just opened leaves the pattern editor, in a small window too.
const EDITOR_ROOM: f32 = 400.0;

/// What the window shows about the audio output.
pub struct AudioInfo<'a> {
    pub device: &'a str,
    pub status: &'a str,
    pub state: AudioState,
}

/// Lays out every view. Public for interaction tests.
pub fn layout(ui: &mut egui::Ui, studio: &mut Studio, audio: &AudioInfo, midi: &[String]) {
    let devices = views::transport::DeviceStatus {
        audio: audio.device,
        midi,
    };
    views::effect_moves::escape(ui.ctx(), studio);
    let mut areas = std::mem::take(&mut studio.views.areas);
    areas.clear();
    let menu = egui::Panel::top("menu").show(ui, |ui| {
        views::transport::menu_bar(ui, studio, &devices);
    });
    areas.push((Area::Menu, menu.response.rect));
    let transport = egui::Panel::top("transport").show(ui, |ui| {
        ui.add_space(2.0);
        views::transport::transport_bar(ui, studio);
        ui.add_space(2.0);
    });
    areas.push((Area::Transport, transport.response.rect));
    egui::Panel::bottom("status").show(ui, |ui| status_bar(ui, studio, audio));
    let tracks = egui::Panel::left("tracks")
        .resizable(true)
        .default_size(270.0)
        .size_range(220.0..=420.0)
        .show(ui, |ui| {
            keep_width(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("tracks-scroll")
                    .show(ui, |ui| views::tracks::show(ui, studio));
            });
        });
    areas.push((Area::Tracks, tracks.response.rect));
    let plugin = egui::Panel::right("plugin")
        .resizable(true)
        .default_size(330.0)
        .size_range(260.0..=560.0)
        .show(ui, |ui| {
            keep_width(ui, |ui| views::plugin_panel::show(ui, studio));
        });
    areas.push((Area::Plugin, plugin.response.rect));
    egui::CentralPanel::default().show(ui, |ui| {
        let mut arrangement = egui::Panel::top("arrangement")
            .resizable(true)
            .default_size(230.0)
            .size_range(110.0..=600.0)
            .frame(egui::Frame::NONE);
        // Grown to show every track of a song just opened, leaving room for the editor below.
        if let Some(height) = studio.views.arrangement.height_request.take() {
            let room = ui.available_height();
            let most = (room * 0.6).min(room - EDITOR_ROOM).clamp(230.0, 600.0);
            arrangement = arrangement.exact_size(height.clamp(110.0, most));
        }
        let shown = arrangement.show(ui, |ui| views::arrangement::show(ui, studio));
        areas.push((Area::Arrangement, shown.response.rect));
        areas.push((Area::Editor, ui.available_rect_before_wrap()));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let tab = &mut studio.views.bottom;
            ui.selectable_value(
                tab,
                BottomTab::Pattern,
                egui::RichText::new("Pattern editor").strong(),
            );
            ui.selectable_value(
                tab,
                BottomTab::Wiring,
                egui::RichText::new("Wiring").strong(),
            );
            ui.selectable_value(
                tab,
                BottomTab::Bench,
                egui::RichText::new("Effect bench").strong(),
            );
        });
        ui.separator();
        match studio.views.bottom {
            BottomTab::Pattern => views::piano_roll::show(ui, studio),
            BottomTab::Wiring => views::wiring::show(ui, studio),
            BottomTab::Bench => views::test_bench::show(ui, studio),
        }
    });
    studio.views.areas = areas;
    // After every view has offered its drop targets.
    views::effect_moves::finish(ui.ctx(), studio);
    // Before the file chooser, so the Enter that picks a set does not also start its import.
    views::import::setup_dialog(ui.ctx(), studio);
    views::propose::dialog(ui.ctx(), studio);
    views::files::show(ui.ctx(), studio);
    views::import::report_window(ui.ctx(), studio);
    log_window(ui.ctx(), studio);
    views::help::window(ui.ctx(), &mut studio.views.show_help);
    views::import::dropped_files(ui.ctx(), studio);
    views::recovery::dialog(ui.ctx(), studio);
}

/// A side panel's contents. Whatever they are, the panel keeps the width it was given: egui
/// widens one for good to fit a row that is too wide, and moves everything beside it.
fn keep_width(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let room = ui.available_rect_before_wrap();
    contents(&mut ui.new_child(egui::UiBuilder::new().max_rect(room)));
    ui.advance_cursor_after_rect(room);
}

/// Between frames while something moves.
const FRAME: Duration = Duration::from_millis(16);
/// Between frames while nothing does: only the plugins' and the audio device's messages wait.
const STILL_FRAME: Duration = Duration::from_millis(100);

impl eframe::App for PlayerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let seconds = (now - self.last_frame).as_secs_f32().min(0.5);
        self.last_frame = now;
        self.drain_midi();
        self.studio.sync_engine();
        self.studio.poll(seconds);
        if let Some(audio) = &mut self.audio {
            if std::mem::take(&mut self.studio.views.restart_audio) {
                audio.restart("restarted from the player");
            }
            audio.poll();
            let status = audio.status();
            self.audio_state = status.state;
            self.audio_status = status.to_string();
        }
        if std::mem::take(&mut self.studio.views.reconnect_midi) {
            self.connect_midi(ctx);
        }
        // Input, MIDI notes included, draws the next frame at once, whatever this says.
        let still = self.script.is_none() && self.studio.is_still();
        let next = if still { STILL_FRAME } else { FRAME };
        // egui takes a frame's time off, rather early than late. With nothing left the window is
        // due at once, and on Wayland, where it has to wait for the screen, eframe then polls
        // without a pause: a whole core.
        let early = Duration::try_from_secs_f32(ctx.input(|i| i.predicted_dt));
        ctx.request_repaint_after(next + early.unwrap_or_default());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested())
            && !self.shut_down
            && !views::files::request_quit(&mut self.studio)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        global_shortcuts(&ctx, &mut self.studio);
        computer_keyboard(&ctx, &mut self.studio);
        let device = self.audio.as_ref().map_or("", |a| a.description.as_str());
        let audio = AudioInfo {
            device,
            status: &self.audio_status,
            state: self.audio_state,
        };
        layout(ui, &mut self.studio, &audio, &self.midi_ports);

        if let Some(review) = &mut self.review {
            views::review::show(&ctx, review, &mut self.studio);
            if review.closed {
                self.review = None;
            }
        }

        // A gesture (one undo step) lasts while a mouse button is held.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.studio.end_gesture();
        }
        self.studio.sync_engine();
        self.gain.set_db(self.studio.views.master_db);
        if let Some(size) = &mut self.size {
            size.keep(&ctx);
        }
        let title = window_title(&self.studio);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if self.studio.views.dialogs.quit {
            self.shutdown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let Some(script) = &mut self.script else {
            return;
        };
        for request in script.feed(raw_input) {
            match request {
                Request::State(label) => {
                    println!(
                        "STATE {label} audio={:?} {}",
                        self.audio_status,
                        self.studio.describe()
                    );
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                }
                Request::Quit => {
                    self.studio.session.mark_saved_quietly();
                    self.studio.views.dialogs.quit = true;
                }
            }
        }
    }

    fn on_exit(&mut self) {
        self.shutdown();
    }
}
