//! Turning a [`Kit`] into a [`LoadedKit`] the audio thread can play: decoded samples, playback
//! regions in frames, and each zone's problems for the editor. Runs off the audio thread and
//! decodes only files that are new or changed on disk since the last load.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::decode::{LoadError, decode_file};
use crate::kit::{Kit, Zone};
use crate::mipmap::MAX_SPEED;
use crate::sample::SampleData;
use crate::seam::find_lead;

/// A kit ready to play. Built off the audio thread and never changed afterwards.
#[derive(Debug, Default)]
pub struct LoadedKit {
    /// Loads count up; the audio thread ignores a kit older than the one it plays.
    pub generation: u64,
    /// One per kit zone, in the kit's order.
    pub zones: Vec<LoadedZone>,
    /// Each distinct file once; zones point into it.
    pub samples: Vec<Arc<SampleData>>,
}

#[derive(Debug, Clone)]
pub struct LoadedZone {
    pub zone: Zone,
    /// Index into [`LoadedKit::samples`], or why the zone is silent.
    pub sample: Result<usize, LoadError>,
    /// Where playback runs, in frames of the zone's file. Empty when there is no sample.
    pub region: Region,
}

/// A zone's playback span in whole frames of its file.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    pub looped: Option<Loop>,
}

/// Loop points in frames, with the crossfade that hides the seam: approaching `end`, the sound
/// before `lead` fades in so that wrapping to `start` lands on matching material. `lead` is
/// `start` unless the loop begins too close to the start of the file to have sound before it
/// (see `seam.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loop {
    pub start: usize,
    pub end: usize,
    pub crossfade: usize,
    pub lead: usize,
}

/// Loops shorter than this are ignored; they could not hold a single cycle of a bass note.
const MIN_LOOP_FRAMES: usize = 8;
/// Longest loop crossfade.
const LOOP_CROSSFADE_SECONDS: f64 = 0.010;

impl Loop {
    pub fn frames(&self) -> usize {
        self.end - self.start
    }
}

/// How fast zones may read their samples, which decides whether a sample needs its band-limited
/// copies (see `mipmap.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playback {
    pub host_rate: f32,
    /// The global tune in semitones.
    pub global_tune: f32,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            host_rate: 44_100.0,
            global_tune: 0.0,
        }
    }
}

impl Region {
    /// The zone's start, end and loop in frames of `sample`. Out-of-range and inverted values
    /// are clamped so playback is always well defined. The loop may begin before `start`
    /// (playback runs into it and wraps back to its start) and ends at `end` at the latest,
    /// since playback never goes past it; a loop that ends before `start` is never reached and
    /// is dropped.
    pub fn of(zone: &Zone, sample: &SampleData) -> Self {
        let (frames, rate) = (sample.frames.len(), sample.sample_rate);
        let to_frame = |seconds: f64| {
            if seconds.is_finite() {
                ((seconds.max(0.0) * rate as f64).round() as usize).min(frames)
            } else {
                frames
            }
        };
        let start = to_frame(zone.start);
        let end = zone.end.map_or(frames, to_frame).max(start);
        let looped = zone.loop_region.and_then(|l| {
            let loop_start = to_frame(l.start);
            let loop_end = to_frame(l.end).min(end);
            (loop_end >= loop_start + MIN_LOOP_FRAMES && loop_end > start).then(|| {
                let longest = (LOOP_CROSSFADE_SECONDS * rate as f64) as usize;
                let crossfade = longest.min((loop_end - loop_start) / 2);
                let lead = find_lead(&sample.frames, loop_start, loop_end, crossfade, rate);
                Loop {
                    start: loop_start,
                    end: loop_end,
                    // Without a lead, only the file's own sound before the loop can fade in.
                    crossfade: if lead.is_some() {
                        crossfade
                    } else {
                        crossfade.min(loop_start)
                    },
                    lead: lead.unwrap_or(loop_start),
                }
            })
        });
        Self { start, end, looped }
    }
}

impl LoadedKit {
    /// A kit whose samples are already in memory, for tests and tools. `files` maps each zone's
    /// `file` to its audio; zones whose file is not in it are silent.
    pub fn from_samples(kit: &Kit, files: &[(&str, Arc<SampleData>)]) -> Self {
        let mut loaded = LoadedKit::default();
        for zone in &kit.zones {
            let found = files.iter().find(|(name, _)| *name == zone.file);
            let result = found
                .ok_or(LoadError::Missing)
                .map(|(_, data)| data.clone());
            loaded.push(zone, result);
        }
        loaded.build_needed_levels(Playback::default());
        loaded
    }

    /// Builds the band-limited copies of the samples that some zone can read too fast for the
    /// file alone: through its highest key, its tune and the global tune. Not for the audio
    /// thread.
    pub fn build_needed_levels(&self, playback: Playback) {
        for (index, zone) in self.zones.iter().enumerate() {
            if let Some(sample) = self.sample_of(index)
                && zone.top_speed(sample, playback) > MAX_SPEED
            {
                sample.build_levels();
            }
        }
    }

    fn push(&mut self, zone: &Zone, sample: Result<Arc<SampleData>, LoadError>) {
        let (sample, region) = match sample {
            Ok(data) => {
                let region = Region::of(zone, &data);
                let index = match self.samples.iter().position(|s| Arc::ptr_eq(s, &data)) {
                    Some(index) => index,
                    None => {
                        self.samples.push(data);
                        self.samples.len() - 1
                    }
                };
                (Ok(index), region)
            }
            Err(error) => (Err(error), Region::default()),
        };
        self.zones.push(LoadedZone {
            zone: zone.clone(),
            sample,
            region,
        });
    }

    /// The audio of zone `index`, if it has any.
    pub fn sample_of(&self, index: usize) -> Option<&Arc<SampleData>> {
        let zone = self.zones.get(index)?;
        zone.sample.as_ref().ok().map(|&i| &self.samples[i])
    }
}

impl LoadedZone {
    /// File frames per output sample at the zone's highest key.
    fn top_speed(&self, sample: &SampleData, playback: Playback) -> f64 {
        let zone = &self.zone;
        let semitones = zone.key_hi.max(zone.key_lo) as f64 - zone.root as f64
            + zone.tune as f64
            + playback.global_tune as f64;
        sample.sample_rate as f64 / playback.host_rate.max(1.0) as f64 * 2f64.powf(semitones / 12.0)
    }
}

/// Builds loaded kits, keeping decoded files between loads.
#[derive(Default)]
pub struct KitLoader {
    cache: HashMap<PathBuf, CachedFile>,
    generation: u64,
}

struct CachedFile {
    stamp: Option<FileStamp>,
    result: Result<Arc<SampleData>, LoadError>,
}

/// What tells a changed file apart: its size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

fn stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

impl KitLoader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes what is new or changed and builds the kit, with the band-limited copies that
    /// `playback` needs. Files no zone uses any more are forgotten.
    pub fn load(&mut self, kit: &Kit, playback: Playback) -> LoadedKit {
        self.generation += 1;
        let mut loaded = LoadedKit {
            generation: self.generation,
            ..LoadedKit::default()
        };
        for zone in &kit.zones {
            let result = self.file(Path::new(&zone.file));
            loaded.push(zone, result);
        }
        self.cache
            .retain(|path, _| kit.zones.iter().any(|z| Path::new(&z.file) == path));
        loaded.build_needed_levels(playback);
        loaded
    }

    /// Makes the next load read `file` again even if it looks unchanged.
    pub fn forget(&mut self, file: &str) {
        self.cache.remove(Path::new(file));
    }

    fn file(&mut self, path: &Path) -> Result<Arc<SampleData>, LoadError> {
        let current = stamp(path);
        if let Some(cached) = self.cache.get(path)
            && cached.stamp == current
        {
            return cached.result.clone();
        }
        let result = decode_file(path).map(Arc::new);
        self.cache.insert(
            path.to_path_buf(),
            CachedFile {
                stamp: current,
                result: result.clone(),
            },
        );
        result
    }
}
