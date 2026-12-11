//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! The sound flows Source ▶ Drive ▶ High-pass ▶ Low-pass ▶ Amp (and Phantom), per voice, then
//! the sum of the voices through the level and the EQ. Two LFOs move the commonly modulated
//! values.
//!
//! `Patch::default()` is the init patch: a saw through a 24 dB low-pass at 2 kHz (at C4, half
//! key tracking) with a little resonance, a gentle amp envelope, everything else neutral.

pub use fm_core::{EnvelopePatch, VoiceMode};
pub use fx_core::svf::Slope as FilterSlope;

use crate::limits::{self, LFOS, ROUTES};

/// The oscillator: every wave at its own level, all reading the same phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePatch {
    pub sine: f32,
    pub triangle: f32,
    pub saw: f32,
    pub square: f32,
    pub noise: f32,
    /// A sine one or two octaves below the note.
    pub sub: f32,
    /// The sine's overtones, 0 (a pure sine) to 1 (bright).
    pub harmonics: f32,
    /// The square's pulse width, 0.5 (square) down to 0.1.
    pub pulse_width: f32,
    pub sub_octave: SubOctave,
    /// Cents between two copies of the waves; 0 plays one.
    pub detune_cents: f32,
}

impl Default for SourcePatch {
    fn default() -> Self {
        Self {
            sine: 0.0,
            triangle: 0.0,
            saw: 1.0,
            square: 0.0,
            noise: 0.0,
            sub: 0.0,
            harmonics: 0.5,
            pulse_width: 0.5,
            sub_octave: SubOctave::One,
            detune_cents: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubOctave {
    #[default]
    One,
    Two,
}

impl SubOctave {
    /// The sub's frequency as a fraction of the note's.
    pub fn factor(self) -> f64 {
        match self {
            Self::One => 0.5,
            Self::Two => 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriveCurve {
    /// tanh: smooth, odd harmonics.
    #[default]
    Soft,
    /// The negative half saturates earlier: even harmonics, like a tube.
    Warm,
    /// A sine wavefolder: past full scale the wave folds back.
    Fold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrivePatch {
    /// 0 is clean.
    pub amount: f32,
    pub curve: DriveCurve,
}

impl Default for DrivePatch {
    fn default() -> Self {
        Self {
            amount: 0.0,
            curve: DriveCurve::Soft,
        }
    }
}

/// 12 dB per octave. At its lowest it only blocks DC and rumble.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighPassPatch {
    pub cutoff_hz: f32,
    pub resonance: f32,
}

impl Default for HighPassPatch {
    fn default() -> Self {
        Self {
            cutoff_hz: limits::HIGH_PASS_HZ.min,
            resonance: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LowPassPatch {
    pub slope: FilterSlope,
    /// At C4, before key tracking.
    pub cutoff_hz: f32,
    /// 0..1: from no peak to close to self-oscillation.
    pub resonance: f32,
    /// How many octaves the filter envelope moves the cutoff at its peak.
    pub envelope_octaves: f32,
    /// 0..1: at 1 the cutoff moves an octave per octave of the note away from C4.
    pub key_tracking: f32,
    /// 0..1: at 1 the envelope depth scales with velocity; at 0 velocity is ignored.
    pub velocity: f32,
    pub envelope: EnvelopePatch,
}

impl Default for LowPassPatch {
    fn default() -> Self {
        Self {
            slope: FilterSlope::Db24,
            cutoff_hz: 2_000.0,
            resonance: 0.1,
            envelope_octaves: 0.0,
            key_tracking: 0.5,
            velocity: 0.0,
            envelope: EnvelopePatch {
                attack: 0.001,
                decay: 0.4,
                sustain: 0.0,
                release: 0.3,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmpPatch {
    pub envelope: EnvelopePatch,
    /// 0..1: at 1 a note at half velocity is half as loud; at 0 velocity is ignored.
    pub velocity: f32,
}

impl Default for AmpPatch {
    fn default() -> Self {
        Self {
            envelope: EnvelopePatch {
                attack: 0.003,
                decay: 0.3,
                sustain: 0.8,
                release: 0.15,
            },
            velocity: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LfoWave {
    #[default]
    Sine,
    Triangle,
    /// Falling from +1 to -1 each cycle; a negative depth makes it rise.
    Saw,
    Square,
    /// A new random level every cycle.
    Random,
    /// A smooth random wander: a new random level every cycle, glided to.
    Drift,
}

/// What an LFO route moves. Depth 1 is a full swing either way; see `limits` for each one's
/// unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LfoTarget {
    #[default]
    Off,
    /// Vibrato, ±`LFO_PITCH_SEMITONES` at depth 1.
    Pitch,
    /// The low-pass cutoff, ±`LFO_CUTOFF_OCTAVES` at depth 1.
    Cutoff,
    /// Tremolo: at depth 1 the level swings between silence and full.
    Level,
    /// Pan, from hard left to hard right at depth 1.
    Pan,
    /// The square's pulse width, ±`LFO_PULSE_WIDTH` at depth 1.
    PulseWidth,
    /// The sine's Harmonics knob, ±1 at depth 1.
    Harmonics,
    /// The noise level, ±1 at depth 1.
    Noise,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LfoRoute {
    pub target: LfoTarget,
    /// -1..1.
    pub depth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoPatch {
    pub wave: LfoWave,
    pub rate_hz: f32,
    /// Follow the host tempo instead of `rate_hz`: one cycle every `sync_beats` beats.
    pub sync: bool,
    pub sync_beats: f32,
    /// On: every note runs its own LFO from the start of its cycle. Off: all notes share one
    /// free-running LFO.
    pub key_sync: bool,
    /// Seconds for the depth to fade in after a note starts, along an S-curve, so it mostly
    /// waits and then grows.
    pub fade: f32,
    pub routes: [LfoRoute; ROUTES],
}

impl LfoPatch {
    fn init(index: usize) -> Self {
        Self {
            wave: if index == 0 {
                LfoWave::Sine
            } else {
                LfoWave::Triangle
            },
            rate_hz: if index == 0 { 5.0 } else { 0.5 },
            sync: false,
            sync_beats: 1.0,
            key_sync: true,
            fade: 0.0,
            routes: [LfoRoute::default(); ROUTES],
        }
    }

    /// Whether any route does something.
    pub fn is_routed(&self) -> bool {
        self.routes
            .iter()
            .any(|route| route.target != LfoTarget::Off && route.depth != 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqPatch {
    pub low_db: f32,
    pub low_hz: f32,
    pub mid_db: f32,
    pub mid_hz: f32,
    pub high_db: f32,
    pub high_hz: f32,
}

impl Default for EqPatch {
    fn default() -> Self {
        Self {
            low_db: 0.0,
            low_hz: 100.0,
            mid_db: 0.0,
            mid_hz: 800.0,
            high_db: 0.0,
            high_hz: 6_000.0,
        }
    }
}

/// Harmonics that keep low notes audible on small speakers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhantomPatch {
    /// 0 is off; at 1 the harmonics give back, through the speaker, all the energy it takes from
    /// each note's fundamental.
    pub amount: f32,
    /// The lowest frequency the smallest speaker you aim at plays, modelled as a 24 dB
    /// high-pass there. Notes below twice it get harmonics from it up.
    pub speaker_hz: f32,
}

impl Default for PhantomPatch {
    fn default() -> Self {
        Self {
            amount: 0.0,
            speaker_hz: 180.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoicePatch {
    pub mode: VoiceMode,
    /// Mono and legato: seconds to glide from one note's pitch to the next.
    pub glide: f32,
    /// Octaves up or down from the played note.
    pub octave: i32,
    /// How far the pitch wheel bends, either way.
    pub bend_semitones: f32,
}

impl Default for VoicePatch {
    fn default() -> Self {
        Self {
            mode: VoiceMode::Poly,
            glide: 0.0,
            octave: 0,
            bend_semitones: 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub source: SourcePatch,
    pub drive: DrivePatch,
    pub high_pass: HighPassPatch,
    pub low_pass: LowPassPatch,
    pub amp: AmpPatch,
    pub lfos: [LfoPatch; LFOS],
    pub eq: EqPatch,
    pub phantom: PhantomPatch,
    pub voice: VoicePatch,
    /// Linear gain on the sum of every voice.
    pub level: f32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            source: SourcePatch::default(),
            drive: DrivePatch::default(),
            high_pass: HighPassPatch::default(),
            low_pass: LowPassPatch::default(),
            amp: AmpPatch::default(),
            lfos: std::array::from_fn(LfoPatch::init),
            eq: EqPatch::default(),
            phantom: PhantomPatch::default(),
            voice: VoicePatch::default(),
            level: 0.5,
        }
    }
}

impl Patch {
    /// A copy with every value clamped into `limits`, NaNs replaced.
    pub fn sanitized(&self) -> Self {
        let mut patch = *self;
        let source = &mut patch.source;
        for level in [
            &mut source.sine,
            &mut source.triangle,
            &mut source.saw,
            &mut source.square,
            &mut source.noise,
            &mut source.sub,
        ] {
            *level = limits::WAVE_LEVEL.clamp(*level);
        }
        source.harmonics = limits::HARMONICS.clamp(source.harmonics);
        source.pulse_width = limits::PULSE_WIDTH.clamp(source.pulse_width);
        source.detune_cents = limits::DETUNE_CENTS.clamp(source.detune_cents);
        patch.drive.amount = limits::DRIVE.clamp(patch.drive.amount);
        let high_pass = &mut patch.high_pass;
        high_pass.cutoff_hz = limits::HIGH_PASS_HZ.clamp(high_pass.cutoff_hz);
        high_pass.resonance = limits::RESONANCE.clamp(high_pass.resonance);
        let low_pass = &mut patch.low_pass;
        low_pass.cutoff_hz = limits::LOW_PASS_HZ.clamp(low_pass.cutoff_hz);
        low_pass.resonance = limits::RESONANCE.clamp(low_pass.resonance);
        low_pass.envelope_octaves =
            limits::FILTER_ENVELOPE_OCTAVES.clamp(low_pass.envelope_octaves);
        low_pass.key_tracking = limits::KEY_TRACKING.clamp(low_pass.key_tracking);
        low_pass.velocity = limits::VELOCITY.clamp(low_pass.velocity);
        low_pass.envelope.sanitize();
        patch.amp.envelope.sanitize();
        patch.amp.velocity = limits::VELOCITY.clamp(patch.amp.velocity);
        for lfo in &mut patch.lfos {
            lfo.rate_hz = limits::LFO_HZ.clamp(lfo.rate_hz);
            lfo.sync_beats = limits::LFO_SYNC_BEATS.clamp(lfo.sync_beats);
            lfo.fade = limits::LFO_FADE_SECONDS.clamp(lfo.fade);
            for route in &mut lfo.routes {
                route.depth = limits::LFO_DEPTH.clamp(route.depth);
            }
        }
        let eq = &mut patch.eq;
        for gain in [&mut eq.low_db, &mut eq.mid_db, &mut eq.high_db] {
            *gain = limits::EQ_GAIN_DB.clamp(*gain);
        }
        eq.low_hz = limits::EQ_LOW_HZ.clamp(eq.low_hz);
        eq.mid_hz = limits::EQ_MID_HZ.clamp(eq.mid_hz);
        eq.high_hz = limits::EQ_HIGH_HZ.clamp(eq.high_hz);
        patch.phantom.amount = limits::PHANTOM.clamp(patch.phantom.amount);
        patch.phantom.speaker_hz = limits::SPEAKER_HZ.clamp(patch.phantom.speaker_hz);
        let voice = &mut patch.voice;
        voice.glide = limits::GLIDE_SECONDS.clamp(voice.glide);
        voice.octave = voice.octave.clamp(-limits::OCTAVES, limits::OCTAVES);
        voice.bend_semitones = limits::BEND_SEMITONES.clamp(voice.bend_semitones);
        patch.level = limits::LEVEL.clamp(patch.level);
        patch
    }
}
