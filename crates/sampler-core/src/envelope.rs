//! The amplitude envelope: a linear attack, then exponential decay and release curves that
//! reach their target (within -60 dB) at the set time. A decay of 0 means no decay stage: the
//! level holds at full until the release. Settings can change while a note sounds; a new
//! sustain level is reached the way the decay reaches it.

/// Envelope times in seconds and the sustain level (0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvelopeSettings {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Attack,
    Decay,
    Hold,
    Release,
    Done,
}

/// Shortest release, and shortest move to a changed sustain level, so neither clicks.
const MIN_STAGE_SECONDS: f32 = 0.001;
/// How close to a target a decay that rises (to a sustain turned up) must come, relative to
/// the full scale.
const RISE_FINISHED: f32 = 1e-5;
/// Exponential stages count as finished this close to their target.
const FINISHED: f32 = 0.001;

#[derive(Debug, Clone, Copy)]
pub struct Envelope {
    stage: Stage,
    level: f32,
    attack_step: f32,
    decay_coefficient: f32,
    /// The level the decay heads for and the sustain holds.
    hold_level: f32,
    release_coefficient: f32,
}

/// Per-sample factor that shrinks a distance to -60 dB in `seconds`.
fn coefficient(seconds: f32, sample_rate: f32) -> f32 {
    (FINISHED.ln() / (seconds * sample_rate).max(1.0)).exp()
}

impl Envelope {
    pub fn new(settings: EnvelopeSettings, sample_rate: f32) -> Self {
        let attack_samples = settings.attack.max(0.0) * sample_rate;
        let decays = settings.decay > 0.0;
        let mut envelope = Self {
            stage: Stage::Attack,
            level: 0.0,
            attack_step: if attack_samples >= 1.0 {
                1.0 / attack_samples
            } else {
                1.0
            },
            decay_coefficient: coefficient(settings.decay.max(MIN_STAGE_SECONDS), sample_rate),
            hold_level: if decays {
                settings.sustain.clamp(0.0, 1.0)
            } else {
                1.0
            },
            release_coefficient: coefficient(settings.release.max(MIN_STAGE_SECONDS), sample_rate),
        };
        if attack_samples < 1.0 {
            envelope.level = 1.0;
            envelope.stage = if decays { Stage::Decay } else { Stage::Hold };
        }
        envelope
    }

    /// New settings for a sounding note: the stage and level carry on; a changed sustain level
    /// is approached like the decay approaches it.
    pub fn update(&mut self, settings: EnvelopeSettings, sample_rate: f32) {
        let fresh = Self::new(settings, sample_rate);
        self.attack_step = fresh.attack_step;
        self.decay_coefficient = fresh.decay_coefficient;
        self.release_coefficient = fresh.release_coefficient;
        if fresh.hold_level != self.hold_level {
            self.hold_level = fresh.hold_level;
            if self.stage == Stage::Hold {
                self.stage = Stage::Decay;
            }
        }
    }

    pub fn release(&mut self) {
        if self.stage != Stage::Done {
            self.stage = Stage::Release;
        }
    }

    pub fn is_releasing(&self) -> bool {
        self.stage == Stage::Release
    }

    pub fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn next_level(&mut self) -> f32 {
        let current = self.level;
        match self.stage {
            Stage::Attack => {
                self.level += self.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = if self.hold_level < 1.0 {
                        Stage::Decay
                    } else {
                        Stage::Hold
                    };
                }
            }
            Stage::Decay => {
                let target = self.hold_level;
                self.level = target + (self.level - target) * self.decay_coefficient;
                let close = if self.level >= target {
                    FINISHED * (1.0 - target)
                } else {
                    RISE_FINISHED
                };
                if (self.level - target).abs() <= close {
                    self.level = target;
                    // Decaying to silence ends the sound.
                    self.stage = if target > 0.0 {
                        Stage::Hold
                    } else {
                        Stage::Done
                    };
                }
            }
            Stage::Hold => {}
            Stage::Release => {
                self.level *= self.release_coefficient;
                if self.level <= FINISHED {
                    self.level = 0.0;
                    self.stage = Stage::Done;
                }
            }
            Stage::Done => {}
        }
        current
    }
}
