//! The PCM set: short transients and loops the plugin synthesizes once at startup (no sample
//! files, no ROM data), and the player that reads them at any pitch.
//!
//! Every wave is generated at [`PcmSet::RATE`] with a root pitch near C4, then stored with
//! octave-down copies (a mipmap, see `mipmap.rs`). A note picks the copy that keeps its step
//! through the table near one sample, and reads between samples with a windowed sinc
//! (`interpolation.rs`), so high notes do not alias.

mod generate;
mod mipmap;

use std::sync::{Arc, OnceLock};

use crate::interpolation::{self, Interpolator};
use crate::patch::PcmWave;

/// One wave: its octave copies, the pitch it was made at, and whether it loops.
pub(crate) struct PcmTable {
    /// `levels[k]` holds the wave at `RATE / 2^k`. Every length is a multiple of
    /// `2^MAX_LEVEL`, so a loop stays a whole number of samples at every level.
    levels: Vec<Vec<f32>>,
    root_hz: f64,
    looped: bool,
}

/// All twelve waves, in `PcmWave::ALL` order.
pub struct PcmSet {
    tables: Vec<PcmTable>,
    interpolator: &'static Interpolator,
}

impl PcmSet {
    /// The rate every wave is generated at.
    pub const RATE: f32 = 48_000.0;

    /// Synthesizes every wave. Deterministic: the same set every time.
    pub fn generate() -> Self {
        let tables = PcmWave::ALL
            .iter()
            .map(|&wave| {
                let generated = generate::wave(wave);
                PcmTable {
                    levels: mipmap::levels(generated.samples, wave.is_loop()),
                    root_hz: generated.root_hz,
                    looped: wave.is_loop(),
                }
            })
            .collect();
        Self {
            tables,
            interpolator: interpolation::shared(),
        }
    }

    /// The set shared by every synth in the process, generated on first use. Call it outside
    /// the audio thread.
    pub fn shared() -> Arc<Self> {
        static SET: OnceLock<Arc<PcmSet>> = OnceLock::new();
        SET.get_or_init(|| Arc::new(Self::generate())).clone()
    }

    /// The wave at full rate, as generated.
    pub fn samples(&self, wave: PcmWave) -> &[f32] {
        &self.table(wave).levels[0]
    }

    /// The pitch the wave plays at when it is played at its own rate.
    pub fn root_hz(&self, wave: PcmWave) -> f32 {
        self.table(wave).root_hz as f32
    }

    fn table(&self, wave: PcmWave) -> &PcmTable {
        &self.tables[wave.index()]
    }
}

/// Samples over which a change of mipmap level crossfades, so the band limit moving does not
/// step the wave.
const LEVEL_FADE_SAMPLES: f32 = 64.0;

/// Where one partial is in its PCM wave.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PcmPlayer {
    /// In samples of the full-rate table: within a loop, and no further than a transient's end.
    position: f64,
    /// The mipmap level read, and the one it took over from while `fade` runs to 1.
    level: usize,
    previous_level: usize,
    fade: f32,
}

impl PcmPlayer {
    pub const IDLE: Self = Self {
        position: 0.0,
        level: 0,
        previous_level: 0,
        fade: 1.0,
    };

    /// From the start of the wave, for a note whose step through the full-rate table is
    /// `step`.
    pub fn start(&mut self, step: f64) {
        let level = mipmap::level_for(step);
        *self = Self {
            position: 0.0,
            level,
            previous_level: level,
            fade: 1.0,
        };
    }

    /// Follows the pitch: moves to another mipmap level when the step calls for it (at once
    /// upward, with some margin downward), crossfading so the band limit does not step.
    /// `position` counts full-rate samples, so changing levels does not move in time.
    pub fn retune(&mut self, step: f64) {
        let level = mipmap::level_with_hysteresis(self.level, step);
        if level != self.level {
            self.previous_level = self.level;
            self.level = level;
            self.fade = 0.0;
        }
    }

    /// The current sample of `wave`, without advancing. A transient gives 0 once it has played.
    pub fn sample(&self, set: &PcmSet, wave: PcmWave) -> f32 {
        let table = set.table(wave);
        // A loop's position is kept within it by `advance`, and its reads wrap; a transient
        // is over at its end.
        let position = self.position;
        if !table.looped && position >= table.levels[0].len() as f64 {
            return 0.0;
        }
        let value = Self::read(set, table, self.level, position);
        if self.fade >= 1.0 {
            value
        } else {
            let before = Self::read(set, table, self.previous_level, position);
            before + self.fade * (value - before)
        }
    }

    fn read(set: &PcmSet, table: &PcmTable, level: usize, position: f64) -> f32 {
        let level = level.min(table.levels.len() - 1);
        let scale = (1u32 << level) as f64;
        set.interpolator
            .read(&table.levels[level], position / scale, table.looped)
    }

    /// Moves on by `step` full-rate samples of `wave`.
    pub fn advance(&mut self, set: &PcmSet, wave: PcmWave, step: f64) {
        let table = set.table(wave);
        let length = table.levels[0].len() as f64;
        self.position += step;
        if self.position >= length {
            self.position = if table.looped {
                self.position % length
            } else {
                length
            };
        }
        if self.fade < 1.0 {
            self.fade = (self.fade + 1.0 / LEVEL_FADE_SAMPLES).min(1.0);
        }
    }

    /// The step through the full-rate table for a note at `hz` played at `sample_rate`.
    pub fn step(set: &PcmSet, wave: PcmWave, hz: f64, sample_rate: f64) -> f64 {
        hz / set.table(wave).root_hz * PcmSet::RATE as f64 / sample_rate
    }
}
