//! Ableton Live set import: reads a `.als` into a model of our own ([`als`]), maps it onto a
//! Music Maker [`song::Song`] with Tumeric plugins ([`map`]), copies the samples it uses
//! and writes a report of everything approximated, substituted or left out ([`report`]).

pub mod als;
pub mod contract;
pub mod kit;
pub mod map;
pub mod plugin_state;
pub mod recipes;
pub mod report;
pub mod samples;
pub mod third_party;
mod xml;

use anyhow::{Context, Result};
use map::instrument::Samples;
use recipes::Recipes;
use samples::{Copier, SampleFinder};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Options {
    /// Folders to search for samples by file name, before the set's own folder and its parent.
    pub sample_dirs: Vec<PathBuf>,
    /// The stand-in library for missing Live library sounds: one-shots named by kind and
    /// character (the folder `$TUMERIC_STAND_INS` names by default).
    pub stand_ins: Option<PathBuf>,
    /// Live's Factory Packs, searched for stand-ins too when given (off by default: their
    /// sounds are in Ableton's own encoding, which only Live can read).
    pub factory_dir: Option<PathBuf>,
    /// Copy the samples a song uses into `<out>/samples/` (else the song refers to them where
    /// they are).
    pub copy_samples: bool,
    /// Third-party CLAP plugins that play devices themselves (Dexed); by default the ones in
    /// the standard CLAP paths.
    pub plugins: third_party::Plugins,
    /// Also save the Tumeric FM recipes the song plays as user presets in this folder
    /// (Tumeric FM's own, [`recipes::fm_user_preset_dir`]). Off by default.
    pub fm_user_presets: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            sample_dirs: Vec::new(),
            stand_ins: SampleFinder::default_stand_in_dir(),
            factory_dir: None,
            copy_samples: true,
            plugins: third_party::Plugins::find(),
            fm_user_presets: None,
        }
    }
}

/// One imported set.
pub struct Imported {
    pub converted: map::Converted,
    pub song_path: PathBuf,
    pub report_path: PathBuf,
    pub samples_copied: usize,
}

impl Imported {
    /// "witch4: 7 tracks, 16 samples (12 substituted); report: out/witch4.import.md".
    pub fn summary(&self) -> String {
        let report = &self.converted.report;
        let mut parts = vec![format!("{} tracks", self.converted.song.tracks.len())];
        let mut samples = report::counted(self.samples_copied, "sample");
        if !report.substitutions.is_empty() {
            samples.push_str(&format!(" ({} substituted)", report.substitutions.len()));
        }
        parts.push(samples);
        if !report.missing.is_empty() {
            parts.push(format!("{} missing", report.missing.len()));
        }
        let left_out = report.left_out_count();
        if left_out > 0 {
            parts.push(format!("{left_out} devices or settings left out"));
        }
        format!(
            "{}: {}; report: {}",
            report.set_name,
            parts.join(", "),
            self.report_path.display()
        )
    }
}

/// Imports `set` into `out`: `<name>.ron`, `<name>.import.md` and the samples in
/// `out/samples/`, which the song's kits refer to relative to its folder (`samples/kick.wav`)
/// so the folder can be moved.
pub fn import(set: &Path, out: &Path, options: &Options) -> Result<Imported> {
    let parsed = als::parse_file(set)?;
    let recipes = Recipes::compiled();
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let out = samples::absolute(out);
    let sample_dir = out.join("samples");
    let finder = SampleFinder::new(set, &options.sample_dirs, options.factory_dir.clone())
        .with_stand_ins(options.stand_ins.clone());
    let copier = if options.copy_samples {
        Copier::new(&sample_dir)
    } else {
        Copier::in_place(&sample_dir)
    };
    let mut samples = Samples {
        finder,
        copier,
        dir: sample_dir,
        substitutions: BTreeMap::new(),
        missing: BTreeMap::new(),
    };
    let mut converted = map::convert_with(&parsed, &recipes, &mut samples, &options.plugins)?;
    if !converted.report.missing.is_empty() {
        let undecodable = match samples.finder.undecodable_substitutes() {
            0 => String::new(),
            n => format!(
                " ({n} sounds in the Factory Packs or sample folders are stored in Ableton's own \
                 encoding, which only Live can read)"
            ),
        };
        converted.report.notes.push(format!(
            "{} samples are missing and nothing of their kind could stand in{undecodable}. Copy \
             the original Core Library files into the song's samples/ folder (the kits already \
             point there), or import again with a Samples folder (`--samples` on the command \
             line) that holds them or other sounds.",
            converted.report.missing.len(),
        ));
    }
    for (stem, error) in &recipes.broken {
        converted
            .report
            .notes
            .push(format!("the recipe file {stem}.ron did not load: {error}"));
    }
    if let Some(dir) = &options.fm_user_presets {
        let presets = recipes::offer_as_user_presets(&mut converted.song, &recipes, dir)?;
        if !presets.saved.is_empty() {
            converted.report.notes.push(format!(
                "the Tumeric FM sounds are also saved as user presets in `{}`: {}",
                dir.display(),
                presets.saved.join(", ")
            ));
        }
        for (name, path) in &presets.kept {
            converted.report.notes.push(format!(
                "the user preset \"{name}\" (`{}`) has other settings than the imported sound, \
                 so it was kept as it is",
                path.display()
            ));
        }
    }
    let name = converted.report.set_name.clone();
    let song_path = out.join(format!("{name}.ron"));
    let report_path = out.join(format!("{name}.import.md"));
    converted.report.song_file = song_path.clone();
    converted
        .song
        .save(&song_path)
        .with_context(|| format!("saving {}", song_path.display()))?;
    std::fs::write(&report_path, converted.report.to_markdown())
        .with_context(|| format!("writing {}", report_path.display()))?;
    Ok(Imported {
        converted,
        song_path,
        report_path,
        samples_copied: samples.copier.copies(),
    })
}
