//! Music Maker: compose songs out of patterns with CLAP plugins, and test effect plugins.
//!
//! The model layer ([`session`], [`edit`], [`playback`], [`grid`], [`analyser`]) is plain
//! Rust, testable without a window; [`studio::Studio`] ties it to the engine; [`views`] draw it
//! with egui; `audio-out` and [`midi`] connect devices. [`propose`] asks Claude for a pattern
//! when the user asks for one.

pub mod analyser;
pub mod app;
pub mod automation;
pub mod bench;
pub mod catalog;
pub mod config;
pub mod edit;
pub mod export;
pub mod files;
pub mod grid;
pub mod import;
pub mod keys;
pub mod knobs;
pub mod midi;
pub mod playback;
pub mod propose;
pub mod recent;
pub mod record;
pub mod recovery;
pub mod review;
pub mod session;
pub mod states;
pub mod studio;
pub mod templates;
pub mod views;

use anyhow::Result;
use audio_out::{MasterGain, OutputOptions, OutputPlan};
use catalog::Catalog;
use eframe::egui;
use std::path::PathBuf;

/// Start-up options, from the command line.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub song: Option<PathBuf>,
    pub null_audio: bool,
    pub plugin_paths: Vec<PathBuf>,
    pub master_db: f32,
    pub empty: bool,
    /// Scripted input for automated runs (see [`automation`]).
    pub script: Option<PathBuf>,
    /// Walk through the interface and take notes (see [`review`]).
    pub review: Option<review::Folders>,
}

/// Opens the window and runs until it closes.
pub fn run(options: Options) -> Result<()> {
    let exe = std::env::current_exe().ok();
    let dirs = catalog::plugin_dirs(
        &options.plugin_paths,
        std::env::var_os(catalog::PLUGIN_PATH_VAR),
        exe.as_deref(),
    );
    let catalog = Catalog::scan(&dirs);

    let gain = MasterGain::new(options.master_db);
    let plan = OutputPlan::new(OutputOptions {
        null_audio: options.null_audio,
        buffer_frames: Some(512),
    })
    .or_else(|e| {
        eprintln!("{e:#}; continuing without audio output");
        OutputPlan::new(OutputOptions {
            null_audio: true,
            buffer_frames: None,
        })
    })?;
    let config = engine::EngineConfig {
        plugin_dirs: dirs.clone(),
        ..engine::EngineConfig::new(plan.sample_rate())
    };
    let (handle, engine) = engine::create(config);
    // If the device will not open, the output keeps retrying while the engine runs silently.
    let audio = plan.start(engine, gain.clone());

    let (song, path) = match &options.song {
        Some(path) => (engine::song_files::load(path)?, Some(path.clone())),
        None if options.empty => (templates::empty(), None),
        None => {
            let instrument = catalog.default_instrument().map(|e| e.plugin_ref());
            (templates::one_track(instrument.as_ref()), None)
        }
    };
    let found = catalog.entries.len();
    let mut studio = studio::Studio::new(song, path, handle, catalog, dirs);
    studio.views.master_db = options.master_db;
    studio.views.roll.layout = song::keys::KeyLayout::load();
    // Scripted runs leave the list of recent songs as it was.
    if options.script.is_none() {
        studio.recent = recent::RecentSongs::load();
    }
    if let Some(path) = &options.song {
        studio.remember_recent(path);
    }
    // Nor do they keep copies, or ask about those of others.
    if let Some(folder) = recovery::folder().filter(|_| options.script.is_none()) {
        studio.views.dialogs.left_behind = recovery::LeftBehind::find(&folder);
        match recovery::Recovery::start(&folder) {
            Ok(recovery) => studio.recovery = Some(recovery),
            Err(e) => studio
                .log
                .warn(format!("unsaved work is not kept safe from a crash: {e:#}")),
        }
    }
    studio.log.info(format!(
        "{found} plugins found; audio: {}",
        audio.description
    ));

    let script = match &options.script {
        Some(path) => {
            let text = std::fs::read_to_string(path)?;
            Some(automation::Runner::new(
                automation::parse(&text).map_err(anyhow::Error::msg)?,
            ))
        }
        None => None,
    };

    let review = options.review.as_ref().map(review::Review::open);
    let review = review.transpose()?;

    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Music Maker")
            .with_app_id("music-maker")
            .with_inner_size([1600.0, 980.0])
            .with_min_inner_size([1100.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Music Maker",
        native,
        Box::new(move |cc| {
            let app = app::PlayerApp::new(studio, audio, gain, script, review, &cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
