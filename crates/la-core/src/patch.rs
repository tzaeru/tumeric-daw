//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! Four partials in two pairs (1+2 and 3+4), each pair combined by its structure, and a common
//! section. `Patch::default()` is the init patch: partial 1 is a saw through a resonant low-pass
//! with a filter envelope, partial 2 a short PCM breath on the attack, and pair 2 is off.

use crate::limits;

/// Where a partial's signal comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// A band-limited square or saw.
    #[default]
    Synth,
    /// One of the built-in PCM transients or loops.
    Pcm,
}

/// The synth waves. Pulse width narrows both: the square's high part and the saw's ramp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wave {
    #[default]
    Square,
    Saw,
}

/// The built-in PCM set, synthesized once at startup (see `pcm`). Transients play once and
/// end; loops repeat for as long as the note sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PcmWave {
    #[default]
    Breath,
    Pluck,
    Hammer,
    Mallet,
    BowScrape,
    BrassBlat,
    BellStrike,
    FluteChiff,
    Thump,
    Noise,
    Choir,
    Buzz,
}

impl PcmWave {
    pub const ALL: [Self; 12] = [
        Self::Breath,
        Self::Pluck,
        Self::Hammer,
        Self::Mallet,
        Self::BowScrape,
        Self::BrassBlat,
        Self::BellStrike,
        Self::FluteChiff,
        Self::Thump,
        Self::Noise,
        Self::Choir,
        Self::Buzz,
    ];

    pub fn is_loop(self) -> bool {
        matches!(self, Self::Noise | Self::Choir | Self::Buzz)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Breath => "Breath",
            Self::Pluck => "Pluck",
            Self::Hammer => "Hammer",
            Self::Mallet => "Mallet",
            Self::BowScrape => "Bow scrape",
            Self::BrassBlat => "Brass blat",
            Self::BellStrike => "Bell strike",
            Self::FluteChiff => "Flute chiff",
            Self::Thump => "Thump",
            Self::Noise => "Noise",
            Self::Choir => "Choir",
            Self::Buzz => "Buzz",
        }
    }

    /// Its place in `ALL`, which lists the variants in declaration order.
    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// How the two partials of a pair combine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Structure {
    /// Both partials summed, each at its own pan.
    #[default]
    Mix,
    /// The first partial ring-modulated by the second: only the product is heard, at the first
    /// partial's pan.
    Ring,
    /// The product plus the first partial, at the first partial's pan.
    RingDry,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceMode {
    /// Up to `MAX_VOICES` notes at once.
    #[default]
    Poly,
    /// One note at a time. A key pressed while another is held glides there (portamento)
    /// without restarting the envelopes; a detached note starts over.
    Legato,
}

/// The wave generator of one partial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavePatch {
    pub source: Source,
    pub wave: Wave,
    pub pcm: PcmWave,
    /// 0..1: 0 is a square (or a plain saw), 1 the narrowest pulse (or the steepest ramp).
    pub pulse_width: f32,
    /// -1..1: added to the pulse width at full velocity, scaled by velocity.
    pub pulse_width_velocity: f32,
    /// 0..1: the LFO's swing of the pulse width, either way.
    pub pulse_width_lfo: f32,
}

impl Default for WavePatch {
    fn default() -> Self {
        Self {
            source: Source::Synth,
            wave: Wave::Square,
            pcm: PcmWave::Breath,
            pulse_width: 0.0,
            pulse_width_velocity: 0.0,
            pulse_width_lfo: 0.0,
        }
    }
}

/// A linear rise from 0 to `depth` semitones over `attack`, then an exponential fall that lands
/// back on the note in `decay`. Runs once per note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchEnvelopePatch {
    pub depth: f32,
    pub attack: f32,
    pub decay: f32,
}

impl Default for PitchEnvelopePatch {
    fn default() -> Self {
        Self {
            depth: 0.0,
            attack: 0.0,
            decay: 0.1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchPatch {
    /// Semitones, ±36.
    pub coarse: i32,
    pub fine_cents: f32,
    /// 0..2: how far the pitch moves per semitone of the key, around C4. 0 holds a fixed pitch.
    pub key_follow: f32,
    /// LFO vibrato depth in cents (peak).
    pub vibrato_cents: f32,
    pub envelope: PitchEnvelopePatch,
}

impl Default for PitchPatch {
    fn default() -> Self {
        Self {
            coarse: 0,
            fine_cents: 0.0,
            key_follow: 1.0,
            vibrato_cents: 0.0,
            envelope: PitchEnvelopePatch::default(),
        }
    }
}

/// Attack, decay to sustain, release. Times in seconds, sustain 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdsrPatch {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

/// The time-variant filter: a resonant 12 dB/octave low-pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvfPatch {
    /// Cutoff at C4 with the envelope at rest and full velocity.
    pub cutoff_hz: f32,
    /// 0..1: from no peak to a ringing one.
    pub resonance: f32,
    /// 0..2: octaves the cutoff moves per octave of the note away from C4.
    pub key_follow: f32,
    /// 0..1: at 1, velocity 0 lowers the cutoff by `FILTER_VELOCITY_OCTAVES`, linearly.
    pub velocity: f32,
    /// How far the envelope moves the cutoff at its peak, ±8 octaves.
    pub envelope_octaves: f32,
    pub envelope: AdsrPatch,
}

impl Default for TvfPatch {
    fn default() -> Self {
        Self {
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            key_follow: 0.0,
            velocity: 0.0,
            envelope_octaves: 0.0,
            envelope: AdsrPatch {
                attack: 0.002,
                decay: 0.3,
                sustain: 0.0,
                release: 0.3,
            },
        }
    }
}

/// The amplifier's envelope: a linear attack to full level, a decay to the break level, a
/// second decay to sustain, and a release. Decays and the release are exponential curves that
/// land on their target at the set time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvaEnvelopePatch {
    pub attack: f32,
    pub decay1: f32,
    pub break_level: f32,
    pub decay2: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for TvaEnvelopePatch {
    fn default() -> Self {
        Self {
            attack: 0.005,
            decay1: 0.2,
            break_level: 1.0,
            decay2: 0.5,
            sustain: 1.0,
            release: 0.2,
        }
    }
}

/// The time-variant amplifier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvaPatch {
    pub level: f32,
    /// 0: velocity is ignored; 1: the level follows velocity linearly.
    pub velocity: f32,
    /// -1 (left) to 1 (right), constant power.
    pub pan: f32,
    pub envelope: TvaEnvelopePatch,
    /// 0..1: TVA and TVF envelope times shrink by `2^(time_key_follow · octaves above C4)`.
    pub time_key_follow: f32,
}

impl Default for TvaPatch {
    fn default() -> Self {
        Self {
            level: 1.0,
            velocity: 0.5,
            pan: 0.0,
            envelope: TvaEnvelopePatch::default(),
            time_key_follow: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartialPatch {
    /// A partial that is off is silent and runs nothing; switched on under a held note it
    /// starts as if just played.
    pub enabled: bool,
    pub wave: WavePatch,
    pub pitch: PitchPatch,
    pub tvf: TvfPatch,
    pub tva: TvaPatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommonPatch {
    pub lfo_rate_hz: f32,
    /// The LFO follows the host tempo instead of `lfo_rate_hz`.
    pub lfo_sync: bool,
    /// Beats (quarter notes) per LFO cycle when synced.
    pub lfo_beats: f32,
    /// The LFO fades in over this many seconds after each note starts.
    pub lfo_delay: f32,
    pub mode: VoiceMode,
    /// Legato: seconds to glide to a tied note.
    pub portamento: f32,
    /// Linear master gain.
    pub volume: f32,
    pub tune_cents: f32,
    /// 0..1: brings in the era's converter (lower rate, fewer bits, an output low-pass).
    pub vintage: f32,
}

impl Default for CommonPatch {
    fn default() -> Self {
        Self {
            lfo_rate_hz: 5.0,
            lfo_sync: false,
            lfo_beats: 0.25,
            lfo_delay: 0.5,
            mode: VoiceMode::Poly,
            portamento: 0.1,
            // -12 dB: a four-note chord at full velocity stays below full scale.
            volume: 0.25,
            tune_cents: 0.0,
            vintage: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub partials: [PartialPatch; 4],
    /// Pair 1 (partials 1 and 2) and pair 2 (partials 3 and 4).
    pub structures: [Structure; 2],
    pub common: CommonPatch,
}

impl Default for Patch {
    fn default() -> Self {
        let filtered_saw = PartialPatch {
            enabled: true,
            wave: WavePatch {
                wave: Wave::Saw,
                ..WavePatch::default()
            },
            pitch: PitchPatch::default(),
            tvf: TvfPatch {
                cutoff_hz: 500.0,
                resonance: 0.35,
                key_follow: 0.5,
                velocity: 0.3,
                envelope_octaves: 3.0,
                envelope: AdsrPatch {
                    attack: 0.002,
                    decay: 0.5,
                    sustain: 0.3,
                    release: 0.3,
                },
            },
            tva: TvaPatch {
                level: 0.8,
                envelope: TvaEnvelopePatch {
                    attack: 0.005,
                    decay1: 0.3,
                    break_level: 0.8,
                    decay2: 2.0,
                    sustain: 0.6,
                    release: 0.3,
                },
                ..TvaPatch::default()
            },
        };
        let breath = PartialPatch {
            enabled: true,
            wave: WavePatch {
                source: Source::Pcm,
                pcm: PcmWave::Breath,
                ..WavePatch::default()
            },
            pitch: PitchPatch::default(),
            tvf: TvfPatch::default(),
            tva: TvaPatch {
                level: 0.5,
                envelope: TvaEnvelopePatch {
                    attack: 0.0,
                    decay1: 0.25,
                    break_level: 0.0,
                    decay2: 0.0,
                    sustain: 0.0,
                    release: 0.1,
                },
                ..TvaPatch::default()
            },
        };
        // Pair 2, off: a square, and a square an octave up a few cents sharp.
        let square = PartialPatch {
            enabled: false,
            tvf: TvfPatch {
                cutoff_hz: 2_000.0,
                key_follow: 1.0,
                ..TvfPatch::default()
            },
            tva: TvaPatch {
                level: 0.4,
                ..TvaPatch::default()
            },
            ..PartialPatch::default()
        };
        let octave = PartialPatch {
            pitch: PitchPatch {
                coarse: 12,
                fine_cents: 6.0,
                ..PitchPatch::default()
            },
            tva: TvaPatch {
                level: 0.3,
                ..TvaPatch::default()
            },
            ..square
        };
        Self {
            partials: [filtered_saw, breath, square, octave],
            structures: [Structure::Mix; 2],
            common: CommonPatch::default(),
        }
    }
}

impl Patch {
    /// A copy with every value clamped into `limits` and NaNs replaced.
    pub fn sanitized(&self) -> Self {
        let mut patch = *self;
        for partial in &mut patch.partials {
            partial.sanitize();
        }
        patch.common.sanitize();
        patch
    }
}

impl PartialPatch {
    fn sanitize(&mut self) {
        let wave = &mut self.wave;
        wave.pulse_width = limits::PULSE_WIDTH.clamp(wave.pulse_width);
        wave.pulse_width_velocity = limits::PULSE_WIDTH_VELOCITY.clamp(wave.pulse_width_velocity);
        wave.pulse_width_lfo = limits::PULSE_WIDTH_LFO.clamp(wave.pulse_width_lfo);

        let pitch = &mut self.pitch;
        let coarse = limits::COARSE_SEMITONES;
        pitch.coarse = pitch.coarse.clamp(-coarse, coarse);
        pitch.fine_cents = limits::FINE_CENTS.clamp(pitch.fine_cents);
        pitch.key_follow = limits::PITCH_KEY_FOLLOW.clamp(pitch.key_follow);
        pitch.vibrato_cents = limits::VIBRATO_CENTS.clamp(pitch.vibrato_cents);
        let envelope = &mut pitch.envelope;
        envelope.depth = limits::PITCH_ENVELOPE_SEMITONES.clamp(envelope.depth);
        envelope.attack = limits::ENVELOPE_SECONDS.clamp(envelope.attack);
        envelope.decay = limits::ENVELOPE_SECONDS.clamp(envelope.decay);

        let tvf = &mut self.tvf;
        tvf.cutoff_hz = limits::CUTOFF_HZ.clamp(tvf.cutoff_hz);
        tvf.resonance = limits::RESONANCE.clamp(tvf.resonance);
        tvf.key_follow = limits::FILTER_KEY_FOLLOW.clamp(tvf.key_follow);
        tvf.velocity = limits::FILTER_VELOCITY.clamp(tvf.velocity);
        tvf.envelope_octaves = limits::FILTER_ENVELOPE_OCTAVES.clamp(tvf.envelope_octaves);
        let envelope = &mut tvf.envelope;
        envelope.attack = limits::ENVELOPE_SECONDS.clamp(envelope.attack);
        envelope.decay = limits::ENVELOPE_SECONDS.clamp(envelope.decay);
        envelope.sustain = limits::ENVELOPE_LEVEL.clamp(envelope.sustain);
        envelope.release = limits::ENVELOPE_SECONDS.clamp(envelope.release);

        let tva = &mut self.tva;
        tva.level = limits::LEVEL.clamp(tva.level);
        tva.velocity = limits::VELOCITY_SENSITIVITY.clamp(tva.velocity);
        tva.pan = limits::PAN.clamp(tva.pan);
        tva.time_key_follow = limits::TIME_KEY_FOLLOW.clamp(tva.time_key_follow);
        let envelope = &mut tva.envelope;
        for time in [
            &mut envelope.attack,
            &mut envelope.decay1,
            &mut envelope.decay2,
            &mut envelope.release,
        ] {
            *time = limits::ENVELOPE_SECONDS.clamp(*time);
        }
        envelope.break_level = limits::ENVELOPE_LEVEL.clamp(envelope.break_level);
        envelope.sustain = limits::ENVELOPE_LEVEL.clamp(envelope.sustain);
    }
}

impl CommonPatch {
    fn sanitize(&mut self) {
        self.lfo_rate_hz = limits::LFO_HZ.clamp(self.lfo_rate_hz);
        self.lfo_beats = limits::LFO_SYNC_BEATS.clamp(self.lfo_beats);
        self.lfo_delay = limits::LFO_DELAY_SECONDS.clamp(self.lfo_delay);
        self.portamento = limits::PORTAMENTO_SECONDS.clamp(self.portamento);
        self.volume = limits::VOLUME.clamp(self.volume);
        self.tune_cents = limits::TUNE_CENTS.clamp(self.tune_cents);
        self.vintage = limits::VINTAGE.clamp(self.vintage);
    }
}
