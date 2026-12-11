//! Live's audio effects (and the Blue Cat plugins these sets use) as Tumeric Effects and Bit
//! SFX settings. Each conversion reads the units the devices report documents and writes the
//! contract's units; approximations are noted for the import report.

use super::units::{db, hz_from_pitch, trim};
use crate::als::{Device, Param};
use crate::contract::{
    self, BIT_SFX, CHORUS, COMPRESSOR, DELAY, DRIVE, EQ, FILTER, PITCH, REVERB, UTILITY,
};
use crate::plugin_state::PluginState;

/// One plugin slot an effect becomes.
#[derive(Clone, Debug)]
pub struct FxSlot {
    pub plugin: &'static str,
    pub state: PluginState,
    /// The Live device it stands for, e.g. `Auto Filter "High-pass Slide Away"`.
    pub source: String,
    /// The slot's name in the song, e.g. "Auto Filter “High-pass Slide Away”" (see
    /// [`slot_label`]).
    pub label: String,
    pub bindings: Vec<Binding>,
}

/// Arrangement automation of a Live parameter, driving one of ours.
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    /// The Live parameter's automation target id.
    pub source: u32,
    pub param: &'static str,
    pub map: ValueMap,
}

/// How a Live parameter value becomes our plain value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValueMap {
    /// `value * factor + offset`.
    Scale { factor: f64, offset: f64 },
    /// A switch: `on` when the value is on, else 0 (device on/off as `mix`).
    Switch { on: f64 },
    /// Legacy Auto Filter cutoff (a MIDI-pitch scale) to Hz.
    PitchHz,
    /// Linear gain to dB.
    GainDb,
    /// A dry/wet (Live's value times `input`) whose wet side is `gain` times louder than ours
    /// (see [`mix_with_wet_gain`]).
    WetGain { gain: f64, input: f64 },
}

impl ValueMap {
    pub const SAME: ValueMap = ValueMap::times(1.0);

    pub const fn times(factor: f64) -> ValueMap {
        ValueMap::Scale {
            factor,
            offset: 0.0,
        }
    }

    pub fn apply(&self, value: f64) -> f64 {
        match *self {
            ValueMap::Scale { factor, offset } => value * factor + offset,
            ValueMap::Switch { on } => {
                if value >= 0.5 {
                    on
                } else {
                    0.0
                }
            }
            ValueMap::PitchHz => hz_from_pitch(value),
            ValueMap::GainDb => db(value),
            ValueMap::WetGain { gain, input } => mix_with_wet_gain(value * input, gain).0,
        }
    }

    /// The same map with its output multiplied by `w` (a mix inside a parallel rack chain).
    pub fn scaled(self, w: f64) -> ValueMap {
        match self {
            ValueMap::Scale { factor, offset } => ValueMap::Scale {
                factor: factor * w,
                offset: offset * w,
            },
            ValueMap::Switch { on } => ValueMap::Switch { on: on * w },
            // A rack's share scales Live's dry/wet before the wet gain is folded in.
            ValueMap::WetGain { gain, input } => ValueMap::WetGain {
                gain,
                input: input * w,
            },
            other => other,
        }
    }
}

/// What became of one Live effect.
pub enum Outcome {
    Mapped {
        slots: Vec<FxSlot>,
        /// Approximations worth telling the user about.
        notes: Vec<String>,
        /// Gain (dB) the device applies that our effects have no place for; folded into the
        /// track volume.
        gain_db: f64,
    },
    Dropped(String),
}

struct Builder<'a> {
    device: &'a Device,
    slots: Vec<FxSlot>,
    notes: Vec<String>,
    gain_db: f64,
}

impl<'a> Builder<'a> {
    fn new(device: &'a Device) -> Self {
        Builder {
            device,
            slots: Vec::new(),
            notes: Vec::new(),
            gain_db: 0.0,
        }
    }

    fn slot(&mut self, plugin: &'static str) -> &mut FxSlot {
        self.slots.push(FxSlot::new(
            plugin,
            describe(self.device),
            slot_label(self.device, None),
        ));
        self.slots.last_mut().expect("just pushed")
    }

    /// A Tumeric Filter slot with its LFO's depth and rate: synced when the cycle is one of our
    /// note divisions, else free (a cycle in beats at the song's starting tempo, noted when the
    /// LFO is in use).
    fn filter_slot(&mut self, lfo_amount: f64, rate: LfoRate, bpm: f64) -> &mut FxSlot {
        let (hz, division) = match rate {
            LfoRate::Hz(hz) => (hz, None),
            LfoRate::Beats(beats) => {
                let division = contract::exact_division(beats);
                if division.is_none() && lfo_amount > 0.05 {
                    self.note(format!(
                        "its LFO cycle of {} beats has no note division; it runs free at the song tempo's rate",
                        trim(beats, 2)
                    ));
                }
                (bpm / 60.0 / beats, division)
            }
        };
        let slot = self.slot(FILTER);
        slot.set("lfo_amt", lfo_amount)
            .set("lfo_rate", hz)
            .set("lfo_sync", division.is_some() as u8 as f64);
        if let Some(division) = division {
            slot.choose("lfo_div", division);
        }
        slot
    }

    /// A Tumeric Delay slot with these times: synced when both are whole sixteenths, else in
    /// milliseconds at the song tempo (noted when a synced time had to become milliseconds).
    fn delay_slot(&mut self, left: Time, right: Time, bpm: f64) -> &mut FxSlot {
        let steps = left.whole_steps().zip(right.whole_steps());
        if steps.is_none()
            && (matches!(left, Time::Sixteenths(_)) || matches!(right, Time::Sixteenths(_)))
        {
            self.note("synced time converted to milliseconds at the song tempo");
        }
        let slot = self.slot(DELAY);
        slot.set("ms_l", left.ms(bpm)).set("ms_r", right.ms(bpm));
        match steps {
            Some((l, r)) => slot.set("sync", 1.0).set("steps_l", l).set("steps_r", r),
            None => slot.set("sync", 0.0),
        }
    }

    /// A Tumeric Pitch slot shifting by `semitones` in `grain_ms` grains, with no spray, delay
    /// or feedback.
    fn pitch_slot(&mut self, semitones: f64, grain_ms: f64) -> &mut FxSlot {
        self.slot(PITCH)
            .set("semitones", semitones)
            .set("fine", 0.0)
            .set("grain", grain_ms)
            .set("spray", 0.0)
            .set("sync", 0.0)
            .set("ms", 0.0)
            .set("feedback", 0.0)
    }

    fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    fn done(self) -> Outcome {
        Outcome::Mapped {
            slots: self.slots,
            notes: self.notes,
            gain_db: self.gain_db,
        }
    }
}

impl FxSlot {
    fn new(plugin: &'static str, source: String, label: String) -> Self {
        FxSlot {
            plugin,
            state: PluginState::new(),
            source,
            label,
            bindings: Vec::new(),
        }
    }

    /// Names the slot as one part of a device that became several slots: "Free Amp (drive)".
    fn part(&mut self, device: &Device, role: &str) -> &mut Self {
        self.label = slot_label(device, Some(role));
        self
    }

    fn set(&mut self, id: &str, value: f64) -> &mut Self {
        self.state.set(self.plugin, id, value);
        self
    }

    fn choose(&mut self, id: &str, variant: &str) -> &mut Self {
        self.state.choose(self.plugin, id, variant);
        self
    }

    /// Binds a Live parameter's automation to one of ours, when it has a target id.
    fn bind(&mut self, param: Option<&Param>, id: &'static str, map: ValueMap) -> &mut Self {
        if let Some(source) = param.and_then(|p| p.automation_id) {
            self.bindings.push(Binding {
                source,
                param: id,
                map,
            });
        }
        self
    }

    /// Sets `id` to the device's value at `path` (or `default`) and follows its automation.
    fn follow(&mut self, id: &'static str, device: &Device, path: &str, default: f64) -> &mut Self {
        self.set(id, device.f(path, default))
            .bind(device.param(path), id, ValueMap::SAME)
    }

    /// A Tumeric Drive's mix, from the device's `DryWet` (`full` when fully wet), and output
    /// level. Live's drives apply their output level to the wet signal only, before the
    /// dry/wet, as Tumeric Drive does.
    fn wet_output(&mut self, device: &Device, full: f64, out_db: f64) -> &mut Self {
        self.set("mix", device.f("DryWet", full) / full)
            .set("out", out_db)
            .bind(device.param("DryWet"), "mix", ValueMap::times(1.0 / full))
    }

    pub fn has_param(&self, id: &str) -> bool {
        contract::kind(self.plugin, id).is_some()
    }

    pub fn number(&self, id: &str) -> Option<f64> {
        self.state.number(self.plugin, id)
    }

    /// Weakens the effect to `w` of its strength, for an effect in a rack chain that runs in
    /// parallel with a dry chain: its mix (or for the EQ and Utility, its settings) scale.
    pub fn scale_wet(&mut self, w: f64) {
        if (w - 1.0).abs() < 1e-9 {
            return;
        }
        let towards = |slot: &mut FxSlot, id: &str, neutral: f64, geometric: bool| {
            if let Some(v) = slot.number(id) {
                let scaled = if geometric {
                    neutral * (v / neutral).powf(w)
                } else {
                    neutral + (v - neutral) * w
                };
                slot.set(id, scaled);
            }
        };
        match self.plugin {
            EQ => {
                for id in ["low_db", "mid_db", "high_db", "out"] {
                    towards(self, id, 0.0, false);
                }
                towards(self, "lowcut", 20.0, true);
                towards(self, "highcut", 20_000.0, true);
            }
            UTILITY => {
                towards(self, "gain", 0.0, false);
                towards(self, "pan", 0.0, false);
                towards(self, "width", 1.0, false);
            }
            _ => {
                let mix = self.number("mix").unwrap_or(1.0);
                self.set("mix", mix * w);
                for binding in &mut self.bindings {
                    if binding.param == "mix" {
                        binding.map = binding.map.scaled(w);
                    }
                }
            }
        }
    }
}

/// A slot's name from the Live device it stands for, as the user named it there: "Pedal",
/// "Reverb “Cathedral”", "Blue Cat's Free Amp". A slot that is one `role` of a device that
/// became several says which: "Free Amp (drive)", "Free Amp (tone)".
pub fn slot_label(device: &Device, role: Option<&str>) -> String {
    let class = crate::als::display_class(&device.class);
    let name = device.label();
    let label = match (&device.plugin, role) {
        // A plug-in's vendor goes when a part is named, to keep the pair short.
        (Some(plugin), Some(_)) => plugin
            .name
            .split_once("'s ")
            .map_or(plugin.name.clone(), |(_, product)| product.to_string()),
        (Some(plugin), None) if name != plugin.name => format!("{} “{name}”", plugin.name),
        (Some(plugin), None) => plugin.name.clone(),
        (None, _) if name != class => format!("{class} “{name}”"),
        (None, _) => class.to_string(),
    };
    let label = match role {
        Some(role) => format!("{label} ({role})"),
        None => label,
    };
    clean_label(&label)
}

/// A label the song accepts: one line of at most [`song::limits::MAX_LABEL_CHARS`] characters.
pub fn clean_label(text: &str) -> String {
    let max = song::limits::MAX_LABEL_CHARS;
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() <= max {
        line
    } else {
        let mut cut: String = line.chars().take(max - 1).collect();
        cut.push('…');
        cut
    }
}

/// `Auto Filter "Band-pass Spinner"`.
pub fn describe(device: &Device) -> String {
    let class = crate::als::display_class(&device.class);
    let name = device.label();
    match &device.plugin {
        Some(plugin) => format!("{} (plug-in)", plugin.name),
        None if name != class => format!("{class} \"{name}\""),
        None => class.to_string(),
    }
}

/// The entry of `table` that the device's index setting at `path` (or `default`) selects.
fn pick(table: &[f64], device: &Device, path: &str, default: f64) -> f64 {
    let index = device.f(path, default).round();
    table[index.clamp(0.0, (table.len() - 1) as f64) as usize]
}

/// Converts one Live audio effect; `bpm` is the song's starting tempo, for synced times that
/// become free ones.
pub fn convert(device: &Device, bpm: f64) -> Outcome {
    match device.class.as_str() {
        "AutoFilter2" => auto_filter(device, bpm),
        "AutoFilter" => legacy_auto_filter(device, bpm),
        "Reverb" => reverb(device),
        "Hybrid" => hybrid_reverb(device, bpm),
        "Delay" => delay(device, bpm),
        "Echo" => echo(device, bpm),
        "GrainDelay" => grain_delay(device, bpm),
        "Chorus" => legacy_chorus(device),
        "Chorus2" => chorus_ensemble(device),
        "Saturator" => saturator(device),
        "Pedal" => pedal(device),
        "Overdrive" => overdrive(device),
        "Amp" => amp(device),
        "Tube" => dynamic_tube(device),
        "DrumBuss" => drum_buss(device),
        "Compressor2" => compressor(device),
        "GlueCompressor" => glue_compressor(device),
        "Limiter" => limiter(device),
        "Redux2" => redux(device),
        "Eq8" => eq_eight(device),
        "ChannelEq" => channel_eq(device),
        "StereoGain" => utility(device),
        "PluginDevice" => plugin_effect(device),
        "Gate" => Outcome::Dropped("no gate in Tumeric Effects".into()),
        "Erosion" => Outcome::Dropped("no counterpart for Erosion's noise modulation".into()),
        "Vocoder" => Outcome::Dropped("no vocoder".into()),
        "Phaser" | "PhaserNew" => Outcome::Dropped("no phaser".into()),
        "AutoPan" | "AutoPan2" => {
            Outcome::Dropped("Auto Pan is not mapped onto Tumeric Tremolo".into())
        }
        "Shifter" => shifter(device),
        "FrequencyShifter" => Outcome::Dropped("no frequency shifter".into()),
        "Corpus" | "Resonator" => Outcome::Dropped("no resonator".into()),
        class if class.starts_with("MxDevice") => {
            Outcome::Dropped("Max for Live devices cannot be imported".into())
        }
        class => Outcome::Dropped(format!(
            "no counterpart for {}",
            crate::als::display_class(class)
        )),
    }
}

/// Live 12's Auto Filter. Types: LP, HP, BP, Notch, Morph, DJ, Comb, Resampling, Notch+LP,
/// Vowel (the last six approximated).
fn auto_filter(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    let (kind, approx) = match d.f("Filter_Type", 0.0).round() as i32 {
        0 => ("lp", None),
        1 => ("hp", None),
        2 => ("bp", None),
        3 => ("notch", None),
        4 => (morph_type(d.f("Filter_Morph", 0.0)), Some("morph filter")),
        5 => ("lp", Some("DJ filter")),
        6 => ("notch", Some("comb filter")),
        7 => ("lp", Some("resampling filter")),
        8 => ("notch", Some("notch + low-pass filter")),
        _ => return vowel_filter(d),
    };
    if let Some(what) = approx {
        b.note(format!("{what} approximated by a {kind} filter"));
    }
    let lfo_amount = d.f("Lfo_Amount", 0.0) * 4.0;
    if d.f("Envelope_Amount", 0.0).abs() > 0.05 {
        b.note("envelope follower left out");
    }
    let stereo = if d.f("Lfo_StereoMode", 0.0) >= 0.5 {
        d.f("Lfo_Spin", 0.0) * 360.0
    } else {
        d.f("Lfo_PhaseOffset", 0.0)
    };
    b.gain_db += db(d.f("Output", 1.0)) * d.f("DryWet", 1.0);
    b.filter_slot(lfo_amount, auto_filter_lfo_rate(d), bpm)
        .choose("type", kind)
        .choose(
            "slope",
            if d.f("Filter_Slope", 0.0) >= 0.5 {
                "24"
            } else {
                "12"
            },
        )
        .set("cutoff", d.log("Filter_Frequency", 1000.0))
        .bind(d.param("Filter_Frequency"), "cutoff", ValueMap::SAME)
        // Live's resonance law is Tumeric Filter's: no peak at 0, Q 24 at 1, evenly in octaves.
        .follow("res", d, "Filter_Resonance", 0.1)
        .set("drive", d.f("Filter_Drive", 0.0) * 24.0)
        .bind(d.param("Lfo_Amount"), "lfo_amt", ValueMap::times(4.0))
        .choose("lfo_wave", lfo_wave_12(d.f("Lfo_Waveform", 0.0)))
        .set("lfo_stereo", stereo)
        .follow("mix", d, "DryWet", 1.0);
    b.done()
}

/// An LFO rate: free in Hz, or one cycle per this many beats.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LfoRate {
    Hz(f64),
    Beats(f64),
}

/// Live 12's Auto Filter LFO rate modes: Hz, time (seconds per cycle), synced, triplet,
/// dotted, sixteenths.
fn auto_filter_lfo_rate(d: &Device) -> LfoRate {
    let synced = || pick(&LEGACY_SYNC_BEATS, d, "Lfo_SyncedRate", 4.0);
    match d.f("Lfo_TimeMode", 0.0).round() as i32 {
        1 => LfoRate::Hz(1.0 / d.f("Lfo_Time", 1.0).max(0.01)),
        2 => LfoRate::Beats(synced()),
        3 => LfoRate::Beats(synced() * 2.0 / 3.0),
        4 => LfoRate::Beats(synced() * 1.5),
        5 => LfoRate::Beats(d.f("Lfo_Sixteenth", 16.0).round().max(1.0) / 4.0),
        _ => LfoRate::Hz(d.log("Lfo_Frequency", 1.0)),
    }
}

/// The formants of an open "a" (Hz) at a vowel pitch of 0, with their heights relative to
/// the strongest (dB).
const VOWEL_FORMANTS: [(f64, f64); 3] = [(800.0, -6.0), (1150.0, 0.0), (2800.0, -6.0)];
/// The EQ's gain range, which the formants and the floor between them share.
const EQ_DB: f64 = 24.0;

/// Live 12's vowel filter as formant peaks, one Tumeric EQ bell each. The user's renders of
/// the two sets that use it (at vowel pitch -3) ring strongly near 1 and 2.3 kHz, the second
/// and third formants of an "a" three semitones down. The formants stand out from the dry
/// signal by up to the EQ's whole range (48 dB) at full resonance, Q 1 + 2 × resonance;
/// between them only the dry share passes. When the strongest formant needs more than the
/// EQ's +24 dB, the floor goes down instead: the formant peaks stay at most 24 dB over the
/// dry share's level, which is also how loud the renders put them.
fn vowel_filter(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let mix = d.f("DryWet", 1.0).clamp(0.0, 1.0);
    let resonance = d.f("Filter_Resonance", 0.5).clamp(0.0, 1.0);
    let shift = 2f64.powf(d.f("Filter_VowelPitch", 0.0) / 12.0);
    let height = 2.0 * EQ_DB * resonance;
    let q = 1.0 + 2.0 * resonance;
    // Off the formants the filter passes nothing, so the dry share is the floor.
    let floor_db = db((1.0 - mix).max(1e-3));
    let peak_db = |relative: f64| db((1.0 - mix) + mix * 10f64.powf((height + relative) / 20.0));
    b.gain_db += db(d.f("Output", 1.0));
    b.note("vowel filter approximated by three formant peaks (EQ bells)");
    if d.f("Lfo_Amount", 0.0) > 0.05 {
        b.note("its LFO left out");
    }
    // The strongest formant sets the EQ's output: the floor, lowered further when the peak
    // needs more than the EQ's boost.
    let top = peak_db(0.0) - floor_db;
    let excess = (top - EQ_DB).max(0.0);
    let out = (floor_db - excess).max(-EQ_DB);
    for (index, (hz, relative)) in VOWEL_FORMANTS.into_iter().enumerate() {
        let boost = (peak_db(relative) - floor_db - excess).clamp(0.0, EQ_DB);
        b.slot(EQ)
            .part(d, &format!("formant {}", index + 1))
            .set("mid_hz", hz * shift)
            .set("mid_db", boost)
            .set("mid_q", q)
            .set("out", if index == 0 { out } else { 0.0 });
    }
    b.done()
}

fn morph_type(morph: f64) -> &'static str {
    // Morph sweeps LP → BP → HP → notch.
    match morph {
        m if m < 0.17 => "lp",
        m if m < 0.5 => "bp",
        m if m < 0.83 => "hp",
        _ => "notch",
    }
}

/// Live 12 Auto Filter LFO shapes: sine, triangle, saw up, saw down, square, random...
fn lfo_wave_12(index: f64) -> &'static str {
    match index.round() as i32 {
        0 => "sine",
        1..=3 => "tri",
        4 => "square",
        _ => "sh",
    }
}

/// Legacy LFO shapes (Auto Filter, Auto Pan): sine, square, triangle, saw up, saw down, random.
fn lfo_wave_legacy(index: f64) -> &'static str {
    match index.round() as i32 {
        0 => "sine",
        1 => "square",
        2..=4 => "tri",
        _ => "sh",
    }
}

/// Synced LFO rates of the legacy Auto Filter and Auto Pan, in beats.
const LEGACY_SYNC_BEATS: [f64; 22] = [
    1.0 / 16.0,
    1.0 / 12.0,
    1.0 / 8.0,
    1.0 / 6.0,
    0.25,
    1.0 / 3.0,
    0.5,
    2.0 / 3.0,
    0.75,
    1.0,
    1.25,
    4.0 / 3.0,
    1.5,
    2.0,
    3.0,
    4.0,
    6.0,
    8.0,
    12.0,
    16.0,
    24.0,
    32.0,
];

/// The legacy Auto Filter (still inside factory racks): cutoff on a MIDI-pitch scale.
fn legacy_auto_filter(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    let kind = match d.f("FilterType", 0.0).round() as i32 {
        0 => "lp",
        1 => "hp",
        2 => "bp",
        3 => "notch",
        _ => {
            b.note("morph filter approximated");
            morph_type(d.f("Morph", 0.0))
        }
    };
    if d.f("ModHub", 0.0).abs() > 1.0 {
        b.note("envelope follower left out");
    }
    let beats = pick(&LEGACY_SYNC_BEATS, d, "Lfo/BeatRate", 9.0);
    let rate = if d.f("Lfo/RateType", 0.0) >= 0.5 {
        LfoRate::Beats(beats)
    } else {
        LfoRate::Hz(d.log("Lfo/Frequency", 1.0))
    };
    let stereo = if d.f("Lfo/StereoMode", 0.0) >= 0.5 {
        d.f("Lfo/Spin", 0.0) * 360.0
    } else {
        d.f("Lfo/Phase", 0.0)
    };
    // The division knob shows the nearest division also while the LFO runs free.
    b.filter_slot(d.f("LfoAmount", 0.0) / 12.0, rate, bpm)
        .choose("lfo_div", contract::nearest_division(beats))
        .choose("type", kind)
        .choose("slope", if d.flag("Slope") { "24" } else { "12" })
        .set("cutoff", hz_from_pitch(d.f("Cutoff", 135.0)))
        .bind(d.param("Cutoff"), "cutoff", ValueMap::PitchHz)
        .set("res", d.f("Resonance", 0.0) / 1.25)
        .bind(d.param("Resonance"), "res", ValueMap::times(0.8))
        .set("drive", d.f("Drive", 0.0))
        .bind(d.param("LfoAmount"), "lfo_amt", ValueMap::times(1.0 / 12.0))
        .choose("lfo_wave", lfo_wave_legacy(d.f("Lfo/Type", 0.0)))
        .set("lfo_stereo", stereo)
        .set("mix", 1.0);
    b.done()
}

/// Live's Reverb. Its dry/wet knob is `MixDirect`.
fn reverb(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    if d.flag("FreezeOn") {
        b.note("freeze left out");
    }
    let band_width = 2f64.powf(d.f("BandWidth", 5.85) / 2.0);
    let band = d.f("BandFreq", 830.0);
    let mut damp = if d.flag("ShelfHighOn") {
        d.f("ShelfHiFreq", 4500.0)
    } else {
        20_000.0
    };
    if d.flag("BandHighOn") {
        damp = damp.min(band * band_width);
    }
    let lowcut = if d.flag("BandLowOn") {
        band / band_width
    } else {
        20.0
    };
    let room = d.f("RoomSize", 100.0).max(0.22);
    let decay = d.log("DecayTime", 2500.0) / 1000.0;
    let levels = (d.f("MixReflect", 1.0) + d.f("MixDiffuse", 1.0)) / 2.0;
    let wet = live_reverb_wet(decay, levels);
    let (mix, gain) = mix_with_wet_gain(d.f("MixDirect", 0.25), wet);
    b.gain_db += db(gain);
    b.slot(REVERB)
        .set("decay", decay)
        .set("size", (room / 0.22).ln() / (500.0f64 / 0.22).ln())
        .set("predelay", d.f("PreDelay", 10.0))
        .set("damp", damp)
        .set("lowcut", lowcut)
        .set("width", d.f("StereoSeparation", 100.0) / 100.0)
        .set("mix", mix)
        .bind(
            d.param("MixDirect"),
            "mix",
            ValueMap::WetGain {
                gain: wet,
                input: 1.0,
            },
        )
        .bind(d.param("DecayTime"), "decay", ValueMap::times(0.001));
    b.done()
}

/// How loud Live's Reverb tail is next to ours (linear), for a decay in seconds and Live's
/// reflection and diffusion levels (their mean, linear). Ours keeps a tail about as loud as
/// its input whatever the decay; Live's carries energy in proportion to the decay. The user's
/// renders put Live's 1.2 s tail 11 dB below ours (a sample through a fully wet Reverb) and
/// its 25 s "Cathedral" a few dB above.
pub fn live_reverb_wet(decay_s: f64, levels: f64) -> f64 {
    let decay_db = 10.0 * (decay_s.max(0.05) / 1.2).log10();
    let db = (REVERB_WET_DB + decay_db + db(levels)).clamp(-40.0, 12.0);
    10f64.powf(db / 20.0)
}

/// Live's tail at 1.2 s decay next to ours, in dB.
const REVERB_WET_DB: f64 = -11.0;

/// A dry/wet crossfade whose wet side is `wet` times as loud as ours, as our plain crossfade
/// and an output gain: `(mix, gain)` with `gain × ((1 - mix) dry + mix wet)` equal to
/// `(1 - m) dry + m wet × wet gain`.
pub fn mix_with_wet_gain(m: f64, wet: f64) -> (f64, f64) {
    let m = m.clamp(0.0, 1.0);
    let gain = (1.0 - m) + m * wet;
    if gain <= 1e-9 {
        return (m, 1.0);
    }
    (m * wet / gain, gain)
}

fn hybrid_reverb(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    match d.f("Routing", 0.0).round() as i32 {
        2 => {}
        3 => b.note("convolution reverb approximated by an algorithmic one (no impulse response)"),
        _ => b.note("its convolution half is left out (no impulse response)"),
    }
    if d.flag("Algorithm_Freeze") {
        b.note("freeze left out");
    }
    let predelay = if d.flag("PreDelay_Sync") {
        d.f("PreDelay_Sixteenth", 2.0) * 15_000.0 / bpm
    } else {
        d.log("PreDelay_Time", 0.01) * 1000.0
    };
    b.slot(REVERB)
        .set("decay", d.log("Algorithm_Decay", 2.0))
        .set("size", d.f("Algorithm_Size", 0.5))
        .set("predelay", predelay)
        .set(
            "damp",
            20_000.0 * 0.025f64.powf(d.f("Algorithm_Damping", 0.5)),
        )
        .set("lowcut", 20.0)
        .set("width", d.f("StereoWidth", 1.0))
        .follow("mix", d, "DryWet", 0.25);
    b.done()
}

/// Synced delay times of Live's Delay and Grain Delay, in sixteenths.
const DELAY_SIXTEENTHS: [f64; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 16.0];

/// One side of a delay: synced sixteenths, or milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Time {
    Sixteenths(f64),
    Ms(f64),
}

impl Time {
    fn ms(self, bpm: f64) -> f64 {
        match self {
            Time::Sixteenths(n) => n * 15_000.0 / bpm,
            Time::Ms(ms) => ms,
        }
    }

    fn whole_steps(self) -> Option<f64> {
        match self {
            Time::Sixteenths(n) if (n - n.round()).abs() < 0.02 && n.round() >= 1.0 => {
                Some(n.round())
            }
            _ => None,
        }
    }
}

fn delay(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    let side = |s: &str| {
        if d.flag(&format!("DelayLine_Sync{s}")) {
            let path = format!("DelayLine_SyncedSixteenth{s}");
            Time::Sixteenths(pick(&DELAY_SIXTEENTHS, d, &path, 2.0))
        } else {
            Time::Ms(d.log(&format!("DelayLine_Time{s}"), 0.25) * 1000.0)
        }
    };
    let left = side("L");
    let right = if d.flag("DelayLine_Link") {
        left
    } else {
        side("R")
    };
    if d.flag("Freeze") {
        b.note("freeze left out");
    }
    let (lowcut, highcut) = if d.flag("Filter_On") {
        band(
            d.log("Filter_Frequency", 1000.0),
            d.f("Filter_Bandwidth", 8.0),
        )
    } else {
        (20.0, 20_000.0)
    };
    b.delay_slot(left, right, bpm)
        .follow("feedback", d, "Feedback", 0.4)
        .set("pingpong", d.flag("DelayLine_PingPong") as u8 as f64)
        .set("lowcut", lowcut)
        .set("highcut", highcut)
        .set("wobble", d.f("Modulation_AmountTime", 0.0))
        .follow("mix", d, "DryWet", 0.3);
    b.done()
}

/// A band-pass of `width` octaves around `centre`, as low and high cut frequencies.
fn band(centre: f64, width: f64) -> (f64, f64) {
    let half = 2f64.powf(width.max(0.1) / 2.0);
    (centre / half, centre * half)
}

fn echo(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    let side = |s: &str| {
        if !d.flag(&format!("Delay_Sync{s}")) {
            return Time::Ms(d.log(&format!("Delay_Time{s}"), 0.375) * 1000.0);
        }
        let mode = d.f(&format!("Delay_SyncMode{s}"), 0.0).round() as i32;
        if mode == 3 {
            return Time::Sixteenths(
                d.f(&format!("Delay_SyncedSixteenth{s}"), 3.0)
                    .round()
                    .max(1.0),
            );
        }
        let division = d.f(&format!("Delay_SyncedDivision{s}"), -3.0).round();
        let beats = 4.0
            * 2f64.powf(division)
            * match mode {
                1 => 2.0 / 3.0,
                2 => 1.5,
                _ => 1.0,
            };
        Time::Sixteenths(beats * 4.0)
    };
    let left = side("L");
    let right = if d.flag("Delay_TimeLink") {
        left
    } else {
        side("R")
    };
    let (lowcut, highcut) = if d.flag("Filter_On") {
        (
            d.log("Filter_HighPassFrequency", 20.0),
            d.log("Filter_LowPassFrequency", 20_000.0),
        )
    } else {
        (20.0, 20_000.0)
    };
    let wobble = if d.flag("Wobble_On") {
        d.f("Wobble_Amount", 0.0)
    } else {
        0.0
    } + d.f("Modulation_AmountDelay", 0.0);
    if d.f("Reverb_Level", 0.0) > 0.1 {
        b.note("its reverb left out");
    }
    if d.flag("Noise_On") && d.f("Noise_Amount", 0.0) > 0.1 {
        b.note("its noise left out");
    }
    if d.flag("Gate_On") || d.flag("Ducking_On") {
        b.note("gate and ducking left out");
    }
    b.delay_slot(left, right, bpm)
        .follow("feedback", d, "Feedback", 0.5)
        .set(
            "pingpong",
            (d.f("ChannelMode", 0.0).round() == 1.0) as u8 as f64,
        )
        .set("lowcut", lowcut)
        .set("highcut", highcut)
        .set("wobble", wobble)
        .follow("mix", d, "DryWet", 0.5);
    b.done()
}

/// Live's Grain Delay. With a pitch it becomes Tumeric Pitch, which shifts in grains with a
/// delay and feedback through the shifter, as Grain Delay does; without one it is a delay.
fn grain_delay(d: &Device, bpm: f64) -> Outcome {
    let mut b = Builder::new(d);
    let time = if d.flag("SyncMode") {
        Time::Sixteenths(pick(&DELAY_SIXTEENTHS, d, "BeatDelayEnum", 2.0))
    } else {
        Time::Ms(d.log("MsDelay", 40.0))
    };
    let pitch = d.f("Pitch", 0.0);
    if d.f("RandomPitch", 0.0) > 10.0 {
        b.note("random grain pitch left out");
    }
    // Shifts past Tumeric Pitch's two octaves (witch3's -25) stay a delay: the render of that
    // set keeps its echoes' rhythm and pitch better that way.
    if pitch.abs() > 24.0 {
        b.note(format!(
            "its {pitch:+.1} semitone shift is beyond two octaves and left out"
        ));
    }
    if pitch.abs() > 0.1 && pitch.abs() <= 24.0 {
        // Grain Delay's frequency is its grain rate; its spray, random timing in ms.
        let grain = (1000.0 / d.f("Freq", 20.0).max(0.1)).clamp(10.0, 200.0);
        let slot = b
            .pitch_slot(pitch, grain)
            .set("spray", (d.f("Spray", 0.0) / grain).min(1.0))
            .follow("feedback", d, "Feedback", 0.0)
            .follow("mix", d, "NewDryWet", 0.5)
            .set("ms", time.ms(bpm));
        // The delay before the shift: whole sixteenths synced.
        if let Some(steps) = time.whole_steps().filter(|&steps| steps <= 32.0) {
            slot.set("sync", 1.0).set("steps", steps);
        }
        return b.done();
    }
    b.delay_slot(time, time, bpm)
        .follow("feedback", d, "Feedback", 0.0)
        .set("wobble", d.f("Spray", 0.0) / 50.0)
        .follow("mix", d, "NewDryWet", 0.5);
    b.done()
}

/// Live's Shifter: its pitch mode becomes Tumeric Pitch; frequency shifting and ring
/// modulation have no counterpart.
fn shifter(d: &Device) -> Outcome {
    if d.f("Global_ShifterMode", 2.0).round() as i32 != 2 {
        return Outcome::Dropped(
            "its frequency shift or ring modulation has no counterpart".into(),
        );
    }
    let mut b = Builder::new(d);
    if d.flag("Delay_On") {
        b.note("its delay left out");
    }
    if d.f("Lfo_AmountPitch", 0.0) > 0.05 || d.flag("EnvelopeFollower_On") {
        b.note("its pitch modulation left out");
    }
    b.pitch_slot(
        d.f("Pitch_Coarse", 0.0),
        d.f("Pitch_WindowSize", 0.08) * 1000.0,
    )
    .set("fine", d.f("Pitch_Fine", 0.0) * 100.0)
    .follow("mix", d, "Global_DryWet", 1.0);
    b.done()
}

fn legacy_chorus(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let rate = d.log("ModFreq", 1.0) * if d.flag("LfoMultiplier") { 20.0 } else { 1.0 };
    b.slot(CHORUS)
        .set(
            "voices",
            if d.f("Delay2Mode", 0.0).round() != 0.0 {
                2.0
            } else {
                1.0
            },
        )
        .set("rate", rate)
        .set("depth", d.f("ModAmount", 2.0) / 6.5)
        .set("delay", d.f("DelayTime1", 8.0))
        .set("feedback", d.f("Feedback", 0.0))
        .set("spread", 1.0)
        .follow("mix", d, "DryWet", 0.5);
    b.done()
}

/// Chorus-Ensemble: modes chorus, ensemble, vibrato.
fn chorus_ensemble(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let mode = d.f("Mode", 0.0).round() as i32;
    let sign = if d.flag("InvertFeedback") { -1.0 } else { 1.0 };
    b.gain_db += db(d.f("OutputGain", 1.0));
    let voices = match mode {
        1 => 3.0,
        2 => 1.0,
        _ => 2.0,
    };
    b.slot(CHORUS)
        .set("voices", voices)
        .set("rate", d.log("Rate", 0.8))
        .set("depth", d.f("Amount", 0.5))
        .set("delay", if mode == 1 { 12.0 } else { 8.0 })
        .set("feedback", d.f("Feedback", 0.0) * sign)
        .set("spread", d.f("Width", 1.0))
        .follow("mix", d, "DryWet", 0.5);
    b.done()
}

/// Saturator shapes: Analog Clip, Soft Sine, Medium, Hard, Sinoid Fold, Digital Clip,
/// Waveshaper, Bass Shaper.
fn saturator(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let curve = match d.f("Type", 0.0).round() as i32 {
        0..=2 => "soft",
        3 | 5 => "hard",
        4 => "fold",
        _ => {
            b.note("waveshaper approximated by the tube curve");
            "tube"
        }
    };
    let pre = d.f("PreDrive", 0.0);
    if pre < 0.0 {
        b.gain_db += pre;
    }
    b.slot(DRIVE)
        .choose("curve", curve)
        .set("drive", pre.max(0.0))
        .set("tone", 0.0)
        .wet_output(d, 1.0, d.f("PostDrive", 0.0));
    b.done()
}

/// Output gain that keeps a saturated signal near its input level: our drive does not
/// compensate, Live's amps and pedals roughly do. Signals peaking around -6 dBFS come out
/// about as loud as they went in, whatever the drive.
fn makeup(drive_db: f64) -> f64 {
    -drive_db.clamp(0.0, 6.0)
}

/// Pedal: overdrive, distortion, fuzz; gain 0..1, tone controls -1..1. The overdrive is
/// symmetric: the renders show it adding odd harmonics, not the even ones of a tube curve.
fn pedal(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let (curve, extra) = match d.f("Type", 0.0).round() as i32 {
        0 => ("soft", 0.0),
        1 => ("hard", 0.0),
        _ => ("hard", 6.0),
    };
    let drive = 6.0 + 30.0 * d.f("Gain", 0.0) + extra;
    b.note("modelled with the drive's curve and tilt");
    b.slot(DRIVE)
        .choose("curve", curve)
        .set("drive", drive)
        .set("tone", (d.f("Treble", 0.0) - d.f("Bass", 0.0)) * 0.5)
        .wet_output(d, 1.0, d.f("Output", 0.0) + makeup(drive));
    b.done()
}

/// The legacy Overdrive: drive, tone and dry/wet in percent.
fn overdrive(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let drive = d.f("Drive", 50.0) / 100.0 * 36.0;
    b.slot(DRIVE)
        .choose("curve", "soft")
        .set("drive", drive)
        .set("tone", d.f("Tone", 50.0) / 50.0 - 1.0)
        .wet_output(d, 100.0, makeup(drive));
    b.done()
}

/// Amp types: Clean, Boost, Blues, Rock, Lead, Heavy, Bass; knobs 0..10.
fn amp(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let curve = match d.f("AmpType", 0.0).round() as i32 {
        0 | 1 => "soft",
        4 | 5 => "hard",
        _ => "tube",
    };
    let drive = d.f("Gain", 5.0) / 10.0 * 36.0;
    let out_offset = -6.0 + makeup(drive);
    b.note("amp modelled with the drive's curve and tilt");
    let slot = b.slot(DRIVE);
    slot.choose("curve", curve)
        .set("drive", drive)
        .set("tone", (d.f("Treble", 5.0) - d.f("Bass", 5.0)) / 10.0)
        .wet_output(d, 1.0, d.f("Volume", 5.0) * 1.2 + out_offset);
    if d.f("DryWet", 1.0) > 0.999 {
        // Fully wet, the volume is the output level and can follow its automation.
        slot.bind(
            d.param("Volume"),
            "out",
            ValueMap::Scale {
                factor: 1.2,
                offset: out_offset,
            },
        );
    }
    b.done()
}

fn dynamic_tube(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    b.slot(DRIVE)
        .choose("curve", "tube")
        .set("drive", d.f("PreDrive", 0.0))
        .set("tone", d.f("Tone", 0.0))
        .wet_output(d, 1.0, d.f("PostDrive", 0.0));
    b.done()
}

fn drum_buss(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let curve = match d.f("DriveType", 0.0).round() as i32 {
        0 => "soft",
        1 => "tube",
        _ => "hard",
    };
    if d.f("BoomAmount", 0.0) > 0.05 {
        b.note("boom resonator left out");
    }
    if d.f("TransientShaping", 0.0).abs() > 0.1 {
        b.note("transient shaping left out");
    }
    if d.flag("EnableCompression") {
        b.note("its compressor left out");
    }
    let damping = d.log("DampingFrequency", 20_000.0).clamp(20.0, 20_000.0);
    b.slot(DRIVE)
        .choose("curve", curve)
        .set(
            "drive",
            d.f("DriveAmount", 0.0) * 24.0 + d.f("CrunchAmount", 0.0) * 6.0,
        )
        .set("tone", (damping / 20_000.0).log2() / 4.0)
        .set(
            "out",
            db(d.f("OutputGain", 1.0)) + db(d.f("InputTrim", 1.0)),
        )
        .follow("mix", d, "DryWet", 1.0);
    b.done()
}

fn compressor(d: &Device) -> Outcome {
    if d.f("Model", 0.0).round() as i32 == 2 {
        return Outcome::Dropped("expander mode has no counterpart".into());
    }
    let mut b = Builder::new(d);
    let makeup = d.f("Gain", 0.0);
    if makeup < 0.0 {
        b.gain_db += makeup;
    }
    if d.flag("GainCompensation") {
        b.note("automatic makeup gain left out");
    }
    let threshold = d.param("Threshold").map_or(1.0, Param::db_linear_gain);
    b.slot(COMPRESSOR)
        .set("threshold", db(threshold))
        .set("ratio", d.f("Ratio", 4.0))
        .set("attack", d.log("Attack", 10.0))
        .set("release", d.log("Release", 150.0))
        .set("knee", d.f("Knee", 6.0))
        .set("makeup", makeup.max(0.0))
        .follow("mix", d, "DryWet", 1.0);
    b.done()
}

const GLUE_RATIOS: [f64; 3] = [2.0, 4.0, 10.0];
const GLUE_ATTACK_MS: [f64; 7] = [0.01, 0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
/// The last value is "auto"; 400 ms stands in for it.
const GLUE_RELEASE_MS: [f64; 7] = [100.0, 200.0, 400.0, 600.0, 800.0, 1200.0, 400.0];

fn glue_compressor(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    b.slot(COMPRESSOR)
        .set("threshold", d.f("Threshold", 0.0))
        .set("ratio", pick(&GLUE_RATIOS, d, "Ratio", 1.0))
        .set("attack", pick(&GLUE_ATTACK_MS, d, "Attack", 3.0))
        .set("release", pick(&GLUE_RELEASE_MS, d, "Release", 2.0))
        .set("knee", 6.0)
        .set("makeup", d.f("Makeup", 0.0))
        .follow("mix", d, "DryWet", 1.0);
    b.done()
}

/// A limiter is the compressor at ratio 20 with a fast attack. Live's input gain moves the
/// threshold, and is made up afterwards so peaks sit at the ceiling.
fn limiter(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let gain = d.f("Gain", 0.0);
    let ceiling = d.f("Ceiling", -0.3);
    if gain < 0.0 {
        b.gain_db += gain;
    }
    let release = if d.flag("AutoRelease") {
        50.0
    } else {
        d.f("Release", 50.0)
    };
    b.slot(COMPRESSOR)
        .set("threshold", (ceiling - gain).min(0.0))
        .set("ratio", 20.0)
        .set("attack", 0.1)
        .set("release", release)
        .set("knee", 0.0)
        .set("makeup", gain.max(0.0))
        .set("mix", 1.0);
    b.done()
}

/// Redux: sample-rate reduction and bit depth, through Bit SFX.
fn redux(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let rate = d.log("SampleRate", 40_000.0);
    let bits = d.f("BitDepth", 16.0);
    if d.f("Jitter", 0.0) > 0.3 {
        b.note("jitter left out");
    }
    if d.flag("EnablePostFilter") || d.flag("EnablePreFilter") {
        // The renders keep the post-filtered images of "Low Sample Rate" nearly as strong as
        // plain sample-and-hold gives them, so leaving it out costs little.
        b.note("its filters left out");
    }
    b.slot(BIT_SFX)
        .set("rate_on", (rate < 40_000.0) as u8 as f64)
        .set("rate_hz", rate)
        .set("bits_on", (bits < 16.0) as u8 as f64)
        .set("bits", bits)
        .set("bits_strength", 1.0)
        .set("tone_on", 0.0)
        .set("norm_on", 0.0)
        .follow("mix", d, "DryWet", 1.0);
    b.done()
}

/// EQ Eight band modes: low cut 48/12, low shelf, bell, notch, high shelf, high cut 12/48.
fn eq_eight(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let mut lowcut: f64 = 20.0;
    let mut highcut: f64 = 20_000.0;
    let mut low: Option<(f64, f64)> = None;
    let mut high: Option<(f64, f64)> = None;
    let mut bells: Vec<(f64, f64, f64)> = Vec::new();
    let mut extra = 0;
    for band in 0..8 {
        let path = |name: &str| format!("Bands.{band}/ParameterA/{name}");
        if !d.flag(&path("IsOn")) {
            continue;
        }
        let freq = d.log(&path("Freq"), 1000.0);
        let gain = d.f(&path("Gain"), 0.0);
        let q = d.f(&path("Q"), 0.71);
        match d.f(&path("Mode"), 3.0).round() as i32 {
            0 | 1 => lowcut = lowcut.max(freq),
            6 | 7 => highcut = highcut.min(freq),
            2 if low.is_none() => low = Some((freq, gain)),
            5 if high.is_none() => high = Some((freq, gain)),
            3 => bells.push((freq, gain, q)),
            4 => bells.push((freq, -24.0, q.max(2.0))),
            _ => extra += 1,
        }
    }
    bells.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    extra += bells.iter().skip(1).filter(|b| b.1.abs() > 0.5).count();
    if extra > 0 {
        b.note(format!("{extra} band(s) beyond our EQ's five left out"));
    }
    let slot = b.slot(EQ);
    slot.set("lowcut", lowcut).set("highcut", highcut);
    if let Some((freq, gain)) = low {
        slot.set("low_hz", freq).set("low_db", gain);
    }
    if let Some((freq, gain)) = high {
        slot.set("high_hz", freq).set("high_db", gain);
    }
    if let Some(&(freq, gain, q)) = bells.first() {
        slot.set("mid_hz", freq).set("mid_db", gain).set("mid_q", q);
    }
    slot.set("out", d.f("GlobalGain", 0.0));
    b.done()
}

/// Channel EQ: an 80 Hz high-pass switch, shelves and a mid band, gains as linear amplitude.
fn channel_eq(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    b.slot(EQ)
        .set("lowcut", if d.flag("HighpassOn") { 80.0 } else { 20.0 })
        .set("low_hz", 100.0)
        .set("low_db", db(d.f("LowShelfGain", 1.0)))
        .set("mid_hz", d.log("MidFrequency", 1000.0))
        .set("mid_db", db(d.f("MidGain", 1.0)))
        .set("mid_q", 0.7)
        .set("high_hz", 5000.0)
        .set("high_db", db(d.f("HighShelfGain", 1.0)))
        .set("out", db(d.f("Gain", 1.0)));
    b.done()
}

fn utility(d: &Device) -> Outcome {
    let mut b = Builder::new(d);
    let gain = d.param("Gain").map_or(1.0, Param::knob_gain);
    if d.param("Gain").is_some_and(|p| p.mapping.is_some()) {
        b.note(format!(
            "gain set by a rack macro: {:+.1} dB, estimated from Live's knob",
            db(gain)
        ));
    }
    let width = if d.flag("Mono") {
        0.0
    } else {
        d.f("StereoWidth", 1.0)
    };
    if d.flag("PhaseInvertL") || d.flag("PhaseInvertR") {
        b.note("phase inversion left out");
    }
    let gain_db = if d.flag("Mute") { -60.0 } else { db(gain) };
    b.slot(UTILITY)
        .set("gain", gain_db)
        .bind(d.param("Gain"), "gain", ValueMap::GainDb)
        .follow("pan", d, "Balance", 0.0)
        .set("width", width);
    b.done()
}

/// Third-party effects: the Blue Cat plugins these sets use, from their saved parameters.
fn plugin_effect(d: &Device) -> Outcome {
    let Some(plugin) = &d.plugin else {
        return Outcome::Dropped("an unreadable plug-in".into());
    };
    let name = plugin.name.as_str();
    let Some(cat) = plugin.blue_cat().filter(|_| name.starts_with("Blue Cat")) else {
        return Outcome::Dropped(format!("no counterpart for the plug-in {name}"));
    };
    if cat.get(0) >= 0.5 {
        return Outcome::Dropped("bypassed".into());
    }
    let mut b = Builder::new(d);
    if name.contains("Gain") {
        b.slot(UTILITY)
            .set("gain", cat.get(1))
            .set("pan", 0.0)
            .set("width", 1.0);
    } else if name.contains("Chorus") {
        // Gain, dry %, wet %, delay ms, depth %, rate Hz, spread %, shape.
        let (dry, wet) = (cat.get(2) / 100.0, cat.get(3) / 100.0);
        let level = dry + wet;
        let mix = if level > 0.0 { wet / level } else { 0.0 };
        b.gain_db += cat.get(1) + if level > 0.0 { db(level) } else { 0.0 };
        if let Some(interval) = harmonizer_interval(&cat.preset) {
            // A harmonizer preset: a voice an interval away beside the dry one.
            b.note(format!(
                "the \"{}\" preset became a pitch shift of {interval:+} semitones",
                cat.preset
            ));
            b.pitch_slot(interval, 60.0).set("mix", mix);
            return b.done();
        }
        b.slot(CHORUS)
            .set("voices", 2.0)
            .set("delay", cat.get(4))
            .set("depth", cat.get(5) / 100.0)
            .set("rate", cat.get(6))
            .set("spread", cat.get(7) / 100.0)
            .set("feedback", 0.0)
            .set("mix", mix);
    } else if name.contains("Amp") {
        // Input gain dB, model 0..2, drive 0..11, bass, mid, treble dB, tone %, volume dB.
        let curve = match cat.get(2).round() as i32 {
            0 => "soft",
            1 => "tube",
            _ => "hard",
        };
        // A high-gain amp: its drive knob reaches about 60 dB of gain, and driven that hard
        // its output level follows its volume, not its input (the render holds one level
        // through the quiet and loud passages of the sample). The voicing, set against that
        // render: bright, a narrow mid control, and a speaker that rolls off above 5 kHz.
        let drive = (cat.get(3) / 11.0 * FREE_AMP_DRIVE_DB + cat.get(1)).max(0.0);
        b.note("amp modelled with the drive and an EQ");
        b.slot(DRIVE)
            .part(d, "drive")
            .choose("curve", curve)
            .set("drive", drive)
            .set("tone", cat.get(7) / 50.0 - 1.0 + FREE_AMP_BRIGHTNESS)
            .set("out", cat.get(8) + FREE_AMP_OUTPUT_DB)
            .set("mix", 1.0);
        b.slot(EQ)
            .part(d, "tone")
            .set("low_hz", 120.0)
            .set("low_db", cat.get(4))
            .set("mid_hz", 750.0)
            .set("mid_db", cat.get(5))
            .set("mid_q", 2.0)
            .set("high_hz", 4000.0)
            .set("high_db", cat.get(6))
            .set("highcut", 5000.0);
    } else {
        return Outcome::Dropped(format!("no counterpart for the plug-in {name}"));
    }
    b.done()
}

/// The interval of a harmonizer preset named like Blue Cat's "Harmonizer - Fourth", in
/// semitones up.
fn harmonizer_interval(preset: &str) -> Option<f64> {
    let lower = preset.to_lowercase();
    if !lower.contains("harmonizer") {
        return None;
    }
    let intervals = [
        ("minor third", 3.0),
        ("major third", 4.0),
        ("third", 4.0),
        ("fourth", 5.0),
        ("fifth", 7.0),
        ("sixth", 9.0),
        ("octave", 12.0),
    ];
    let interval = intervals
        .iter()
        .find(|(name, _)| lower.contains(name))
        .map(|(_, st)| *st)?;
    let down = lower.contains("down") || lower.contains("below");
    Some(if down { -interval } else { interval })
}

/// Blue Cat's Free Amp: gain at full drive, output of a saturated amp above its volume
/// setting (dB), and brightness on top of its tone knob (Tumeric Drive's tilt).
const FREE_AMP_DRIVE_DB: f64 = 60.0;
const FREE_AMP_OUTPUT_DB: f64 = 4.0;
const FREE_AMP_BRIGHTNESS: f64 = 0.5;

/// Helm's built-in distortion as a Drive after the synth, with Helm's master volume as its
/// output level.
pub fn helm_distortion(
    kind: u32,
    drive_db: f64,
    mix: f64,
    volume: f64,
    source: &str,
    label: String,
) -> FxSlot {
    let mut slot = FxSlot::new(DRIVE, source.to_string(), label);
    let curve = match kind {
        0 => "soft",
        1 => "hard",
        _ => "fold",
    };
    slot.choose("curve", curve)
        .set("drive", drive_db.max(0.0))
        .set("tone", 0.0)
        .set("out", db(volume))
        .set("mix", mix);
    slot
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(class: &str, params: &[(&str, f64)]) -> Device {
        Device {
            class: class.into(),
            on: Param::fixed(1.0),
            params: params
                .iter()
                .map(|(k, v)| (k.to_string(), Param::fixed(*v)))
                .collect(),
            ..Device::default()
        }
    }

    fn mapped(outcome: Outcome) -> (Vec<FxSlot>, Vec<String>, f64) {
        match outcome {
            Outcome::Mapped {
                slots,
                notes,
                gain_db,
            } => (slots, notes, gain_db),
            Outcome::Dropped(why) => panic!("dropped: {why}"),
        }
    }

    const BPM: f64 = 120.0;

    /// Converts an effect and checks its one slot: the plugin, plain values within 1e-6
    /// relative (choices by index) and no gain folded into the track. Returns the notes.
    fn check(
        class: &str,
        params: &[(&str, f64)],
        plugin: &str,
        expected: &[(&str, f64)],
    ) -> Vec<String> {
        let (slots, notes, gain) = mapped(convert(&device(class, params), BPM));
        assert_eq!((slots[0].plugin, gain), (plugin, 0.0), "{class} {params:?}");
        for (id, value) in expected {
            let got = slots[0]
                .number(id)
                .unwrap_or_else(|| panic!("{class}: no {id}"));
            assert!(
                (got - value).abs() <= 1e-6 * value.abs().max(1.0),
                "{class} {id}: {got}, not {value}"
            );
        }
        notes
    }

    #[test]
    fn effects_map_onto_their_counterparts() {
        // Warehouse Stutter Kit's "Glitch Delay": 6/16 and 5/16, a 2.86 kHz band, 30 % wet.
        let glitch = [
            ("DelayLine_SyncL", 1.0),
            ("DelayLine_SyncedSixteenthL", 5.0),
            ("DelayLine_SyncR", 1.0),
            ("DelayLine_SyncedSixteenthR", 4.0),
            ("Filter_On", 1.0),
            ("Filter_Frequency", 2860.0),
            ("Filter_Bandwidth", 2.377),
            ("DryWet", 0.3016),
        ];
        let band = 2f64.powf(2.377 / 2.0);
        let (low, high) = (2860.0 / band, 2860.0 * band);
        let expected = [
            ("sync", 1.0),
            ("steps_l", 6.0),
            ("steps_r", 5.0),
            ("lowcut", low),
            ("highcut", high),
            ("mix", 0.3016),
        ];
        check("Delay", &glitch, DELAY, &expected);
        // A dotted 1/8 is 3/16.
        let echo = [
            ("Delay_SyncL", 1.0),
            ("Delay_SyncModeL", 2.0),
            ("Delay_SyncedDivisionL", -3.0),
            ("Delay_TimeLink", 1.0),
        ];
        check("Echo", &echo, DELAY, &[("steps_l", 3.0), ("steps_r", 3.0)]);
        // The cauldron's "Low Sample Rate" Redux: 106.6 Hz at 16 bits.
        let redux = [("SampleRate", 106.6), ("BitDepth", 16.0)];
        check(
            "Redux2",
            &redux,
            BIT_SFX,
            &[("rate_on", 1.0), ("rate_hz", 106.6), ("bits_on", 0.0)],
        );
        // A limiter's input gain moves the threshold and is made up afterwards.
        let limiter = [("Gain", 8.976), ("Ceiling", -9.007)];
        check(
            "Limiter",
            &limiter,
            COMPRESSOR,
            &[("threshold", -17.983), ("makeup", 8.976)],
        );
        // Pedal's overdrive is symmetric: the soft curve (0), not the tube; its distortion is hard (1).
        check(
            "Pedal",
            &[("Type", 0.0), ("Gain", 0.11)],
            DRIVE,
            &[("curve", 0.0)],
        );
        check(
            "Pedal",
            &[("Type", 1.0), ("Gain", 0.15)],
            DRIVE,
            &[("curve", 1.0)],
        );
        // The legacy Auto Filter's cutoff is a MIDI pitch.
        let cutoff = 440.0 * 2f64.powf(66.0 / 12.0);
        let legacy = [("Cutoff", 135.0), ("Resonance", 0.2646)];
        check(
            "AutoFilter",
            &legacy,
            FILTER,
            &[("cutoff", cutoff), ("res", 0.2646 / 1.25)],
        );
        // Untitled's "Wobbly Octave Down".
        let shifter = [
            ("Global_ShifterMode", 2.0),
            ("Pitch_Coarse", -12.0),
            ("Pitch_Fine", -0.087),
            ("Pitch_WindowSize", 0.0705),
            ("Global_DryWet", 0.476),
        ];
        check(
            "Shifter",
            &shifter,
            PITCH,
            &[
                ("semitones", -12.0),
                ("fine", -8.7),
                ("grain", 70.5),
                ("mix", 0.476),
            ],
        );
        // witch4's "Drive Low": an octave down in 16 ms grains, sprayed, fed back.
        let drive_low = [
            ("Pitch", -11.05),
            ("Freq", 63.4),
            ("Spray", 13.9),
            ("Feedback", 0.317),
            ("NewDryWet", 0.398),
            ("SyncMode", 0.0),
            ("MsDelay", 1.0),
        ];
        let grain = 1000.0 / 63.4;
        let expected = [
            ("semitones", -11.05),
            ("grain", grain),
            ("spray", 13.9 / grain),
            ("sync", 0.0),
            ("ms", 1.0),
        ];
        check("GrainDelay", &drive_low, PITCH, &expected);
        // The cauldron's: a third up on 2/16, its 1 Hz grains as long as ours go.
        let third_up = [
            ("Pitch", 3.81),
            ("Freq", 1.0),
            ("SyncMode", 1.0),
            ("BeatDelayEnum", 1.0),
        ];
        check(
            "GrainDelay",
            &third_up,
            PITCH,
            &[("sync", 1.0), ("steps", 2.0), ("grain", 200.0)],
        );
        // witch3's -25 semitones are past two octaves: a delay. Unpitched, it is a delay too.
        let notes = check("GrainDelay", &[("Pitch", -25.0)], DELAY, &[]);
        assert!(notes[0].contains("-25.0 semitone"), "{notes:?}");
        check(
            "GrainDelay",
            &[("SyncMode", 1.0), ("BeatDelayEnum", 5.0)],
            DELAY,
            &[("sync", 1.0), ("steps_l", 6.0)],
        );

        for (class, params) in [
            ("Vocoder", &[][..]),
            ("Gate", &[]),
            ("Shifter", &[("Global_ShifterMode", 1.0)]),
        ] {
            assert!(
                matches!(convert(&device(class, params), BPM), Outcome::Dropped(_)),
                "{class}"
            );
        }
        assert_eq!(harmonizer_interval("Harmonizer - Fourth"), Some(5.0));
        assert_eq!(harmonizer_interval("Harmonizer - Octave Down"), Some(-12.0));
        assert_eq!(harmonizer_interval("Default"), None);
    }
}
