//! `music-maker`: compose songs with CLAP plugins and test effect plugins.

use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "music-maker",
    version,
    about = "Compose songs from patterns with CLAP plugins, and test effects"
)]
struct Cli {
    /// Song file (RON) to open.
    song: Option<PathBuf>,
    /// Run the engine on a timer without an audio device, so nothing is heard.
    #[arg(long)]
    null_audio: bool,
    /// Folder searched for plugins before the defaults (repeatable).
    #[arg(long = "plugin-path", value_name = "DIR")]
    plugin_paths: Vec<PathBuf>,
    /// Master volume at start, in dB.
    #[arg(long, default_value_t = -12.0, allow_hyphen_values = true)]
    master_db: f32,
    /// Start with an empty song instead of one track with an empty pattern.
    #[arg(long)]
    empty: bool,
    /// Drive the window from a script of clicks, keys and waits (for automated runs).
    #[arg(long, value_name = "FILE")]
    script: Option<PathBuf>,
    /// Walk through the interface step by step, keeping your notes in this folder.
    #[arg(long, value_name = "DIR")]
    ui_review: Option<PathBuf>,
    /// The folder of example songs that the walk opens copies of.
    #[arg(long, value_name = "DIR", default_value = "examples")]
    examples: PathBuf,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    player::run(player::Options {
        song: cli.song,
        null_audio: cli.null_audio,
        plugin_paths: cli.plugin_paths,
        master_db: cli.master_db,
        empty: cli.empty,
        script: cli.script,
        review: cli.ui_review.map(|notes| player::review::Folders {
            examples: cli.examples,
            notes,
        }),
    })
}
