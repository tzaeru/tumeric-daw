//! mm-try: a quick and dirty test host. Plays a held note, or a 16th on every beat, into one
//! CLAP plugin through the default audio output, with a tempo slider and the plugin's editor.
//!
//! `mm-try fm`, `mm-try bit` or `mm-try <path/to/bundle.clap> [plugin-id]`. Effects get
//! Tumeric FM (default patch) as their source, or a sine if FM is not bundled.

mod rig;

use anyhow::{Context, Result, anyhow, bail};
use audio_out::{AudioOutput, MasterGain, OutputOptions, OutputPlan};
use eframe::egui;
use engine::{EngineConfig, EngineEvent, EngineHandle};
use host::{HostEvent, LogSeverity};
use rig::{EFFECT, INSTRUMENT, Mode, Plugin, Rig, Settings, Setup};
use song::SlotId;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: mm-try fm | bit | <path/to/bundle.clap> [plugin-id]";
const FM_FILE: &str = "Tumeric FM.clap";
const FM_ID: &str = "tumeric-quest.fm-synth";
const BIT_FILE: &str = "Tumeric Bit SFX.clap";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mm-try: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Hidden test flags: --mute zeroes the output gain (the meter still moves), --play starts
    // in 16th mode, --restart-audio presses "restart audio" after two seconds.
    let mut flag = |name: &str| {
        let found = args.iter().any(|a| a == name);
        args.retain(|a| a != name);
        found
    };
    let mute = flag("--mute");
    let restart_audio = flag("--restart-audio");
    let start = Settings {
        mode: if flag("--play") {
            Mode::Sixteenths
        } else {
            Mode::Off
        },
        ..Settings::default()
    };
    let (target, plugin_id) = match args.as_slice() {
        [target] => (target.as_str(), None),
        [target, id] => (target.as_str(), Some(id.as_str())),
        _ => bail!(USAGE),
    };
    let bundle = match target {
        "fm" => bundled(FM_FILE, "fm-synth")?,
        "bit" => bundled(BIT_FILE, "-p fm-synth -p bit-sfx")?,
        path if Path::new(path).exists() => PathBuf::from(path),
        path => bail!(
            "{path} not found. Build the plugins with:\n  cargo xtask bundle -p fm-synth -p bit-sfx --release\n{USAGE}"
        ),
    };
    let (plugin, name, is_effect) = choose_plugin(&bundle, plugin_id)?;
    let (setup, title) = if is_effect {
        let fm = find_bundled(FM_FILE).map(|bundle| Plugin {
            id: FM_ID.into(),
            bundle,
        });
        if fm.is_none() {
            eprintln!(
                "Tumeric FM not found; feeding the effect a sine. Build FM with:\n  cargo xtask bundle fm-synth --release"
            );
        }
        let source = if fm.is_some() { "Tumeric FM" } else { "sine" };
        let setup = Setup {
            instrument: fm,
            effect: Some(plugin),
        };
        (setup, format!("{source} -> {name}"))
    } else {
        let setup = Setup {
            instrument: Some(plugin),
            effect: None,
        };
        (setup, name)
    };

    let plan = OutputPlan::new(OutputOptions::default())?;
    let (mut handle, engine) = engine::create(EngineConfig {
        plugin_dirs: bundled_dirs(),
        ..EngineConfig::new(plan.sample_rate())
    });
    let gain = MasterGain::new(if mute { -60.0 } else { 0.0 });
    let output = plan.start(engine, gain.clone());
    eprintln!("audio: {}", output.description);

    let mut rig = Rig::new(setup);
    let mut error = None;
    for slot_error in rig.apply(&mut handle, start)?.errors {
        eprintln!("{}", slot_error.message);
        error = Some(slot_error.message);
    }
    let mut editors = Vec::new();
    for slot in [INSTRUMENT, EFFECT] {
        if let Some(instance) = handle.plugin_mut(slot) {
            let name = instance.descriptor().name.clone();
            if let Err(e) = instance.open_gui(&format!("{name} (mm-try)")) {
                eprintln!("{name}: {e:#}");
            }
            editors.push((slot, name));
        }
    }

    let app = App {
        audio_status: output.status().to_string(),
        output: Some(output),
        handle,
        rig,
        settings: start,
        volume: 1.0,
        mute,
        gain,
        level: 0.0,
        restart_at: restart_audio.then(|| Instant::now() + Duration::from_secs(2)),
        title: title.clone(),
        editors,
        error,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([420.0, 210.0]),
        ..Default::default()
    };
    eframe::run_native(
        &format!("mm-try: {title}"),
        options,
        Box::new(|_| Ok(Box::new(app))),
    )
    .map_err(|e| anyhow!("{e}"))
}

/// Where the Tumeric plugins may be: `target/bundled` beside the executable's
/// `target/<profile>`, a `plugins` folder beside the executable (a downloaded build), then
/// `target/bundled` under the working directory.
fn bundled_dirs() -> Vec<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_path_buf()));
    exe_dir
        .iter()
        .flat_map(|dir| [dir.join("../bundled"), dir.join("plugins")])
        .chain([PathBuf::from("target/bundled")])
        .collect()
}

fn find_bundled(file: &str) -> Option<PathBuf> {
    let path = bundled_dirs()
        .into_iter()
        .map(|dir| dir.join(file))
        .find(|path| path.exists())?;
    Some(path.canonicalize().unwrap_or(path))
}

fn bundled(file: &str, crates: &str) -> Result<PathBuf> {
    find_bundled(file).ok_or_else(|| {
        anyhow!("{file} not found in target/bundled. Build it with:\n  cargo xtask bundle {crates} --release")
    })
}

/// The plugin to try from `bundle`, its name, and whether it is an effect.
fn choose_plugin(bundle: &Path, id: Option<&str>) -> Result<(Plugin, String, bool)> {
    // Only read for its descriptors; dropped before the engine loads the bundle itself.
    let loaded = host::Bundle::load(bundle)?;
    let descriptors = loaded.descriptors();
    let descriptor = match id {
        Some(id) => loaded
            .descriptor(id)
            .with_context(|| format!("{} has no plugin {id:?}", bundle.display()))?,
        None => descriptors
            .first()
            .with_context(|| format!("{} contains no plugins", bundle.display()))?,
    };
    if id.is_none() && descriptors.len() > 1 {
        let ids: Vec<&str> = descriptors.iter().map(|d| d.id.as_str()).collect();
        eprintln!(
            "trying {}; pass a plugin id to pick another of: {}",
            descriptor.id,
            ids.join(", ")
        );
    }
    let plugin = Plugin {
        id: descriptor.id.clone(),
        bundle: loaded.path().to_path_buf(),
    };
    let is_effect = descriptor.claims_effect() && !descriptor.claims_instrument();
    Ok((plugin, descriptor.name.clone(), is_effect))
}

struct App {
    /// Taken in `drop`, so the engine and its processors go before the handle's plugins.
    output: Option<AudioOutput>,
    audio_status: String,
    handle: EngineHandle,
    rig: Rig,
    settings: Settings,
    volume: f32,
    mute: bool,
    gain: MasterGain,
    /// Master peak with a falloff, for the meter.
    level: f32,
    restart_at: Option<Instant>,
    title: String,
    editors: Vec<(SlotId, String)>,
    error: Option<String>,
}

impl Drop for App {
    /// Hands every plugin back for deactivation while the audio still runs, then stops the
    /// audio (and with it the engine) before the handle and its plugins go.
    fn drop(&mut self) {
        if self.handle.unload().is_ok() {
            self.handle.wait_for_retirements(Duration::from_secs(1));
        }
        drop(self.output.take());
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for event in self.handle.poll() {
            match event {
                EngineEvent::Plugin {
                    slot,
                    event: HostEvent::RestartRequested,
                } => {
                    if let Err(e) = self.handle.restart_plugin(slot) {
                        eprintln!("could not restart the plugin: {e:#}");
                    }
                }
                EngineEvent::Plugin {
                    event: HostEvent::Log { severity, message },
                    ..
                } if severity >= LogSeverity::Warning => eprintln!("[{severity}] {message}"),
                EngineEvent::Plugin { .. } => {}
                other => eprintln!("{other:?}"),
            }
        }
        match self.rig.apply(&mut self.handle, self.settings) {
            Ok(report) => {
                if let Some(slot_error) = report.errors.into_iter().last() {
                    self.error = Some(slot_error.message);
                }
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        self.gain
            .set_linear(if self.mute { 0.0 } else { self.volume });
        if let Some(output) = &mut self.output {
            if self.restart_at.is_some_and(|at| Instant::now() >= at) {
                self.restart_at = None;
                output.restart("restart requested");
            }
            output.poll();
            let status = output.status().to_string();
            if status != self.audio_status {
                eprintln!("{status} ({})", output.description);
                self.audio_status = status;
            }
        }
        self.level = self.handle.master_meter().max_peak().max(self.level * 0.92);
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            ui.heading(&self.title);
            let settings = &mut self.settings;
            ui.horizontal(|ui| {
                ui.label("Mode");
                ui.selectable_value(&mut settings.mode, Mode::Off, "Off");
                ui.selectable_value(&mut settings.mode, Mode::Continuous, "Continuous");
                ui.selectable_value(&mut settings.mode, Mode::Sixteenths, "16th on every beat");
            });
            ui.add(
                egui::Slider::new(&mut settings.bpm, 40.0..=240.0)
                    .step_by(1.0)
                    .text("BPM"),
            );
            ui.horizontal(|ui| {
                ui.label("Note");
                for (label, step) in [("-oct", -12), ("-1", -1)] {
                    if ui.button(label).clicked() {
                        settings.key = (settings.key as i32 + step).clamp(0, 127) as u8;
                    }
                }
                let key = settings.key;
                ui.monospace(format!("{} ({key})", song::note_name(key)));
                for (label, step) in [("+1", 1), ("+oct", 12)] {
                    if ui.button(label).clicked() {
                        settings.key = (settings.key as i32 + step).clamp(0, 127) as u8;
                    }
                }
            });
            ui.add(egui::Slider::new(&mut settings.velocity, 0.0..=1.0).text("Velocity"));
            let volume_label = if self.mute {
                "Volume (--mute)"
            } else {
                "Volume"
            };
            ui.add_enabled(
                !self.mute,
                egui::Slider::new(&mut self.volume, 0.0..=1.0).text(volume_label),
            );
            let db = 20.0 * self.level.max(1e-6).log10();
            ui.add(
                egui::ProgressBar::new(((db + 60.0) / 60.0).clamp(0.0, 1.0))
                    .text(format!("master {db:.1} dB")),
            );
            let mut reopen = None;
            ui.horizontal(|ui| {
                for (slot, name) in &self.editors {
                    if ui.button(format!("{name} editor")).clicked() {
                        reopen = Some((*slot, name.clone()));
                    }
                }
            });
            if let Some((slot, name)) = reopen
                && let Some(plugin) = self.handle.plugin_mut(slot)
                && let Err(e) = plugin.open_gui(&format!("{name} (mm-try)"))
            {
                self.error = Some(format!("{name}: {e:#}"));
            }
            if let Some(output) = &self.output {
                ui.horizontal(|ui| {
                    if ui.small_button("restart audio").clicked() {
                        output.restart("restart requested");
                    }
                    ui.small(&self.audio_status)
                        .on_hover_text(&output.description);
                });
            }
            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
        });
    }
}
