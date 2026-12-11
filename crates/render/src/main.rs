//! `mm-render`: headless plugin testing and song rendering.

mod gui;
mod probe;
mod single;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use engine::offline::{LoopExport, RenderOptions, Rendered, TailOptions};
use engine::song_files::{self, song_dir};
use engine::wav::{LoopPoints, WavFormat, write_wav};
use export_file::layers::layer_path;
use export_file::{DEFAULT_MP3_VBR, DEFAULT_VORBIS_QUALITY, ExportFormat, GodotImport, godot_note};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "mm-render",
    version,
    about = "Render songs and test CLAP plugins without a GUI"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render a song file to WAV, Ogg Vorbis or MP3, from the start to the end of its last
    /// clip plus the tail, or a seamless loop of it (--loop).
    Render {
        song: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 48_000)]
        sample_rate: u32,
        /// Extra directory to search for plugin bundles (repeatable), e.g. target/bundled.
        #[arg(long = "plugin-path")]
        plugin_paths: Vec<PathBuf>,
        /// `loop`: one warm pass of the loop region (or of the whole song, rounded up to a
        /// bar); `intro-loop`: the song up to the loop start, then that pass. A WAV holds the
        /// loop points in a smpl chunk; for Ogg Vorbis and MP3 the summary gives the loop
        /// offset to set in Godot. No tail is rendered; --max-tail only bounds the warm-up passes.
        #[arg(long = "loop", value_enum, default_value_t = LoopArg::Off)]
        looping: LoopArg,
        /// The file format; without it, an output name ending in .ogg or .mp3 picks that
        /// format, and anything else 32-bit float WAV.
        #[arg(long, value_enum)]
        format: Option<FormatArg>,
        /// Ogg Vorbis quality, 0 to 10 (default 6); or the MP3 VBR level, 0 (best) to 9
        /// (default 2).
        #[arg(long)]
        quality: Option<u8>,
        /// Write 16-bit PCM WAV, as --format wav16 does.
        #[arg(long, conflicts_with = "format")]
        pcm16: bool,
        /// A layered export for Godot: OUTPUT is an AudioStreamSynchronized `.tres` inside a
        /// Godot project, and each track layer goes beside it as `<name>-<layer>.ogg` (or the
        /// --format's extension; Ogg Vorbis by default).
        #[arg(long)]
        layers: bool,
        #[command(flatten)]
        tail: TailArgs,
    },
    /// List a bundle's plugins with their ports, latency and parameters.
    Probe { bundle: PathBuf },
    /// Play one note on an instrument and write the result.
    Note {
        bundle: PathBuf,
        /// Which plugin in the bundle; defaults to its only instrument.
        #[arg(long)]
        plugin_id: Option<String>,
        #[arg(long, default_value_t = 69)]
        key: u8,
        #[arg(long, default_value_t = 0.8)]
        velocity: f32,
        /// How long the note is held.
        #[arg(long, default_value_t = 1.0)]
        seconds: f64,
        #[command(flatten)]
        common: SingleArgs,
    },
    /// Feed a test signal through an effect and write the result.
    Effect {
        bundle: PathBuf,
        /// Which plugin in the bundle; defaults to its only effect.
        #[arg(long)]
        plugin_id: Option<String>,
        /// sine[:HZ], sweep[:FROM:TO], noise, impulse[:PER_SECOND] or the path of an audio
        /// file (WAV, FLAC, MP3, Ogg Vorbis or AIFF).
        #[arg(long, default_value = "sine:440")]
        input: String,
        /// Peak level of the generated input.
        #[arg(long, default_value_t = 0.5)]
        amplitude: f32,
        /// How long the input plays.
        #[arg(long, default_value_t = 2.0)]
        seconds: f64,
        #[command(flatten)]
        common: SingleArgs,
    },
    /// Open a plugin's editor window and keep it running (for screenshots or manual tests).
    Gui {
        bundle: PathBuf,
        #[arg(long)]
        plugin_id: Option<String>,
        /// Close after this many seconds; otherwise run until the window is closed.
        #[arg(long)]
        seconds: Option<f64>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum LoopArg {
    Off,
    Loop,
    IntroLoop,
}

#[derive(Clone, Copy, ValueEnum)]
enum FormatArg {
    /// WAV, 32-bit float
    Wav,
    /// WAV, 16-bit PCM
    Wav16,
    /// Ogg Vorbis
    Ogg,
    Mp3,
}

/// The format `--format`, `--pcm16` or the output's extension asks for, at `quality`.
/// `--pcm16` with an output name ending in .ogg or .mp3 is refused, as it would write a WAV
/// under that name.
fn export_format(
    format: Option<FormatArg>,
    pcm16: bool,
    quality: Option<u8>,
    output: &Path,
) -> Result<ExportFormat> {
    let extension = output.extension().and_then(|e| e.to_str());
    let named = match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("ogg") => FormatArg::Ogg,
        Some("mp3") => FormatArg::Mp3,
        _ => FormatArg::Wav,
    };
    let format = match format {
        Some(format) => format,
        None if pcm16 && !matches!(named, FormatArg::Wav) => {
            bail!(
                "--pcm16 writes a WAV file, but {} is named for another format; use --format \
                 wav16 to write a WAV under that name anyway",
                output.display()
            )
        }
        None if pcm16 => FormatArg::Wav16,
        None => named,
    };
    let check = |best: u8, default: u8| match quality.unwrap_or(default) {
        level if level <= best => Ok(level),
        level => bail!("--quality {level} is outside 0 to {best}"),
    };
    Ok(match format {
        FormatArg::Wav | FormatArg::Wav16 if quality.is_some() => {
            bail!("--quality is for ogg and mp3")
        }
        FormatArg::Wav => ExportFormat::Wav(WavFormat::Float32),
        FormatArg::Wav16 => ExportFormat::Wav(WavFormat::Pcm16),
        FormatArg::Ogg => ExportFormat::Vorbis {
            quality: check(10, DEFAULT_VORBIS_QUALITY)?,
        },
        FormatArg::Mp3 => ExportFormat::Mp3 {
            vbr: check(9, DEFAULT_MP3_VBR)?,
        },
    })
}

impl From<LoopArg> for LoopExport {
    fn from(arg: LoopArg) -> Self {
        match arg {
            LoopArg::Off => LoopExport::Off,
            LoopArg::Loop => LoopExport::Loop,
            LoopArg::IntroLoop => LoopExport::IntroAndLoop,
        }
    }
}

#[derive(Args)]
struct SingleArgs {
    /// Set a parameter before rendering: `<name or id>=<plain value or display text>`.
    #[arg(long = "set", value_name = "PARAM=VALUE")]
    settings: Vec<String>,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long, default_value_t = 48_000)]
    sample_rate: u32,
    #[command(flatten)]
    tail: TailArgs,
}

#[derive(Args)]
struct TailArgs {
    /// Stop exactly when the music or input ends instead of rendering the tail.
    #[arg(long)]
    no_tail: bool,
    /// Longest tail to render, in seconds. The tail lasts while a plugin reports one, then
    /// until the output has been silent for 2 s; that silence is trimmed to 0.1 s.
    #[arg(long, default_value_t = 30.0)]
    max_tail: f32,
    /// Level below which the tail counts as silent.
    #[arg(long, default_value_t = -90.0)]
    tail_threshold_db: f32,
}

impl TailArgs {
    fn options(&self) -> TailOptions {
        TailOptions {
            threshold_db: self.tail_threshold_db,
            max_seconds: if self.no_tail { 0.0 } else { self.max_tail },
            ..TailOptions::default()
        }
    }
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("mm-render: {error:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Render {
            song,
            output,
            sample_rate,
            plugin_paths,
            looping,
            format,
            quality,
            pcm16,
            layers,
            tail,
        } => {
            // A layered export's files are Ogg Vorbis unless asked otherwise.
            let named = match (layers, pcm16) {
                (false, _) => output.clone(),
                (true, false) => output.with_extension("ogg"),
                (true, true) => output.with_extension("wav"),
            };
            let format = export_format(format, pcm16, quality, &named)?;
            format.check_sample_rate(sample_rate)?;
            let mut loaded =
                song_files::load(&song).with_context(|| format!("loading {}", song.display()))?;
            song_files::resolve_paths(&mut loaded, &song_dir(&song));
            let options = RenderOptions {
                plugin_dirs: plugin_paths,
                tail: tail.options(),
                ..RenderOptions::new(sample_rate as f64)
            };
            let mode: LoopExport = looping.into();
            if mode.lacks_intro(&loaded) {
                eprintln!(
                    "mm-render: the loop starts at the song's start, so there is no intro; \
                     rendering a plain loop"
                );
            }
            let files = if layers {
                let written = export_file::export_layers(&loaded, mode, &options, &output, format)?;
                println!("wrote {}", written.resource.display());
                let path = |layer: &str| layer_path(&output, layer, format);
                (written.layers.into_iter())
                    .map(|(layer, file)| (path(&layer), file))
                    .collect()
            } else {
                let written = export_file::export(&loaded, mode, &options, &output, format)?;
                vec![(output, written)]
            };
            for (path, written) in files {
                if let Some(GodotImport::Failed(why)) = &written.godot_import {
                    eprintln!("mm-render: {why}");
                }
                let godot = godot_note(written.godot, written.godot_import.as_ref());
                print_summary(&written.audio, &path, written.looping, godot);
            }
            Ok(())
        }
        Command::Probe { bundle } => probe::run(&bundle),
        Command::Note {
            bundle,
            plugin_id,
            key,
            velocity,
            seconds,
            common,
        } => {
            let note = (key, velocity);
            let rendered = single::note(&bundle, plugin_id.as_deref(), note, seconds, &common)?;
            write(&rendered, &common.output)
        }
        Command::Effect {
            bundle,
            plugin_id,
            input,
            amplitude,
            seconds,
            common,
        } => {
            let signal = single::parse_input(&input, amplitude, seconds)?;
            let rendered = single::effect(&bundle, plugin_id.as_deref(), signal, seconds, &common)?;
            write(&rendered, &common.output)
        }
        Command::Gui {
            bundle,
            plugin_id,
            seconds,
        } => gui::run(&bundle, plugin_id.as_deref(), seconds),
    }
}

/// Writes a 32-bit float WAV and prints a one-line summary that scripts can parse.
fn write(rendered: &Rendered, path: &Path) -> Result<()> {
    write_wav(rendered, path, WavFormat::Float32, None)?;
    print_summary(rendered, path, None, None);
    Ok(())
}

/// Prints a one-line summary of a written file that scripts can parse, ending with the loop
/// points and what Godot does with them (or what to set there).
fn print_summary(
    rendered: &Rendered,
    path: &Path,
    looping: Option<LoopPoints>,
    godot: Option<String>,
) {
    let mono: Vec<f32> = rendered
        .left
        .iter()
        .zip(&rendered.right)
        .map(|(l, r)| 0.5 * (l + r))
        .collect();
    let peak = analysis::peak(&rendered.left).max(analysis::peak(&rendered.right));
    let pitch = analysis::estimate_pitch(
        &mono[..mono.len().min(rendered.sample_rate as usize)],
        rendered.sample_rate as f32,
        30.0,
        5000.0,
    )
    .map(|hz| format!("{hz:.1} Hz"))
    .unwrap_or_else(|| "none".into());
    let loop_text = looping
        .map(|l| format!(", loop {}..{} samples", l.start, l.end))
        .unwrap_or_default();
    let godot_text = godot.map(|g| format!("; {g}")).unwrap_or_default();
    println!(
        "wrote {}: {:.3} s, peak {:.1} dBFS, rms {:.1} dBFS, pitch {}{loop_text}{godot_text}",
        path.display(),
        rendered.seconds(),
        analysis::to_db(peak),
        analysis::to_db(analysis::rms(&mono)),
        pitch
    );
}
