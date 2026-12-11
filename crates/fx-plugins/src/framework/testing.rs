//! Every effect's params against the plugin contract (`ableton-import.md`), written out here
//! independently of the params structs, every editor against its window, and every effect's
//! factory presets against its params.

use std::collections::HashSet;

use nih_plug::prelude::{Enum, Param, ParamPtr, Params};
use plugin_ui::egui::{Pos2, Rect, vec2};
use plugin_ui::presets::INIT;
use plugin_ui::testing::Headless;
use plugin_ui::theme::SPACING;

use super::editor::draw;
use super::live::History;
use super::{Effect, PresetParams};
use crate::ambience::AmbienceEffect;
use crate::chorus::ChorusEffect;
use crate::compressor::CompressorEffect;
use crate::delay::DelayEffect;
use crate::drive::DriveEffect;
use crate::ducker::DuckerEffect;
use crate::eq::EqEffect;
use crate::filter::FilterEffect;
use crate::pitch::PitchEffect;
use crate::reverb::ReverbEffect;
use crate::tape::TapeEffect;
use crate::tremolo::TremoloEffect;
use crate::utility::UtilityEffect;
use crate::vintage_reverb::VintageReverbEffect;
use crate::voice::VoiceEffect;

/// One contract row: the param's kind, range and default in plain units.
enum Spec {
    Float {
        min: f32,
        max: f32,
        default: f32,
    },
    Int {
        min: i32,
        max: i32,
        default: i32,
    },
    Bool(bool),
    /// Every variant id in order, and the default's id.
    Enum(&'static [&'static str], &'static str),
}

fn float(min: f32, max: f32, default: f32) -> Spec {
    Spec::Float { min, max, default }
}

fn int(min: i32, max: i32, default: i32) -> Spec {
    Spec::Int { min, max, default }
}

const DIVISIONS: &[&str] = &[
    "8bar", "4bar", "2bar", "1", "2", "4d", "4", "4t", "8d", "8", "8t", "16", "16t", "32", "32t",
    "64",
];
const SWEEP_DIVISIONS: &[&str] = &[
    "8bar", "4bar", "2bar", "1", "2", "4d", "4", "4t", "8d", "8", "8t", "16",
];
const GRID: &[&str] = &["16", "16t", "32", "64"];
const PREDELAY_DIVISIONS: &[&str] = &["0", "64", "32t", "32", "16t", "16", "8t", "8"];
const ECHO_DIVISIONS: &[&str] = &["32", "16t", "16", "8t", "8", "4t", "8d", "4"];

/// Asserts the effect has exactly these params (by id) with these kinds, ranges and defaults.
fn assert_contract<E: Effect>(contract: &[(&str, Spec)]) {
    let params = E::Params::default();
    let map = params.param_map();
    let mut ids: Vec<&str> = map.iter().map(|(id, _, _)| id.as_str()).collect();
    let mut expected: Vec<&str> = contract.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    expected.sort_unstable();
    assert_eq!(ids, expected, "{}: param ids", E::NAME);

    for (id, spec) in contract {
        let (_, ptr, _) = map
            .iter()
            .find(|(candidate, _, _)| candidate == id)
            .unwrap();
        // SAFETY: the pointers come from `params`, which outlives this loop.
        unsafe { check_param(E::NAME, id, *ptr, spec) };
    }
}

unsafe fn check_param(plugin: &str, id: &str, ptr: ParamPtr, spec: &Spec) {
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-4 * b.abs().max(1.0);
    let (min, max, default) = unsafe {
        (
            ptr.preview_plain(0.0),
            ptr.preview_plain(1.0),
            ptr.default_plain_value(),
        )
    };
    let numbers = |want: [f32; 3]| {
        assert!(
            close(min, want[0]) && close(max, want[1]) && close(default, want[2]),
            "{plugin} {id}: range {min}..{max} default {default}, contract {want:?}"
        );
    };
    match (ptr, spec) {
        (ParamPtr::FloatParam(_), Spec::Float { min, max, default }) => {
            numbers([*min, *max, *default])
        }
        (ParamPtr::IntParam(_), Spec::Int { min, max, default }) => {
            numbers([*min as f32, *max as f32, *default as f32])
        }
        (ParamPtr::BoolParam(_), Spec::Bool(want)) => {
            assert_eq!(default, *want as u8 as f32, "{plugin} {id}: default");
        }
        (ParamPtr::EnumParam(inner), Spec::Enum(ids, want)) => {
            let inner = unsafe { &*inner };
            assert_eq!(
                inner.unmodulated_plain_id(),
                Some(*want),
                "{plugin} {id}: default"
            );
            assert_eq!(inner.len(), ids.len(), "{plugin} {id}: variant count");
            for variant in *ids {
                assert!(
                    inner.set_from_id(variant),
                    "{plugin} {id}: no variant {variant:?}"
                );
                assert_eq!(inner.unmodulated_plain_id(), Some(*variant));
            }
        }
        _ => panic!("{plugin} {id}: wrong kind of param"),
    }
}

/// Asserts the editor fills its window without overflowing, with Init or any factory preset's
/// name in the preset bar, binds every param to exactly one control, and every param's text
/// survives a host's round trip.
fn check_editor<E: Effect>() {
    let params = E::Params::default();
    let history = History::default();
    let (width, height) = E::EDITOR_SIZE;
    let names = std::iter::once(INIT.to_owned())
        .chain(E::PRESETS.factory_presets().into_iter().map(|p| p.name));
    let mut drawn = None;
    for name in names {
        params.preset_state().set(&name, "");
        let mut editor = Headless::new(width, height);
        let image =
            editor.render(|ctx, setter| drawn = Some(draw::<E>(ctx, &params, setter, &history)));
        if let Ok(directory) = std::env::var("FX_SNAPSHOTS")
            && name == INIT
        {
            let stem = E::NAME.to_lowercase().replace(' ', "-");
            image.write_ppm(format!("{directory}/{stem}.ppm")).unwrap();
        }

        let window = Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32));
        let used = drawn.as_ref().unwrap().rect;
        assert!(
            window.shrink(SPACING - 0.5).contains_rect(used),
            "{} ({name}): {used:?} overflows {window:?}",
            E::NAME
        );
        assert!(
            window.right() - used.right() < SPACING + 2.0,
            "{} ({name}): {used:?} leaves a gap on the right",
            E::NAME
        );
        assert!(
            window.bottom() - used.bottom() < SPACING + 2.0,
            "{} ({name}): {used:?} leaves a gap at the bottom",
            E::NAME
        );
    }
    let drawn = drawn.unwrap();

    let bound: HashSet<ParamPtr> = drawn.bound.iter().copied().collect();
    assert_eq!(
        bound.len(),
        drawn.bound.len(),
        "{}: a param has two controls",
        E::NAME
    );
    let missing: Vec<String> = params
        .param_map()
        .into_iter()
        .filter(|(_, ptr, _)| !bound.contains(ptr))
        .map(|(id, _, _)| id)
        .collect();
    assert!(
        missing.is_empty(),
        "{}: no control for {missing:?}",
        E::NAME
    );

    for points in [33, 100, 20_001] {
        let failures = plugin_ui::format::text_round_trip_failures(&params, points);
        assert!(
            failures.is_empty(),
            "{} at {points} points: {failures:#?}",
            E::NAME
        );
    }
}

#[test]
fn every_effect_matches_the_contract() {
    assert_contract::<FilterEffect>(&[
        ("type", Spec::Enum(&["lp", "hp", "bp", "notch"], "lp")),
        ("slope", Spec::Enum(&["12", "24"], "12")),
        ("cutoff", float(20.0, 20_000.0, 1000.0)),
        ("res", float(0.0, 1.0, 0.1)),
        ("drive", float(0.0, 24.0, 0.0)),
        ("lfo_amt", float(0.0, 4.0, 0.0)),
        (
            "lfo_wave",
            Spec::Enum(&["sine", "tri", "square", "sh"], "sine"),
        ),
        ("lfo_sync", Spec::Bool(false)),
        ("lfo_rate", float(0.01, 20.0, 1.0)),
        ("lfo_div", Spec::Enum(DIVISIONS, "1")),
        ("lfo_stereo", float(0.0, 180.0, 0.0)),
        ("mix", float(0.0, 1.0, 1.0)),
    ]);
    assert_contract::<DelayEffect>(&[
        ("sync", Spec::Bool(true)),
        ("grid", Spec::Enum(GRID, "16")),
        ("steps_l", int(1, 32, 3)),
        ("steps_r", int(1, 32, 3)),
        ("ms_l", float(1.0, 2000.0, 250.0)),
        ("ms_r", float(1.0, 2000.0, 250.0)),
        ("feedback", float(0.0, 0.99, 0.4)),
        ("pingpong", Spec::Bool(false)),
        ("lowcut", float(20.0, 20_000.0, 20.0)),
        ("highcut", float(20.0, 20_000.0, 20_000.0)),
        ("wobble", float(0.0, 1.0, 0.0)),
        ("mix", float(0.0, 1.0, 0.3)),
    ]);
    assert_contract::<ReverbEffect>(&[
        ("decay", float(0.2, 20.0, 2.0)),
        ("size", float(0.0, 1.0, 0.5)),
        ("predelay", float(0.0, 250.0, 10.0)),
        ("sync", Spec::Bool(false)),
        ("predelay_div", Spec::Enum(PREDELAY_DIVISIONS, "64")),
        ("damp", float(500.0, 20_000.0, 6_000.0)),
        ("lowcut", float(20.0, 2_000.0, 100.0)),
        ("width", float(0.0, 1.0, 1.0)),
        ("mix", float(0.0, 1.0, 0.25)),
    ]);
    assert_contract::<ChorusEffect>(&[
        ("voices", int(1, 3, 1)),
        ("rate", float(0.01, 10.0, 0.8)),
        ("sync", Spec::Bool(false)),
        ("div", Spec::Enum(SWEEP_DIVISIONS, "2")),
        ("depth", float(0.0, 1.0, 0.5)),
        ("delay", float(1.0, 40.0, 8.0)),
        ("feedback", float(-0.95, 0.95, 0.0)),
        ("spread", float(0.0, 1.0, 1.0)),
        ("mix", float(0.0, 1.0, 0.5)),
    ]);
    assert_contract::<DriveEffect>(&[
        (
            "curve",
            Spec::Enum(&["soft", "hard", "tube", "fold", "rectify"], "soft"),
        ),
        ("drive", float(0.0, 48.0, 12.0)),
        ("tone", float(-1.0, 1.0, 0.0)),
        ("out", float(-48.0, 12.0, 0.0)),
        ("mix", float(0.0, 1.0, 1.0)),
    ]);
    assert_contract::<CompressorEffect>(&[
        ("threshold", float(-60.0, 0.0, -18.0)),
        ("ratio", float(1.0, 20.0, 4.0)),
        ("attack", float(0.1, 200.0, 10.0)),
        ("release", float(5.0, 2_000.0, 150.0)),
        ("knee", float(0.0, 12.0, 3.0)),
        ("makeup", float(0.0, 24.0, 0.0)),
        ("mix", float(0.0, 1.0, 1.0)),
        ("sidechain", Spec::Bool(false)),
    ]);
    assert_contract::<EqEffect>(&[
        ("lowcut", float(20.0, 2_000.0, 20.0)),
        ("low_hz", float(20.0, 1_000.0, 120.0)),
        ("low_db", float(-24.0, 24.0, 0.0)),
        ("mid_hz", float(100.0, 10_000.0, 800.0)),
        ("mid_db", float(-24.0, 24.0, 0.0)),
        ("mid_q", float(0.2, 10.0, 0.7)),
        ("high_hz", float(1_000.0, 20_000.0, 6_000.0)),
        ("high_db", float(-24.0, 24.0, 0.0)),
        ("highcut", float(1_000.0, 20_000.0, 20_000.0)),
        ("out", float(-24.0, 24.0, 0.0)),
    ]);
    assert_contract::<UtilityEffect>(&[
        ("gain", float(-60.0, 24.0, 0.0)),
        ("pan", float(-1.0, 1.0, 0.0)),
        ("width", float(0.0, 2.0, 1.0)),
    ]);
    assert_contract::<PitchEffect>(&[
        ("semitones", float(-24.0, 24.0, 0.0)),
        ("fine", float(-100.0, 100.0, 0.0)),
        ("grain", float(10.0, 200.0, 60.0)),
        ("spray", float(0.0, 1.0, 0.0)),
        ("sync", Spec::Bool(false)),
        ("grid", Spec::Enum(GRID, "16")),
        ("steps", int(1, 32, 2)),
        ("ms", float(0.0, 2000.0, 0.0)),
        ("feedback", float(0.0, 0.95, 0.0)),
        ("mix", float(0.0, 1.0, 0.5)),
    ]);
    assert_contract::<VintageReverbEffect>(&[
        (
            "mode",
            Spec::Enum(&["room", "hall", "plate", "tap"], "room"),
        ),
        ("time", float(0.2, 10.0, 1.5)),
        ("predelay", float(0.0, 250.0, 0.0)),
        ("predelay_sync", Spec::Bool(false)),
        ("predelay_div", Spec::Enum(PREDELAY_DIVISIONS, "0")),
        ("tap_sync", Spec::Bool(false)),
        ("tap_div", Spec::Enum(ECHO_DIVISIONS, "8")),
        ("tone", float(1_000.0, 16_000.0, 8_000.0)),
        ("bits", int(8, 16, 12)),
        ("rate", float(10_000.0, 40_000.0, 32_000.0)),
        ("width", float(0.0, 1.0, 1.0)),
        ("mix", float(0.0, 1.0, 0.25)),
    ]);
    assert_contract::<AmbienceEffect>(&[
        ("size", float(0.0, 1.0, 0.6)),
        ("decay", float(1.0, 30.0, 4.5)),
        ("warmth", float(0.0, 1.0, 0.5)),
        ("highcut", float(1_500.0, 12_000.0, 4_000.0)),
        ("lowcut", float(50.0, 800.0, 180.0)),
        ("bloom", float(0.0, 2_000.0, 400.0)),
        ("drift", float(0.0, 1.0, 0.5)),
        ("predelay", float(0.0, 250.0, 20.0)),
        ("sync", Spec::Bool(false)),
        ("predelay_div", Spec::Enum(PREDELAY_DIVISIONS, "64")),
        ("width", float(0.0, 1.0, 1.0)),
        ("mix", float(0.0, 1.0, 0.3)),
    ]);
    assert_contract::<TremoloEffect>(&[
        ("mode", Spec::Enum(&["tremolo", "pan"], "tremolo")),
        ("rate", float(0.05, 20.0, 4.0)),
        ("sync", Spec::Bool(false)),
        ("div", Spec::Enum(DIVISIONS, "8")),
        ("depth", float(0.0, 1.0, 0.5)),
        ("shape", float(0.0, 1.0, 0.0)),
        ("stereo", float(0.0, 180.0, 0.0)),
        ("out", float(-24.0, 12.0, 0.0)),
    ]);
    assert_contract::<TapeEffect>(&[
        ("wow", float(0.0, 1.0, 0.3)),
        ("flutter", float(0.0, 1.0, 0.2)),
        ("sat", float(0.0, 1.0, 0.3)),
        ("tone", float(1_500.0, 20_000.0, 7_000.0)),
        ("hiss", float(0.0, 1.0, 0.0)),
        ("out", float(-24.0, 12.0, 0.0)),
        ("mix", float(0.0, 1.0, 1.0)),
    ]);
    assert_contract::<DuckerEffect>(&[
        ("threshold", float(-60.0, 0.0, -24.0)),
        ("depth", float(0.0, 48.0, 12.0)),
        ("attack", float(0.1, 100.0, 3.0)),
        ("hold", float(0.0, 500.0, 30.0)),
        ("release", float(10.0, 2_000.0, 250.0)),
        ("key_filter", float(20.0, 1_000.0, 1_000.0)),
        ("listen", Spec::Bool(false)),
    ]);
    assert_contract::<VoiceEffect>(&[
        ("gender", float(-1.0, 1.0, 0.0)),
        ("body", float(-1.0, 1.0, 0.0)),
        ("colour", float(-1.0, 1.0, 0.0)),
        ("breath", float(0.0, 1.0, 0.0)),
        ("semitones", float(-12.0, 12.0, 0.0)),
        ("fine", float(-100.0, 100.0, 0.0)),
        ("formant", float(-6.0, 6.0, 0.0)),
        (
            "tune_to",
            Spec::Enum(&["sidechain", "semitones", "scale"], "sidechain"),
        ),
        ("notes", int(1, 4, 3)),
        (
            "key",
            Spec::Enum(
                &[
                    "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b",
                ],
                "c",
            ),
        ),
        (
            "scale",
            Spec::Enum(
                &[
                    "major",
                    "minor",
                    "harmonic_minor",
                    "major_pentatonic",
                    "minor_pentatonic",
                ],
                "major",
            ),
        ),
        ("amount", float(0.0, 1.0, 0.6)),
        ("reach", float(0.25, 12.0, 2.0)),
        ("attack", float(0.0, 500.0, 60.0)),
        ("smooth", float(0.0, 500.0, 100.0)),
        ("release", float(10.0, 2_000.0, 250.0)),
        ("vocode", float(0.0, 1.0, 0.0)),
        ("mix", float(0.0, 1.0, 1.0)),
    ]);
}

#[test]
fn every_editor_shows_every_param() {
    check_editor::<FilterEffect>();
    check_editor::<DelayEffect>();
    check_editor::<ReverbEffect>();
    check_editor::<ChorusEffect>();
    check_editor::<DriveEffect>();
    check_editor::<CompressorEffect>();
    check_editor::<EqEffect>();
    check_editor::<UtilityEffect>();
    check_editor::<PitchEffect>();
    check_editor::<VintageReverbEffect>();
    check_editor::<AmbienceEffect>();
    check_editor::<TremoloEffect>();
    check_editor::<TapeEffect>();
    check_editor::<DuckerEffect>();
    check_editor::<VoiceEffect>();
}

/// Asserts the effect has `count` factory presets that load: known ids, values its params can
/// take, and each one moving at least one param off its default.
fn check_presets<E: Effect>(folders: &mut HashSet<&'static str>, count: usize) {
    let presets = E::PRESETS.factory_presets();
    assert_eq!(presets.len(), count, "{}: factory presets", E::NAME);
    assert_eq!(
        presets.len(),
        E::PRESETS.factory.len(),
        "{}: all parse",
        E::NAME
    );
    let problems = E::PRESETS.problems::<E::Params>();
    assert!(problems.is_empty(), "{}: {problems:#?}", E::NAME);
    assert!(
        folders.insert(E::PRESETS.plugin),
        "{}: user folder {} is shared",
        E::NAME,
        E::PRESETS.plugin
    );

    let params = E::Params::default();
    let defaults: Vec<f32> = params
        .param_map()
        .iter()
        // SAFETY: the pointers come from `params`, which outlives this loop.
        .map(|(_, ptr, _)| unsafe { ptr.default_normalized_value() })
        .collect();
    for preset in presets {
        let loaded = preset.normalized(&params);
        let changed = loaded
            .iter()
            .zip(&defaults)
            .filter(|((_, value), default)| (value - *default).abs() > 1e-6)
            .count();
        assert!(changed > 0, "{} {}: changes nothing", E::NAME, preset.name);
    }
}

#[test]
fn every_effect_has_its_factory_presets() {
    let mut folders = HashSet::new();
    check_presets::<FilterEffect>(&mut folders, 2);
    check_presets::<DelayEffect>(&mut folders, 2);
    check_presets::<ReverbEffect>(&mut folders, 2);
    check_presets::<ChorusEffect>(&mut folders, 2);
    check_presets::<DriveEffect>(&mut folders, 2);
    check_presets::<CompressorEffect>(&mut folders, 2);
    check_presets::<EqEffect>(&mut folders, 2);
    check_presets::<UtilityEffect>(&mut folders, 2);
    check_presets::<PitchEffect>(&mut folders, 2);
    check_presets::<VintageReverbEffect>(&mut folders, 2);
    check_presets::<AmbienceEffect>(&mut folders, 2);
    check_presets::<TremoloEffect>(&mut folders, 2);
    check_presets::<TapeEffect>(&mut folders, 2);
    check_presets::<DuckerEffect>(&mut folders, 2);
    // The voice's starting points: the changes asked for, and the ways of tuning.
    check_presets::<VoiceEffect>(&mut folders, 21);
}

/// What a state saved before the divisions grew holds: each division id with the index a host's
/// automation lane stored for it, and its length in beats.
const OLD_DIVISIONS: [(&str, f64); 14] = [
    ("8bar", 32.0),
    ("4bar", 16.0),
    ("2bar", 8.0),
    ("1", 4.0),
    ("2", 2.0),
    ("4d", 1.5),
    ("4", 1.0),
    ("4t", 2.0 / 3.0),
    ("8d", 0.75),
    ("8", 0.5),
    ("8t", 1.0 / 3.0),
    ("16", 0.25),
    ("16t", 1.0 / 6.0),
    ("32", 0.125),
];

/// Fails unless every variant of `P` stands for the core value `core_id` names by its id.
fn assert_ids<P: Enum>(core_id: impl Fn(P) -> String) {
    for (index, id) in P::ids().unwrap().iter().enumerate() {
        let core = core_id(P::from_index(index));
        assert_eq!(core, *id, "{}", std::any::type_name::<P>());
    }
}

/// States store an enum by id, automation lanes by index: every enum param stands for the core
/// value with its id, and the divisions still mean what they did at the indices old states and
/// lanes hold.
#[test]
fn enum_params_stand_for_the_core_values_with_their_ids_also_in_old_states() {
    use fx_core::drive::Curve;
    use fx_core::lfo::LfoWave;
    use fx_core::tempo::NoteDivision;
    use fx_core::vintage_reverb::VintageMode;
    use fx_core::voice::{Scale, TuneTo};

    use super::params::{Division, Grid, PredelayDivision, Wave};
    use crate::chorus::SweepDivision;
    use crate::drive::DriveCurve;
    use crate::filter::FilterParams;
    use crate::vintage_reverb::{EchoDivision, Mode};
    use crate::voice::{Key, NAMES, ScaleChoice, TuneTarget};

    let division_id = |division: NoteDivision| division.id().to_owned();
    assert_ids::<Division>(|d| division_id(d.into()));
    assert_ids::<Grid>(|d| division_id(d.into()));
    assert_ids::<SweepDivision>(|d| division_id(d.into()));
    assert_ids::<EchoDivision>(|d| division_id(d.into()));
    assert_ids::<Wave>(|w| LfoWave::from(w).id().to_owned());
    assert_ids::<Mode>(|m| VintageMode::from(m).id().to_owned());
    assert_ids::<DriveCurve>(|c| format!("{:?}", Curve::from(c)).to_lowercase());
    assert_ids::<TuneTarget>(|t| format!("{:?}", TuneTo::from(t)).to_lowercase());
    assert_ids::<ScaleChoice>(|s| Scale::from(s).id().to_owned());
    assert_ids::<Key>(|k| NAMES[k.to_index()].to_lowercase());
    for (index, id) in PredelayDivision::ids().unwrap().iter().enumerate() {
        let beats = PredelayDivision::from_index(index).beats();
        let division = NoteDivision::ALL.iter().find(|d| d.id() == *id);
        assert_eq!(division.map_or(0.0, |d| d.beats()), beats, "{id}");
    }

    let params = FilterParams::default();
    let ParamPtr::EnumParam(inner) = params.lfo_division.as_ptr() else {
        unreachable!()
    };
    // SAFETY: `params` outlives the pointer.
    let inner = unsafe { &*inner };
    for (index, (id, beats)) in OLD_DIVISIONS.iter().enumerate() {
        assert!(inner.set_from_id(id), "{id}");
        assert_eq!(params.lfo_division.value().to_index(), index, "{id}");
        let division: NoteDivision = params.lfo_division.value().into();
        assert_eq!(division.beats(), *beats, "{id}");
    }
}
