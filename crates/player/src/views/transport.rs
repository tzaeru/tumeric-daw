//! The menu bar and the transport: play/stop, song or pattern mode, loop, tempo, position,
//! the master level and the monitor volume.

use super::{colors, db_text, draw_meter, files, toggle};
use crate::edit::{tracks, wiring};
use crate::export::ExportSettings;
use crate::playback::PlayMode;
use crate::studio::Studio;
use crate::views::signal::default_signal;
use eframe::egui::containers::menu::{MenuConfig, SubMenuButton};
use eframe::egui::{self, PopupCloseBehavior, RichText, Vec2};
use engine::offline::LoopExport;
use export_file::ExportFormat;

/// What the app shows about its audio and MIDI connections.
pub struct DeviceStatus<'a> {
    pub audio: &'a str,
    pub midi: &'a [String],
}

pub fn menu_bar(ui: &mut egui::Ui, studio: &mut Studio, devices: &DeviceStatus) {
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            if ui.button("New empty song").clicked() {
                files::new_song(studio, false);
            }
            if ui.button("New song with one track    Ctrl+N").clicked() {
                files::new_song(studio, true);
            }
            if ui.button("Open...    Ctrl+O").clicked() {
                files::open(studio);
            }
            SubMenuButton::new("Recent").ui(ui, |ui| recent_menu(ui, studio));
            if ui
                .add_enabled(
                    studio.import.is_none(),
                    egui::Button::new("Import Ableton Live set..."),
                )
                .on_hover_text("Or drop a .als file on the window")
                .clicked()
            {
                super::import::import(studio);
            }
            if ui
                .add_enabled(
                    studio.has_import_report(),
                    egui::Button::new("Import report"),
                )
                .on_hover_text("What the import that made this song approximated or left out")
                .on_disabled_hover_text("Songs imported from Ableton Live sets have one")
                .clicked()
            {
                studio.show_import_report();
            }
            ui.separator();
            if ui.button("Save    Ctrl+S").clicked() {
                files::save(studio);
            }
            if ui.button("Save as...    Ctrl+Shift+S").clicked() {
                files::save_as(studio);
            }
            let format = studio.export_settings.format;
            let export = format!("Export {}...    Ctrl+E", format.extension().to_uppercase());
            if ui
                .add_enabled(studio.export.is_none(), egui::Button::new(export))
                .on_hover_text(format.label())
                .clicked()
            {
                files::export(studio);
            }
            if ui
                .add_enabled(
                    studio.export.is_none(),
                    egui::Button::new("Export layers..."),
                )
                .on_hover_text(
                    "For adaptive music in a game: a file per track layer (the track panel's \
                     Layer) and the Godot resource that plays them in step, which the game \
                     fades layer by layer. Into a folder of a Godot project, in the export \
                     format",
                )
                .clicked()
            {
                files::export_layers(studio);
            }
            export_again_button(ui, studio);
            // Stays open while the format, quality, rate and loop are set.
            let keep_open =
                MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
            SubMenuButton::new("Export format")
                .config(keep_open)
                .ui(ui, |ui| export_format_menu(ui, studio));
            ui.separator();
            if ui.button("Quit    Ctrl+Q").clicked() && files::request_quit(studio) {
                studio.views.dialogs.quit = true;
            }
        });
        ui.menu_button("Edit", |ui| {
            let undo = history_text("Undo", studio.session.undo_label(), "Ctrl+Z");
            if ui
                .add_enabled(studio.can_undo(), egui::Button::new(undo))
                .clicked()
            {
                studio.undo();
            }
            let redo = history_text("Redo", studio.session.redo_label(), "Ctrl+Shift+Z");
            if ui
                .add_enabled(studio.can_redo(), egui::Button::new(redo))
                .clicked()
            {
                studio.redo();
            }
        });
        ui.menu_button("Track", |ui| {
            add_track_menu(ui, studio);
            ui.separator();
            let selected = studio.selected_track().map(|t| (t.id, t.name.clone()));
            let label = match &selected {
                Some((_, name)) => format!("Remove {name}"),
                None => "Remove track".to_owned(),
            };
            if ui
                .add_enabled(selected.is_some(), egui::Button::new(label))
                .clicked()
                && let Some((track, _)) = selected
            {
                studio.remove_track(track);
            }
        });
        ui.menu_button("Plugins", |ui| {
            if ui.button("Rescan plugin folders").clicked() {
                studio.catalog = crate::catalog::Catalog::scan(&studio.plugin_dirs);
                let count = studio.catalog.entries.len();
                studio.log.info(format!("found {count} plugins"));
            }
            ui.separator();
            ui.label(RichText::new("Searched folders").weak());
            for dir in &studio.catalog.dirs {
                ui.label(dir.display().to_string());
            }
            for error in &studio.catalog.errors {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
        });
        ui.menu_button("Devices", |ui| {
            ui.label(format!("Audio: {}", devices.audio));
            if devices.midi.is_empty() {
                ui.label("MIDI: no input devices");
            }
            for port in devices.midi {
                ui.label(format!("MIDI: {port}"));
            }
            if ui.button("Restart audio output").clicked() {
                studio.views.restart_audio = true;
            }
            if ui.button("Reconnect MIDI inputs").clicked() {
                studio.views.reconnect_midi = true;
            }
        });
        ui.menu_button("View", |ui| {
            ui.checkbox(&mut studio.views.show_log, "Message log");
            ui.menu_button("Interface size", interface_size_menu)
                .response
                .on_hover_text("Everything larger or smaller (Ctrl and + or -); remembered");
        });
        ui.menu_button("Help", |ui| {
            if ui.button("Keys and mouse    F1").clicked() {
                studio.views.show_help = true;
            }
        });
    });
}

/// View > Interface size: egui's zoom, on top of the screen's own scale.
fn interface_size_menu(ui: &mut egui::Ui) {
    let now = (ui.ctx().zoom_factor() * 100.0).round() as u32;
    for percent in crate::config::INTERFACE_SIZES {
        if ui.radio(percent == now, format!("{percent}%")).clicked() {
            ui.ctx().set_zoom_factor(percent as f32 / 100.0);
        }
    }
}

/// File > Recent: the songs opened or saved lately, newest first.
fn recent_menu(ui: &mut egui::Ui, studio: &mut Studio) {
    let paths = studio.recent.paths().to_vec();
    if paths.is_empty() {
        ui.weak("No songs opened yet");
        return;
    }
    let labels = crate::recent::labels(&paths);
    for (path, label) in paths.into_iter().zip(labels) {
        let found = path.is_file();
        let shown = path.display().to_string();
        let clicked = ui
            .add_enabled(found, egui::Button::new(label))
            .on_hover_text(&shown)
            .on_disabled_hover_text(format!("not found: {shown}"))
            .clicked();
        if clicked {
            files::open_recent(studio, path);
        }
    }
    ui.separator();
    if ui.button("Clear list").clicked()
        && let Err(e) = studio.recent.clear()
    {
        studio
            .log
            .warn(format!("could not clear the recent songs list: {e}"));
    }
}

/// "Undo    Ctrl+Z", naming the step when it is plugin parameters.
fn history_text(verb: &str, label: Option<&str>, keys: &str) -> String {
    match label {
        Some(label) => format!("{verb} {label}    {keys}"),
        None => format!("{verb}    {keys}"),
    }
}

/// Record and its quantize switch. Record's hover says where notes go, or why none would.
fn record_controls(ui: &mut egui::Ui, studio: &mut Studio) {
    ui.separator();
    let mut armed = studio.recording;
    let text = RichText::new("⏺ Rec").color(if armed {
        colors::RECORD
    } else {
        ui.visuals().text_color()
    });
    let hover = match (studio.why_not_recording(), studio.pattern()) {
        (Some(why), _) => why,
        (None, Some(pattern)) => format!(
            "Record what you play into \"{}\" while the song or pattern plays; each take is \
             one undo step (Ctrl+R)",
            pattern.name
        ),
        (None, None) => String::new(),
    };
    if toggle(ui, &mut armed, text).on_hover_text(hover).changed() {
        studio.set_recording(armed);
    }
    let step = studio.views.roll.snap.label();
    toggle(ui, &mut studio.record_quantize, format!("Q {step}")).on_hover_text(format!(
        "Quantize: recorded notes start on the piano roll's grid ({step}); their lengths \
             stay as played"
    ));
}

/// File > Export again: the song's last export, repeated; its file and settings on hover.
fn export_again_button(ui: &mut egui::Ui, studio: &mut Studio) {
    let last = studio.song().last_export.as_ref();
    let hover = last.map_or_else(String::new, |last| {
        let settings = ExportSettings::of(last).label();
        format!("{}\n{settings}", last.path.display())
    });
    let why_not = match last {
        None => "The song has not been exported yet: Export... once, and this repeats it",
        Some(_) => "An export is running",
    };
    let enabled = last.is_some() && studio.export.is_none();
    if ui
        .add_enabled(enabled, egui::Button::new("Export again    Ctrl+Shift+E"))
        .on_hover_text(hover)
        .on_disabled_hover_text(why_not)
        .clicked()
    {
        files::export_again(studio);
    }
}

/// File > Export format: the kind of file and its quality, the sample rate, and the loop.
fn export_format_menu(ui: &mut egui::Ui, studio: &mut Studio) {
    let settings = &mut studio.export_settings;
    for format in ExportFormat::ALL {
        let chosen = settings.format.same_kind(format);
        let radio = ui
            .radio(chosen, format.kind_label())
            .on_hover_text(format.hint());
        if radio.clicked() && !chosen {
            settings.format = format;
        }
    }
    match &mut settings.format {
        ExportFormat::Vorbis { quality } => {
            ui.add(egui::Slider::new(quality, 0..=10).text("quality"))
                .on_hover_text("6 averages about 190 kbit/s; higher is better and larger");
        }
        ExportFormat::Mp3 { vbr } => {
            ui.add(egui::Slider::new(vbr, 0..=9).prefix("V").text("VBR level"))
                .on_hover_text("V0 is best, about 245 kbit/s; V2 averages about 190 kbit/s");
        }
        ExportFormat::Wav(_) => {}
    }
    ui.separator();
    for rate in [44_100, 48_000] {
        ui.radio_value(&mut settings.sample_rate, rate, format!("{rate} Hz"));
    }
    ui.separator();
    ui.label(RichText::new("Loop").weak());
    let hints = [
        (LoopExport::Off, "The whole song and its tail"),
        (
            LoopExport::Loop,
            "One seamless pass of the loop region (or of the song, rounded up to a bar), with \
             its tails wrapped round to its start",
        ),
        (
            LoopExport::IntroAndLoop,
            "The song up to the loop region, then one seamless pass of it, which repeats",
        ),
    ];
    for (mode, hint) in hints {
        ui.radio_value(&mut settings.looping, mode, mode.label())
            .on_hover_text(hint);
    }
    let note = match settings.format {
        _ if settings.looping == LoopExport::Off => None,
        ExportFormat::Wav(_) => Some("Godot reads the loop points from the file"),
        _ => Some(
            "In a Godot project the loop is set in the file's .import; elsewhere Godot needs \
             Loop switched on, and the Offset the log gives",
        ),
    };
    if let Some(note) = note {
        ui.label(RichText::new(note).weak().small());
    }
}

/// Entries for adding tracks, shared by the Track menu and the arrangement.
pub fn add_track_menu(ui: &mut egui::Ui, studio: &mut Studio) {
    let instruments: Vec<_> = studio
        .catalog
        .instruments()
        .map(|e| e.plugin_ref())
        .collect();
    ui.menu_button("Add instrument track", |ui| {
        if instruments.is_empty() {
            ui.label("No instrument plugins found");
        }
        for plugin in instruments {
            if ui.button(&plugin.name).clicked() {
                let track = studio.edit(|song| tracks::add_instrument_track(song, &plugin));
                studio.select_track(track);
            }
        }
    });
    let bus = ui.button("Add bus").on_hover_text(
        "A track without a sound of its own: others send theirs through its effects",
    );
    if bus.clicked() {
        let track = studio.edit(wiring::add_bus);
        studio.select_track(track);
    }
    let notes = ui
        .button("Add notes track")
        .on_hover_text("A track without an instrument: its notes play those of other tracks");
    if notes.clicked() {
        let track = studio.edit(wiring::add_notes_track);
        studio.select_track(track);
    }
    if ui.button("Add test-signal track").clicked() {
        add_signal_track(studio);
    }
}

/// Adds a track playing the default test signal and selects it.
pub fn add_signal_track(studio: &mut Studio) {
    let track = studio.edit(|song| tracks::add_signal_track(song, default_signal()));
    studio.select_track(track);
}

/// The width the whole transport takes in one row; a narrower window gets two.
const ONE_ROW: f32 = 1400.0;

pub fn transport_bar(ui: &mut egui::Ui, studio: &mut Studio) {
    let one_row = ui.available_width() >= ONE_ROW;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let playing = studio.is_playing();
        let play = if playing { "■ Stop" } else { "▶ Play" };
        let button = egui::Button::new(RichText::new(play).strong()).min_size(Vec2::new(64.0, 0.0));
        if ui.add(button).on_hover_text("Space").clicked() {
            studio.toggle_play();
        }
        if ui
            .button("⏮")
            .on_hover_text("Back to the start (Home)")
            .clicked()
        {
            studio.seek(0);
        }

        ui.separator();
        let mut mode = studio.playback.mode;
        ui.selectable_value(&mut mode, PlayMode::Song, "Song")
            .on_hover_text("Play the arrangement (Ctrl+P toggles)");
        ui.selectable_value(&mut mode, PlayMode::Pattern, "Pattern")
            .on_hover_text("Loop the pattern being edited, alone");
        if mode != studio.playback.mode {
            studio.set_mode(mode);
        }
        let mut looping = studio.loop_enabled;
        if toggle(ui, &mut looping, "Loop")
            .on_hover_text(
                "Follow the song's loop region (Ctrl+L); a pattern played alone always loops",
            )
            .changed()
        {
            studio.set_loop_enabled(looping);
        }
        record_controls(ui, studio);

        ui.separator();
        ui.label("BPM");
        let mut bpm = studio.song().bpm;
        // A typed tempo applies on Enter, not at every keystroke.
        let response = ui.add(
            egui::DragValue::new(&mut bpm)
                .range(song::limits::BPM)
                .speed(0.2)
                .max_decimals(2)
                .update_while_editing(false),
        );
        if bpm != studio.song().bpm {
            studio.change(|song| song.bpm = bpm);
        }
        response.on_hover_text(
            "The starting tempo; tempo changes are in the arrangement's tempo strip",
        );
        if !studio.song().tempo_changes.is_empty() {
            let now = studio.engine.playhead().bpm;
            ui.label(RichText::new(format!("now {}", super::number_text(now, 2))).weak())
                .on_hover_text("The tempo at the playhead");
        }
        let mut beats = studio.song().beats_per_bar;
        ui.label("Beats/bar");
        ui.add(
            egui::DragValue::new(&mut beats)
                .range(song::limits::BEATS_PER_BAR)
                .update_while_editing(false),
        );
        if beats != studio.song().beats_per_bar {
            studio.change(|song| song.beats_per_bar = beats);
        }

        ui.separator();
        let playhead = studio.engine.playhead();
        let position = playhead.position;
        let minutes = (playhead.seconds / 60.0).floor();
        let seconds = playhead.seconds - minutes * 60.0;
        ui.label(
            RichText::new(format!(
                "{:>3}.{}.{:02}   {:02}:{:06.3}",
                position.bar + 1,
                position.beat + 1,
                position.tick,
                minutes,
                seconds
            ))
            .monospace()
            .size(15.0)
            .color(if playing {
                colors::ACCENT
            } else {
                ui.visuals().text_color()
            }),
        );

        if one_row {
            ui.separator();
            live_and_output(ui, studio);
        }
    });
    if !one_row {
        ui.horizontal(|ui| live_and_output(ui, studio));
    }
}

/// The computer keyboard's octave and velocity, and at the right the monitor volume and the
/// output meter.
fn live_and_output(ui: &mut egui::Ui, studio: &mut Studio) {
    ui.label("Oct");
    ui.add(egui::DragValue::new(&mut studio.octave).range(0..=8))
        .on_hover_text("Octave of the computer keyboard's Z row (PageUp/PageDown)");
    ui.label("Vel");
    ui.spacing_mut().slider_width = 70.0;
    ui.add(egui::Slider::new(&mut studio.velocity, 0.05..=1.0).fixed_decimals(2))
        .on_hover_text("Velocity of new notes and of live notes from the computer keyboard");

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let master = &studio.meters.master;
        let peak = master[0].peak_db.max(master[1].peak_db);
        ui.label(RichText::new(format!("{:>6} dB", db_text(peak))).monospace());
        let (rect, _) = ui.allocate_exact_size(Vec2::new(140.0, 14.0), egui::Sense::hover());
        let (top, bottom) = rect.split_top_bottom_at_fraction(0.5);
        draw_meter(ui.painter(), top.shrink2(Vec2::new(0.0, 1.0)), &master[0]);
        draw_meter(
            ui.painter(),
            bottom.shrink2(Vec2::new(0.0, 1.0)),
            &master[1],
        );
        ui.spacing_mut().slider_width = 90.0;
        ui.add(
            egui::Slider::new(&mut studio.views.master_db, -60.0..=0.0)
                .suffix(" dB")
                .fixed_decimals(0),
        )
        .on_hover_text("Monitor volume: how loud you listen, after the master bus. Not exported");
        ui.label("Monitor");
    });
}
