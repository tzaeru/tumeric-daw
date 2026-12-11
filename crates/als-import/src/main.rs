//! `mm-import`: imports Ableton Live sets into Music Maker songs.

use als_import::{Options, als, recipes, samples::SampleFinder, third_party::Plugins};
use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    about = "Import Ableton Live sets (.als) into Music Maker songs",
    long_about = "Import Ableton Live sets (.als) into Music Maker songs. Each set becomes \
                  <out>/<set name>.ron with the samples it uses copied into <out>/samples/, and \
                  <out>/<set name>.import.md, a report of everything approximated, substituted \
                  or left out."
)]
struct Args {
    /// Live sets to import.
    #[arg(required = true)]
    sets: Vec<PathBuf>,
    /// Output folder.
    #[arg(long, short, required_unless_present = "dump")]
    out: Option<PathBuf>,
    /// A folder to search for samples by file name (repeatable). The set's folder and its
    /// parent are always searched.
    #[arg(long = "samples")]
    samples: Vec<PathBuf>,
    /// The stand-in library for missing Live library sounds (one-shots named by kind, like
    /// `kick-electronic-01.wav`). Default: the folder $TUMERIC_STAND_INS names; none without it.
    #[arg(long)]
    stand_ins: Option<PathBuf>,
    /// Also take stand-ins from Live's Factory Packs (only sounds the sampler can decode).
    #[arg(long)]
    factory_packs: Option<PathBuf>,
    /// Approximate every synth with Tumeric FM recipes, even when its own CLAP plugin (Dexed)
    /// is installed.
    #[arg(long)]
    recipes_only: bool,
    /// Also save the Tumeric FM sounds the songs use as Tumeric FM user presets, named
    /// "<sound> (imported)" (in $TUMERIC_FM_PRESETS, else tumeric-daw/fm-synth/presets under
    /// $XDG_DATA_HOME or ~/.local/share). Existing files are never overwritten.
    #[arg(long)]
    fm_presets: bool,
    /// Print the parsed devices and parameters instead of importing.
    #[arg(long, hide = true)]
    dump: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let options = Options {
        sample_dirs: args.samples.clone(),
        stand_ins: match &args.stand_ins {
            Some(dir) => dir.is_dir().then(|| dir.clone()),
            None => SampleFinder::default_stand_in_dir(),
        },
        factory_dir: args.factory_packs.clone().filter(|dir| dir.is_dir()),
        copy_samples: true,
        plugins: if args.recipes_only {
            Plugins::default()
        } else {
            Plugins::find()
        },
        fm_user_presets: if args.fm_presets {
            recipes::fm_user_preset_dir()
        } else {
            None
        },
    };
    if args.fm_presets && options.fm_user_presets.is_none() {
        eprintln!("--fm-presets: no preset folder (set TUMERIC_FM_PRESETS or HOME)");
        return ExitCode::FAILURE;
    }
    let mut failed = false;
    for set in &args.sets {
        let result: Result<()> = if args.dump {
            als::parse_file(set).map(|parsed| dump(&parsed))
        } else {
            let out = args.out.as_ref().expect("required unless dumping");
            als_import::import(set, out, &options)
                .map(|imported| println!("{}", imported.summary()))
        };
        if let Err(error) = result {
            eprintln!("{}: {error:#}", set.display());
            failed = true;
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn dump(set: &als::LiveSet) {
    println!(
        "{} ({}), tempo {:?}",
        set.path.display(),
        set.creator,
        set.tempo_events
    );
    for track in set.tracks.iter().chain([&set.main]) {
        println!("== {:?} {}", track.kind, track.name);
        for device in &track.devices {
            dump_device(device, 1);
        }
    }
}

fn dump_device(device: &als::Device, depth: usize) {
    let pad = "  ".repeat(depth);
    println!(
        "{pad}{} [{}] on={}",
        device.label(),
        device.class,
        device.on.on()
    );
    for (path, param) in &device.params {
        let marks = match param.mapping {
            Some(_) => format!(" (stored {}, macro-driven)", param.manual),
            None => String::new(),
        };
        println!("{pad}  {path} = {}{marks}", param.value);
    }
    for chain in device.chains.iter().chain(&device.return_chains) {
        println!(
            "{pad}  -- chain \"{}\" volume {} pad {:?}",
            chain.name, chain.volume.value, chain.pad
        );
        for inner in &chain.devices {
            dump_device(inner, depth + 2);
        }
    }
}
