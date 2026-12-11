//! What every effect owes its host: broken input that leaves no trace, Mix 0 that is the input
//! itself at the reported latency, and on the audio thread bounded time per sample whatever the
//! settings and the transport, a reset that costs nothing until the effect has played, and a
//! tail report that covers what it plays once its input stops. Effects that listen to a
//! sidechain owe the same with a key playing.
//!
//! Hosts reset plugins on the audio thread when processing starts (nih-plug does it in CLAP
//! `start_processing`), every plugin of a song at once when it opens. Zeroing whole
//! multi-second delay lines there (megabytes for Pitch and Delay) ran the player's audio
//! thread past its real-time limit, and the kernel ended the player with SIGXCPU.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::signals::*;
use analysis::{noise, peak, sine};
use fx_core::ambience::{Ambience, AmbienceSettings};
use fx_core::chorus::{Chorus, ChorusSettings};
use fx_core::compressor::{Compressor, CompressorSettings};
use fx_core::delay::{Delay, DelaySettings};
use fx_core::drive::{Curve, Drive, DriveSettings};
use fx_core::ducker::{Ducker, DuckerSettings};
use fx_core::effect::{StereoEffect, Transport};
use fx_core::eq::{Eq, EqSettings};
use fx_core::filter::{Filter, FilterSettings};
use fx_core::lfo::{LfoRate, LfoWave};
use fx_core::pitch::{Pitch, PitchSettings};
use fx_core::reverb::{Reverb, ReverbSettings};
use fx_core::svf::{FilterMode, Slope};
use fx_core::tape::{Tape, TapeSettings};
use fx_core::tempo::NoteDivision;
use fx_core::tremolo::{Tremolo, TremoloMode, TremoloSettings};
use fx_core::utility::{Utility, UtilitySettings};
use fx_core::vintage_reverb::{VintageMode, VintageReverb, VintageReverbSettings};
use fx_core::voice::{Scale, TuneTo, Voice, VoiceSettings};

/// `test` for every effect, with settings that keep it busy (long lines, feedback, shifting).
macro_rules! each_effect {
    ($test:ident) => {
        vec![
            ("filter", $test::<Filter>(&busy_filter())),
            ("delay", $test::<Delay>(&busy_delay())),
            ("reverb", $test::<Reverb>(&ReverbSettings::default())),
            ("chorus", $test::<Chorus>(&ChorusSettings::default())),
            ("drive", $test::<Drive>(&DriveSettings::default())),
            (
                "compressor",
                $test::<Compressor>(&CompressorSettings::default()),
            ),
            ("eq", $test::<Eq>(&EqSettings::default())),
            ("utility", $test::<Utility>(&UtilitySettings::default())),
            ("pitch", $test::<Pitch>(&busy_pitch())),
            ("vintage reverb", $test::<VintageReverb>(&busy_vintage())),
            (
                "vintage tap delay",
                $test::<VintageReverb>(&VintageReverbSettings {
                    mode: VintageMode::TapDelay,
                    ..busy_vintage()
                }),
            ),
            ("ambience", $test::<Ambience>(&AmbienceSettings::default())),
            ("tremolo", $test::<Tremolo>(&busy_tremolo())),
            ("tape", $test::<Tape>(&busy_tape())),
            ("ducker", $test::<Ducker>(&busy_ducker())),
            ("voice", $test::<Voice>(&busy_voice())),
        ]
    };
}

/// `test` for every effect that listens to a sidechain key, listening to it.
macro_rules! each_keyed_effect {
    ($test:ident) => {
        vec![
            ("ducker", $test::<Ducker>(&busy_ducker())),
            (
                "ducker listening",
                $test::<Ducker>(&DuckerSettings {
                    listen: true,
                    ..busy_ducker()
                }),
            ),
            (
                "compressor on its sidechain",
                $test::<Compressor>(&CompressorSettings {
                    sidechain: true,
                    ..CompressorSettings::default()
                }),
            ),
            ("voice", $test::<Voice>(&busy_voice())),
        ]
    };
}

fn busy_ducker() -> DuckerSettings {
    DuckerSettings {
        threshold_db: -60.0,
        depth_db: 48.0,
        attack_ms: 0.1,
        hold_ms: 0.0,
        release_ms: 10.0,
        key_filter_hz: 100.0,
        listen: false,
    }
}

fn busy_voice() -> VoiceSettings {
    VoiceSettings {
        gender: 0.5,
        breath: 0.5,
        semitones: 7.0,
        formant: -4.0,
        amount: 1.0,
        attack_ms: 0.0,
        smooth_ms: 0.0,
        vocode: 0.5,
        ..VoiceSettings::default()
    }
}

fn busy_tremolo() -> TremoloSettings {
    TremoloSettings {
        mode: TremoloMode::AutoPan,
        rate: LfoRate::Hz(20.0),
        depth: 1.0,
        shape: 1.0,
        ..TremoloSettings::default()
    }
}

fn busy_tape() -> TapeSettings {
    TapeSettings {
        wow: 1.0,
        flutter: 1.0,
        saturation: 1.0,
        ..TapeSettings::default()
    }
}

fn busy_filter() -> FilterSettings {
    FilterSettings {
        lfo_amount: 2.0,
        drive_db: 12.0,
        ..FilterSettings::default()
    }
}

fn busy_delay() -> DelaySettings {
    DelaySettings {
        feedback: 0.9,
        wobble: 0.5,
        ..DelaySettings::default()
    }
}

fn busy_vintage() -> VintageReverbSettings {
    VintageReverbSettings {
        mode: VintageMode::Plate,
        time_s: 4.0,
        ..VintageReverbSettings::default()
    }
}

fn busy_pitch() -> PitchSettings {
    PitchSettings {
        semitones: 7.0,
        spray: 0.5,
        feedback: 0.8,
        ms: 300.0,
        ..PitchSettings::default()
    }
}

/// Fails listing every effect whose result holds a complaint.
fn assert_none(results: Vec<(&str, Option<String>)>) {
    let failures: Vec<String> = results
        .into_iter()
        .filter_map(|(name, result)| result.map(|why| format!("{name}: {why}")))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

const BROKEN: [(usize, f32); 3] = [
    (1000, f32::NAN),
    (1001, f32::INFINITY),
    (1500, f32::NEG_INFINITY),
];

/// None if a tone with broken samples comes out exactly like the same tone with silence in
/// their place.
fn broken_input_leaves_no_trace<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let clean = sine(440.0, 0.25, RATE as usize, RATE);
    let mut silenced = clean.clone();
    let mut broken = clean;
    for (at, value) in BROKEN {
        silenced[at] = 0.0;
        broken[at] = value;
    }
    let expected = run_mono(&mut E::new(RATE), settings, &silenced);
    let got = run_mono(&mut E::new(RATE), settings, &broken);
    for (channel, (got, expected)) in got.iter().zip(&expected).enumerate() {
        if let Some(at) = got.iter().zip(expected).position(|(g, e)| g != e) {
            let not_finite = got.iter().filter(|s| !s.is_finite()).count();
            return Some(format!(
                "channel {channel} differs from sample {at} on ({} instead of {}); \
                 {not_finite} samples are not finite",
                got[at], expected[at]
            ));
        }
    }
    None
}

/// None if a tone keyed by noise, both with broken samples, comes out exactly like the same
/// with silence in their place.
fn broken_keys_leave_no_trace<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let input = sine(440.0, 0.25, RATE as usize, RATE);
    let key = noise(0.5, RATE as usize, 9);
    let (mut silenced, mut broken) = ([input.clone(), key.clone()], [input, key]);
    for (at, value) in BROKEN {
        for signal in 0..2 {
            silenced[signal][at + 100 * signal] = 0.0;
            broken[signal][at + 100 * signal] = value;
        }
    }
    let expected = run_keyed(&mut E::new(RATE), settings, &silenced[0], &silenced[1]);
    let got = run_keyed(&mut E::new(RATE), settings, &broken[0], &broken[1]);
    (got != expected).then(|| {
        let not_finite = got.iter().flatten().filter(|s| !s.is_finite()).count();
        format!("differs from silence in their place; {not_finite} samples are not finite")
    })
}

#[test]
fn broken_samples_in_the_input_or_the_key_become_silence_and_leave_no_trace() {
    let mut results = each_effect!(broken_input_leaves_no_trace);
    results.extend(each_keyed_effect!(broken_keys_leave_no_trace));
    assert_none(results);
}

/// None if the effect at `settings` (Mix 0) puts out its input exactly, as late as it reports.
fn dry_at_mix_zero<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let input = noise(0.5, RATE as usize, 5);
    let mut effect = E::new(RATE);
    let latency = effect.latency_samples() as usize;
    let late = [&vec![0.0; latency], &input[..input.len() - latency]].concat();
    let output = run_mono(&mut effect, settings, &input);
    let differ = output.iter().any(|channel| *channel != late);
    differ.then(|| format!("not the input {latency} samples late"))
}

/// Drive's dry signal passes the oversampling filters along with the wet one, so it is not
/// bit-exact; EQ, Utility, Tremolo and the Ducker have no mix.
#[test]
fn mix_zero_is_the_input_at_the_reported_latency() {
    assert_none(vec![
        (
            "filter",
            dry_at_mix_zero::<Filter>(&FilterSettings {
                mix: 0.0,
                ..busy_filter()
            }),
        ),
        (
            "delay",
            dry_at_mix_zero::<Delay>(&DelaySettings {
                mix: 0.0,
                ..busy_delay()
            }),
        ),
        (
            "reverb",
            dry_at_mix_zero::<Reverb>(&ReverbSettings {
                mix: 0.0,
                ..ReverbSettings::default()
            }),
        ),
        (
            "chorus",
            dry_at_mix_zero::<Chorus>(&ChorusSettings {
                mix: 0.0,
                ..ChorusSettings::default()
            }),
        ),
        (
            "compressor",
            dry_at_mix_zero::<Compressor>(&CompressorSettings {
                mix: 0.0,
                ..CompressorSettings::default()
            }),
        ),
        (
            "pitch",
            dry_at_mix_zero::<Pitch>(&PitchSettings {
                mix: 0.0,
                ..busy_pitch()
            }),
        ),
        (
            "vintage reverb",
            dry_at_mix_zero::<VintageReverb>(&VintageReverbSettings {
                mix: 0.0,
                ..busy_vintage()
            }),
        ),
        (
            "ambience",
            dry_at_mix_zero::<Ambience>(&AmbienceSettings {
                mix: 0.0,
                ..AmbienceSettings::default()
            }),
        ),
        (
            "tape",
            dry_at_mix_zero::<Tape>(&TapeSettings {
                mix: 0.0,
                ..busy_tape()
            }),
        ),
        (
            "voice",
            dry_at_mix_zero::<Voice>(&VoiceSettings {
                mix: 0.0,
                ..busy_voice()
            }),
        ),
    ]);
}

/// Resets per timing; the fastest of [`TRIALS`] counts, so a preempted trial does not.
const RESETS: usize = 200;
const TRIALS: usize = 5;
/// Zeroing a Pitch's or Delay's lines took 0.1 ms per reset with the memory mapped and
/// cached (milliseconds on first touch), so [`RESETS`] took 20 ms or more; resetting state
/// that is already silent takes microseconds.
const RESETS_MAX: Duration = Duration::from_millis(2);

/// The fastest of [`TRIALS`] runs of [`RESETS`] resets.
fn reset_time<E: StereoEffect>(effect: &mut E) -> Duration {
    (0..TRIALS)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..RESETS {
                effect.reset();
            }
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// None if resetting a fresh effect, and one that has played a block since, is cheap.
fn cheap_resets<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let mut effect = E::new(RATE);
    let fresh = reset_time(&mut effect);
    let noise = noise(0.5, BLOCK, 7);
    run_mono(&mut effect, settings, &noise);
    effect.reset();
    let played = reset_time(&mut effect);
    (fresh > RESETS_MAX || played > RESETS_MAX).then(|| {
        format!("{RESETS} resets took {fresh:?} fresh and {played:?} after playing a block")
    })
}

#[test]
fn resets_cost_only_what_was_played() {
    assert_none(each_effect!(cheap_resets));
}

/// A low rate, so the longest lines wrap in a few seconds of test signal.
const LOW_RATE: f32 = 8_000.0;

/// None if the effect is exactly silent after a reset, even once its lines have wrapped.
fn silent_after_reset<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let mut effect = E::new(LOW_RATE);
    // Longer than any line at this rate: the Pitch's and Delay's hold 8 s.
    let noise = noise(0.5, 10 * LOW_RATE as usize, 3);
    run_mono(&mut effect, settings, &noise);
    effect.reset();
    let silence = vec![0.0; 2 * LOW_RATE as usize];
    let output = run_mono(&mut effect, settings, &silence);
    let loudest = peak(&output[0]).max(peak(&output[1]));
    (loudest != 0.0).then(|| format!("silent input came out at up to {loudest} after a reset"))
}

/// None if the effect is exactly silent after a reset that follows a loud key.
fn silent_after_a_keyed_reset<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let mut effect = E::new(RATE);
    let len = RATE as usize;
    run_keyed(
        &mut effect,
        settings,
        &noise(0.5, len, 3),
        &noise(0.9, len, 4),
    );
    effect.reset();
    let silence = vec![0.0; len];
    let output = run_keyed(&mut effect, settings, &silence, &silence);
    let loudest = peak(&output[0]).max(peak(&output[1]));
    (loudest != 0.0).then(|| format!("silence came out at up to {loudest} after a reset"))
}

#[test]
fn a_reset_silences_everything_played_before_and_forgets_the_key() {
    let mut results = each_effect!(silent_after_reset);
    results.extend(each_keyed_effect!(silent_after_a_keyed_reset));
    assert_none(results);
}

/// None if the reported tail lasts as long as the effect keeps sounding once a 100 ms tone has
/// gone through it, and not far longer. A tone, not noise: repeats through fractional delays
/// and shifters lose the highs of noise, which then dies away far sooner.
fn tail_covers_the_sound<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let mut effect = E::new(RATE);
    // The report follows the settings as the effect glides to them.
    run_mono(&mut effect, settings, &[0.0; BLOCK]);
    let input_ends = 4_800 + effect.latency_samples() as usize;
    let len = input_ends + effect.tail_samples() as usize + RATE as usize;
    let mut effect = E::new(RATE);
    let output = run_mono(&mut effect, settings, &burst(440.0, 4_800, len));
    let reported = effect.tail_samples() as usize;
    let sounds = last_audible(&output).saturating_sub(input_ends);
    (sounds >= reported || reported > 3 * sounds + BLOCK)
        .then(|| format!("sounds {sounds} samples after its input, reports {reported}"))
}

/// Every effect with a tail, with settings that make it long.
#[test]
fn the_tail_report_covers_what_sounds_after_the_input() {
    assert_none(vec![
        ("delay", tail_covers_the_sound::<Delay>(&busy_delay())),
        (
            "reverb",
            tail_covers_the_sound::<Reverb>(&ReverbSettings::default()),
        ),
        (
            "chorus",
            tail_covers_the_sound::<Chorus>(&ChorusSettings {
                feedback: 0.8,
                ..ChorusSettings::default()
            }),
        ),
        (
            "pitch",
            // Repeats that climb soon leave the band; falling ones ring on.
            tail_covers_the_sound::<Pitch>(&PitchSettings {
                semitones: -12.0,
                feedback: 0.9,
                ms: 100.0,
                ..PitchSettings::default()
            }),
        ),
        (
            "vintage reverb",
            tail_covers_the_sound::<VintageReverb>(&busy_vintage()),
        ),
        (
            "vintage tap delay",
            tail_covers_the_sound::<VintageReverb>(&VintageReverbSettings {
                mode: VintageMode::TapDelay,
                predelay_ms: 120.0,
                ..busy_vintage()
            }),
        ),
        (
            "ambience",
            tail_covers_the_sound::<Ambience>(&AmbienceSettings {
                bloom_ms: 2_000.0,
                predelay_ms: 250.0,
                ..AmbienceSettings::default()
            }),
        ),
        (
            "hissing tape",
            tail_covers_the_sound::<Tape>(&TapeSettings {
                hiss: 1.0,
                ..busy_tape()
            }),
        ),
    ]);
}

/// What a broken host or a corrupt state could send.
const HOSTILE: [f32; 6] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 0.0];

fn hostile_transports() -> [Transport; 6] {
    [
        Transport::default(),
        Transport {
            bpm: f32::NAN,
            beats: Some(f64::NAN),
        },
        Transport {
            bpm: 0.0,
            beats: Some(f64::INFINITY),
        },
        Transport {
            bpm: f32::INFINITY,
            beats: Some(-1e300),
        },
        Transport {
            bpm: -120.0,
            beats: Some(1e300),
        },
        Transport {
            bpm: 1e30,
            beats: None,
        },
    ]
}

/// A synced time in beats for a hostile `v`; none at 0, so both kinds are tried.
fn hostile_beats(v: f32) -> Option<f64> {
    (v != 0.0).then_some(v as f64)
}

/// Every setting at `v`, and every switch at its busiest.
fn hostile_settings(v: f32) -> HostileSettings {
    HostileSettings {
        filter: [LfoRate::Hz(v), LfoRate::Synced(NoteDivision::ThirtySecond)].map(|lfo_rate| {
            FilterSettings {
                mode: FilterMode::Notch,
                slope: Slope::Db24,
                cutoff_hz: v,
                resonance: v,
                drive_db: v,
                lfo_amount: v,
                lfo_wave: LfoWave::SampleHold,
                lfo_rate,
                lfo_stereo_degrees: v,
                mix: v,
            }
        }),
        delay: [false, true].map(|sync| DelaySettings {
            sync,
            steps: [0, u32::MAX],
            step: NoteDivision::SixtyFourth,
            ms: [v, v],
            feedback: v,
            pingpong: true,
            lowcut_hz: v,
            highcut_hz: v,
            wobble: v,
            mix: v,
        }),
        reverb: ReverbSettings {
            decay_s: v,
            size: v,
            predelay_ms: v,
            predelay_beats: hostile_beats(v),
            damp_hz: v,
            lowcut_hz: v,
            width: v,
            mix: v,
        },
        chorus: [LfoRate::Hz(v), LfoRate::Synced(NoteDivision::SixtyFourth)].map(|rate| {
            ChorusSettings {
                voices: u32::MAX,
                rate,
                depth: v,
                delay_ms: v,
                feedback: v,
                spread: v,
                mix: v,
            }
        }),
        ducker: [false, true].map(|listen| DuckerSettings {
            threshold_db: v,
            depth_db: v,
            attack_ms: v,
            hold_ms: v,
            release_ms: v,
            key_filter_hz: v,
            listen,
        }),
        tremolo: [LfoRate::Hz(v), LfoRate::Synced(NoteDivision::SixtyFourth)].map(|rate| {
            TremoloSettings {
                mode: TremoloMode::AutoPan,
                rate,
                depth: v,
                shape: v,
                stereo_degrees: v,
                out_db: v,
            }
        }),
        tape: TapeSettings {
            wow: v,
            flutter: v,
            saturation: v,
            tone_hz: v,
            hiss: v,
            out_db: v,
            mix: v,
        },
        drive: DriveSettings {
            curve: Curve::Fold,
            drive_db: v,
            tone: v,
            out_db: v,
            mix: v,
        },
        compressor: CompressorSettings {
            threshold_db: v,
            ratio: v,
            attack_ms: v,
            release_ms: v,
            knee_db: v,
            makeup_db: v,
            mix: v,
            sidechain: true,
        },
        eq: EqSettings {
            lowcut_hz: v,
            low_hz: v,
            low_db: v,
            mid_hz: v,
            mid_db: v,
            mid_q: v,
            high_hz: v,
            high_db: v,
            highcut_hz: v,
            out_db: v,
        },
        utility: UtilitySettings {
            gain_db: v,
            pan: v,
            width: v,
        },
        pitch: [false, true].map(|sync| PitchSettings {
            semitones: v,
            cents: v,
            grain_ms: v,
            spray: v,
            sync,
            steps: u32::MAX,
            step: NoteDivision::SixteenthTriplet,
            ms: v,
            feedback: v,
            mix: v,
        }),
        vintage: [VintageMode::Plate, VintageMode::TapDelay].map(|mode| VintageReverbSettings {
            mode,
            time_s: v,
            predelay_ms: v,
            predelay_beats: hostile_beats(v),
            tap_beats: hostile_beats(v),
            tone_hz: v,
            // A saturating cast: NaN and below 0 become 0, the rest up to u32::MAX.
            bits: v as u32,
            rate_hz: v,
            width: v,
            mix: v,
        }),
        ambience: AmbienceSettings {
            size: v,
            decay_s: v,
            warmth: v,
            highcut_hz: v,
            lowcut_hz: v,
            bloom_ms: v,
            drift: v,
            predelay_ms: v,
            predelay_beats: hostile_beats(v),
            width: v,
            mix: v,
        },
        voice: [TuneTo::Sidechain, TuneTo::Semitones, TuneTo::Scale].map(|tune_to| VoiceSettings {
            gender: v,
            body: v,
            colour: v,
            breath: v,
            semitones: v,
            cents: v,
            formant: v,
            tune_to,
            amount: v,
            reach: v,
            attack_ms: v,
            smooth_ms: v,
            release_ms: v,
            notes: u32::MAX,
            key: u32::MAX,
            scale: Scale::MinorPentatonic,
            vocode: v,
            mix: v,
        }),
    }
}

struct HostileSettings {
    filter: [FilterSettings; 2],
    delay: [DelaySettings; 2],
    reverb: ReverbSettings,
    chorus: [ChorusSettings; 2],
    tremolo: [TremoloSettings; 2],
    ducker: [DuckerSettings; 2],
    tape: TapeSettings,
    drive: DriveSettings,
    compressor: CompressorSettings,
    eq: EqSettings,
    utility: UtilitySettings,
    pitch: [PitchSettings; 2],
    vintage: [VintageReverbSettings; 2],
    ambience: AmbienceSettings,
    voice: [VoiceSettings; 3],
}

/// Block sizes from a single sample to far beyond any host buffer.
const BLOCKS: [usize; 4] = [1, 7, 512, 16_384];

/// Plays noise through a fresh effect with `settings`, in every block size and under every
/// transport. None if every output sample is finite.
fn survives<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    survives_with::<E>(settings, None)
}

/// [`survives`] keyed by loud noise with broken and huge samples in it.
fn survives_keyed<E: StereoEffect>(settings: &E::Settings) -> Option<String> {
    let mut key = noise(0.9, BLOCKS.iter().sum(), 12);
    for (at, value) in BROKEN.iter().chain(&[(2_000, 1e30), (2_001, -1e30)]) {
        key[*at] = *value;
    }
    survives_with::<E>(settings, Some(&key))
}

fn survives_with<E: StereoEffect>(settings: &E::Settings, key: Option<&[f32]>) -> Option<String> {
    let mut effect = E::new(RATE);
    let noise = noise(0.5, BLOCKS.iter().sum(), 11);
    for transport in hostile_transports() {
        let mut start = 0;
        for block in BLOCKS {
            let input = &noise[start..start + block];
            let key = key.map_or(&[][..], |key| &key[start..start + block]);
            start += block;
            let (mut left, mut right) = (input.to_vec(), input.to_vec());
            effect.set(settings);
            effect.process_keyed(&mut left, &mut right, key, key, &transport);
            if let Some(bad) = left.iter().chain(&right).find(|s| !s.is_finite()) {
                return Some(format!("{bad} out with {transport:?}, block {block}"));
            }
        }
    }
    None
}

/// Every effect with every hostile value; failures as "name at value: why".
fn hostile_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for v in HOSTILE {
        let s = hostile_settings(v);
        let mut results = Vec::new();
        for sync in 0..2 {
            let name = |effect| format!("{effect} (synced {sync})");
            results.push((name("filter"), survives::<Filter>(&s.filter[sync])));
            results.push((name("delay"), survives::<Delay>(&s.delay[sync])));
            results.push((name("pitch"), survives::<Pitch>(&s.pitch[sync])));
            results.push((
                format!("vintage reverb ({:?})", s.vintage[sync].mode),
                survives::<VintageReverb>(&s.vintage[sync]),
            ));
            results.push((name("chorus"), survives::<Chorus>(&s.chorus[sync])));
            results.push((name("tremolo"), survives::<Tremolo>(&s.tremolo[sync])));
            let listening = |effect| format!("{effect} (listening {sync})");
            results.push((listening("ducker"), survives::<Ducker>(&s.ducker[sync])));
            results.push((
                listening("keyed ducker"),
                survives_keyed::<Ducker>(&s.ducker[sync]),
            ));
        }
        for voice in &s.voice {
            let tuned = format!("voice ({:?})", voice.tune_to);
            results.push((tuned.clone(), survives::<Voice>(voice)));
            results.push((format!("keyed {tuned}"), survives_keyed::<Voice>(voice)));
        }
        results.push(("tape".into(), survives::<Tape>(&s.tape)));
        results.push(("ambience".into(), survives::<Ambience>(&s.ambience)));
        results.push(("reverb".into(), survives::<Reverb>(&s.reverb)));
        results.push(("drive".into(), survives::<Drive>(&s.drive)));
        results.push(("compressor".into(), survives::<Compressor>(&s.compressor)));
        results.push((
            "keyed compressor".into(),
            survives_keyed::<Compressor>(&s.compressor),
        ));
        results.push(("eq".into(), survives::<Eq>(&s.eq)));
        results.push(("utility".into(), survives::<Utility>(&s.utility)));
        failures.extend(
            results
                .into_iter()
                .filter_map(|(name, why)| why.map(|why| format!("{name} at {v}: {why}"))),
        );
    }
    failures
}

/// Far more than the work takes even unoptimised; an effect stuck in a loop never finishes.
const HOSTILE_DEADLINE: Duration = Duration::from_secs(120);

#[test]
fn hostile_settings_and_transport_take_bounded_time_and_stay_finite() {
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || done.send(hostile_failures()));
    let failures = match finished.recv_timeout(HOSTILE_DEADLINE) {
        Ok(failures) => failures,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("an effect never finished: stuck in a loop"),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("an effect panicked (see above)"),
    };
    assert!(failures.is_empty(), "{failures:#?}");
}
