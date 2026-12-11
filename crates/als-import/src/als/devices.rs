//! Devices, rack chains and parameters.
//!
//! A parameter's stored `Manual` is stale while a rack macro drives it: Live recomputes it
//! from the macro on load. [`Parser::param`] does the same, following macros of macros, so
//! every [`Param::value`] is what Live would play (before arrangement automation).

use super::clips::{FileRef, file_name, file_ref};
use super::plugins::{self, Plugin};
use crate::xml::{Doc, NodeId, parse_number};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub struct Param {
    /// The effective value: the macro's position applied over the mapped range, or `Manual`.
    pub value: f64,
    pub manual: f64,
    /// `MidiControllerRange`: the full range of an unmapped parameter, the mapped sub-range of
    /// a mapped one.
    pub range: Option<(f64, f64)>,
    pub automation_id: Option<u32>,
    pub mapping: Option<MacroMapping>,
}

#[derive(Clone, Copy, Debug)]
pub struct MacroMapping {
    /// The macro's effective position, 0..127.
    pub macro_value: f64,
    /// `Some((lo, hi))` when the parameter is a switch: on while the macro lies in `lo..=hi`.
    pub thresholds: Option<(f64, f64)>,
}

impl Param {
    pub fn fixed(value: f64) -> Param {
        Param {
            value,
            manual: value,
            ..Param::default()
        }
    }

    pub fn on(&self) -> bool {
        self.value >= 0.5
    }

    /// The effective value of a parameter whose knob moves logarithmically (Hz, seconds):
    /// a macro sweeps such a range geometrically, not linearly.
    pub fn log_value(&self) -> f64 {
        self.swept_range()
            .filter(|&(lo, hi, _)| lo * hi > 0.0 && (hi / lo).abs() >= 4.0)
            .map_or(self.value, |(lo, hi, t)| lo * (hi / lo).powf(t))
    }

    /// A linear gain whose knob moves evenly in dB (compressor thresholds): a macro sweeps
    /// it evenly in dB between the range ends, -70 dB standing in for silence.
    pub fn db_linear_gain(&self) -> f64 {
        self.swept_range().map_or(self.value, |(lo, hi, t)| {
            let (lo_db, hi_db) = (gain_db(lo), gain_db(hi));
            from_db(lo_db + (hi_db - lo_db) * t)
        })
    }

    /// A linear gain on a mixer-style fader (track, chain and send volumes): a macro moves
    /// the fader's travel, not its gain. See [`fader_position`].
    pub fn fader_gain(&self) -> f64 {
        self.swept_range().map_or(self.value, |(lo, hi, t)| {
            let (lo, hi) = (fader_position(gain_db(lo)), fader_position(gain_db(hi)));
            from_db(fader_db(lo + (hi - lo) * t))
        })
    }

    /// A gain knob reaching past +6 dB (Utility's -inf..+35 dB): even in dB, its bottom read
    /// as the mirror of its top. An estimate; the file stores no knob curve.
    pub fn knob_gain(&self) -> f64 {
        self.swept_range().map_or(self.value, |(lo, hi, t)| {
            let hi_db = gain_db(hi);
            let lo_db = if lo <= super::MIN_GAIN * 1.01 {
                -hi_db.abs()
            } else {
                gain_db(lo)
            };
            from_db(lo_db + (hi_db - lo_db) * t)
        })
    }

    /// `(range start, range end, macro position 0..1)` for a macro-swept parameter.
    fn swept_range(&self) -> Option<(f64, f64, f64)> {
        match (self.mapping, self.range) {
            (Some(mapping), Some((lo, hi))) if mapping.thresholds.is_none() => {
                Some((lo, hi, mapping.macro_value / 127.0))
            }
            _ => None,
        }
    }
}

fn gain_db(gain: f64) -> f64 {
    20.0 * gain.max(super::MIN_GAIN).log10()
}

fn from_db(db: f64) -> f64 {
    if db <= -69.9 {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

/// Live's volume fader travel (0..1) for a gain in dB: 0 dB at 85 %, +6 dB at the top, and
/// 40 dB per decade of travel below 0 dB. An estimate (the file stores no taper) that puts
/// the factory racks' "Volume" macros at their default 116.7 over -70..+3 dB on 0 dB.
pub fn fader_position(db: f64) -> f64 {
    if db >= 0.0 {
        0.85 + db / 40.0
    } else if db <= -69.9 {
        0.0
    } else {
        0.85 * 10f64.powf(db / 40.0)
    }
}

fn fader_db(position: f64) -> f64 {
    if position >= 0.85 {
        (position - 0.85) * 40.0
    } else if position <= 1e-6 {
        -70.0
    } else {
        40.0 * (position / 0.85).log10()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Device {
    /// The XML tag, Live's internal class name (`OriginalSimpler`, `AutoFilter2`, ...).
    pub class: String,
    /// The title bar name the user or a preset gave it; empty for the default name.
    pub user_name: String,
    /// The file stem of the preset the device came from, e.g. "Glitch Delay".
    pub preset: String,
    /// The effective on switch.
    pub on: Param,
    /// Every numeric parameter and setting by its path inside the device
    /// (`"Filter_Frequency"`, `"Lfo/Frequency"`, `"Bands.3/ParameterA/Gain"`), wrapper
    /// `Slot/Value` steps left out.
    pub params: BTreeMap<String, Param>,
    pub chains: Vec<Chain>,
    /// Rack return chains (fed by chain sends or chain output routing).
    pub return_chains: Vec<Chain>,
    /// Simpler and Sampler zones.
    pub sample_parts: Vec<SamplePart>,
    pub plugin: Option<Plugin>,
}

#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub name: String,
    pub devices: Vec<Device>,
    /// Linear gain.
    pub volume: Param,
    pub pan: Param,
    /// The chain activator.
    pub on: Param,
    /// `[min, max, crossfade_min, crossfade_max]` on the rack's chain selector, 0..127.
    pub selector_zone: Option<[f64; 4]>,
    pub pad: Option<DrumPad>,
    /// `(return chain index, level as linear gain)`, active sends only.
    pub sends: Vec<(usize, Param)>,
    /// The return chain this chain's output goes into instead of the rack output.
    pub output_return: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct DrumPad {
    /// The MIDI key that triggers the pad: `128 - ReceivingNote`.
    pub note: u8,
    /// The key the pad's instrument receives.
    pub sending_note: u8,
    /// 0 = none.
    pub choke: u32,
}

#[derive(Clone, Debug)]
pub struct SamplePart {
    pub name: String,
    pub file: FileRef,
    pub root_key: u8,
    pub key_range: (u8, u8),
    pub velocity_range: (u8, u8),
    pub detune_cents: f64,
    /// Linear gain.
    pub volume: f64,
    pub pan: f64,
    pub start_frame: f64,
    pub end_frame: f64,
    /// Sustain loop in frames, when looping is on.
    pub sustain_loop: Option<(f64, f64)>,
    pub sample_rate: f64,
    pub frames: f64,
}

const RACKS: [&str; 4] = [
    "InstrumentGroupDevice",
    "AudioEffectGroupDevice",
    "DrumGroupDevice",
    "MidiEffectGroupDevice",
];

fn is_rack(class: &str) -> bool {
    RACKS.contains(&class)
}

/// Subtrees that are not device parameters, or that are read separately.
const SKIPPED: [&str; 14] = [
    "Branches",
    "ReturnBranches",
    "Devices",
    "LastPresetRef",
    "SourceContext",
    "PluginDesc",
    "ParameterList",
    "MultiSampleMap",
    "SampleRef",
    "ModulationTarget",
    "AutomationTarget",
    "MacroVariations",
    "MacroSnapshots",
    "ImpulseResponseHandler",
];

impl Device {
    /// The name to show: the title-bar name, else the preset, else the device type.
    pub fn label(&self) -> String {
        if !self.user_name.is_empty() {
            self.user_name.clone()
        } else if !self.preset.is_empty() {
            self.preset.clone()
        } else if let Some(plugin) = &self.plugin {
            plugin.name.clone()
        } else {
            display_class(&self.class).to_string()
        }
    }

    pub fn param(&self, path: &str) -> Option<&Param> {
        self.params.get(path)
    }

    /// The effective value at `path`, or `default` when the device lacks it.
    pub fn f(&self, path: &str, default: f64) -> f64 {
        self.param(path).map_or(default, |p| p.value)
    }

    /// The effective value of a logarithmic parameter (see [`Param::log_value`]).
    pub fn log(&self, path: &str, default: f64) -> f64 {
        self.param(path).map_or(default, Param::log_value)
    }

    pub fn flag(&self, path: &str) -> bool {
        self.param(path).is_some_and(Param::on)
    }

    pub(crate) fn collect<'a>(&'a self, out: &mut Vec<&'a Device>) {
        out.push(self);
        for chain in self.chains.iter().chain(&self.return_chains) {
            for device in &chain.devices {
                device.collect(out);
            }
        }
    }
}

/// Live's names for its internal device classes.
pub fn display_class(class: &str) -> &str {
    match class {
        "OriginalSimpler" => "Simpler",
        "MultiSampler" => "Sampler",
        "InstrumentVector" => "Wavetable",
        "UltraAnalog" => "Analog",
        "StringStudio" => "Tension",
        "InstrumentGroupDevice" => "Instrument Rack",
        "AudioEffectGroupDevice" => "Audio Effect Rack",
        "DrumGroupDevice" => "Drum Rack",
        "MidiEffectGroupDevice" => "MIDI Effect Rack",
        "Compressor2" => "Compressor",
        "Chorus2" => "Chorus-Ensemble",
        "AutoFilter2" | "AutoFilter" => "Auto Filter",
        "Redux2" => "Redux",
        "Tube" => "Dynamic Tube",
        "StereoGain" => "Utility",
        "Hybrid" => "Hybrid Reverb",
        "Eq8" => "EQ Eight",
        "ChannelEq" => "Channel EQ",
        "MidiArpeggiator" => "Arpeggiator",
        "MxDeviceAudioEffect" | "MxDeviceInstrument" | "MxDeviceMidiEffect" => {
            "Max for Live device"
        }
        "PluginDevice" => "Plug-in",
        "DrumBuss" => "Drum Buss",
        "GlueCompressor" => "Glue Compressor",
        "GrainDelay" => "Grain Delay",
        "AutoPan" => "Auto Pan",
        other => other,
    }
}

/// Reads devices and parameters, resolving rack macros (memoised per parameter).
pub struct Parser<'a> {
    doc: &'a Doc,
    macro_values: RefCell<HashMap<NodeId, f64>>,
}

impl<'a> Parser<'a> {
    pub fn new(doc: &'a Doc) -> Self {
        Parser {
            doc,
            macro_values: RefCell::new(HashMap::new()),
        }
    }

    /// The devices of a `<Devices>` list, in order.
    pub fn device_list(&self, list: NodeId) -> Vec<Device> {
        self.doc
            .children(list)
            .iter()
            .filter(|&&node| self.is_device(node))
            .map(|&node| self.device(node))
            .collect()
    }

    fn is_device(&self, node: NodeId) -> bool {
        self.doc.child(node, "On").is_some() && self.doc.child(node, "LastPresetRef").is_some()
    }

    pub fn device(&self, node: NodeId) -> Device {
        let doc = self.doc;
        let mut device = Device {
            class: doc.tag(node).to_string(),
            user_name: doc.string(node, "UserName"),
            preset: preset_name(doc, node),
            on: doc
                .child(node, "On")
                .map(|on| self.param(on))
                .unwrap_or_else(|| Param::fixed(1.0)),
            ..Device::default()
        };
        self.collect_params(node, node, &mut device);
        let chains = |tag: &str| match doc.child(node, tag) {
            Some(branches) => doc
                .children(branches)
                .iter()
                .map(|&b| self.chain(b))
                .collect(),
            None => Vec::new(),
        };
        device.chains = chains("Branches");
        device.return_chains = chains("ReturnBranches");
        device.sample_parts = doc
            .find_all(node, "Player/MultiSampleMap/SampleParts/MultiSamplePart")
            .into_iter()
            .map(|part| sample_part(doc, part))
            .collect();
        if let Some(desc) = doc.child(node, "PluginDesc") {
            device.plugin = plugins::read(doc, desc);
        }
        device
    }

    fn collect_params(&self, device: NodeId, node: NodeId, out: &mut Device) {
        for &child in self.doc.children(node) {
            let tag = self.doc.tag(child);
            if SKIPPED.contains(&tag) || (child != device && self.is_device(child)) {
                continue;
            }
            if self.doc.child(child, "Manual").is_some() {
                let path = self.relative_path(device, child);
                out.params.entry(path).or_insert_with(|| self.param(child));
            } else if self.doc.children(child).is_empty() {
                if let Some(number) = self.doc.attr(child, "Value").and_then(parse_number) {
                    let path = self.relative_path(device, child);
                    out.params.entry(path).or_insert(Param::fixed(number));
                }
            } else {
                self.collect_params(device, child, out);
            }
        }
    }

    fn relative_path(&self, device: NodeId, node: NodeId) -> String {
        let mut parts = Vec::new();
        let mut current = node;
        while current != device {
            let tag = self.doc.tag(current);
            if tag != "Slot" && tag != "Value" {
                parts.push(tag);
            }
            match self.doc.parent(current) {
                Some(parent) => current = parent,
                None => break,
            }
        }
        parts.reverse();
        parts.join("/")
    }

    /// The parameter at `path` under `parent`, or a fixed `default` when there is none.
    pub fn param_at(&self, parent: Option<NodeId>, path: &str, default: f64) -> Param {
        parent
            .and_then(|node| self.doc.find(node, path))
            .map_or_else(|| Param::fixed(default), |node| self.param(node))
    }

    /// An automatable parameter element (one with a `Manual` child).
    pub fn param(&self, node: NodeId) -> Param {
        let doc = self.doc;
        let manual = doc.f64(node, "Manual").unwrap_or(0.0);
        let range = doc
            .f64(node, "MidiControllerRange/Min")
            .zip(doc.f64(node, "MidiControllerRange/Max"));
        let automation_id = doc
            .child(node, "AutomationTarget")
            .and_then(|t| doc.attr(t, "Id"))
            .and_then(|id| id.parse().ok());
        let mut param = Param {
            value: manual,
            manual,
            range,
            automation_id,
            mapping: None,
        };
        let Some(key_midi) = doc.child(node, "KeyMidi") else {
            return param;
        };
        if doc.value(key_midi, "Channel") != Some("16") {
            return param;
        }
        let Some(macro_index) = doc
            .value(key_midi, "NoteOrController")
            .and_then(|v| v.parse::<usize>().ok())
        else {
            return param;
        };
        let Some(macro_node) = self
            .driving_rack(node)
            .and_then(|rack| doc.child(rack, &format!("MacroControls.{macro_index}")))
        else {
            return param;
        };
        let macro_value = self.macro_value(macro_node).clamp(0.0, 127.0);
        let thresholds = doc
            .f64(node, "MidiCCOnOffThresholds/Min")
            .zip(doc.f64(node, "MidiCCOnOffThresholds/Max"))
            .filter(|_| range.is_none());
        param.value = match (range, thresholds) {
            (Some((lo, hi)), _) => lo + (hi - lo) * macro_value / 127.0,
            (None, Some((lo, hi))) => switch_on(lo, hi, macro_value) as u8 as f64,
            (None, None) => manual,
        };
        param.mapping = Some(MacroMapping {
            macro_value,
            thresholds,
        });
        param
    }

    fn macro_value(&self, macro_node: NodeId) -> f64 {
        if let Some(&value) = self.macro_values.borrow().get(&macro_node) {
            return value;
        }
        let value = self.param(macro_node).value;
        self.macro_values.borrow_mut().insert(macro_node, value);
        value
    }

    /// The rack whose macros drive a parameter: the rack containing the parameter's device,
    /// except that a rack's own chain selector belongs to its own macros.
    fn driving_rack(&self, param: NodeId) -> Option<NodeId> {
        let doc = self.doc;
        let owner = doc.ancestor_where(doc.parent(param)?, |n| self.is_device(n))?;
        if doc.tag(param) == "ChainSelector"
            && doc.parent(param) == Some(owner)
            && is_rack(doc.tag(owner))
        {
            return Some(owner);
        }
        doc.ancestor_where(doc.parent(owner)?, |n| {
            is_rack(doc.tag(n)) && self.is_device(n)
        })
    }

    fn chain(&self, branch: NodeId) -> Chain {
        let doc = self.doc;
        let name = doc
            .value(branch, "Name/EffectiveName")
            .or_else(|| doc.value(branch, "Name"))
            .unwrap_or_default()
            .to_string();
        let devices = doc
            .find(branch, "DeviceChain")
            .and_then(|chain| {
                doc.children(chain)
                    .iter()
                    .find_map(|&inner| doc.child(inner, "Devices"))
            })
            .map(|list| self.device_list(list))
            .unwrap_or_default();
        let mixer = doc.child(branch, "MixerDevice");
        let selector_zone = doc.child(branch, "BranchSelectorRange").and_then(|r| {
            Some([
                doc.f64(r, "Min")?,
                doc.f64(r, "Max")?,
                doc.f64(r, "CrossfadeMin")?,
                doc.f64(r, "CrossfadeMax")?,
            ])
        });
        let pad = doc.child(branch, "BranchInfo").and_then(|info| {
            let receiving = doc.f64(info, "ReceivingNote")?;
            Some(DrumPad {
                note: (128.0 - receiving).clamp(0.0, 127.0) as u8,
                sending_note: doc
                    .f64(info, "SendingNote")
                    .unwrap_or(60.0)
                    .clamp(0.0, 127.0) as u8,
                choke: doc.f64(info, "ChokeGroup").unwrap_or(0.0).max(0.0) as u32,
            })
        });
        let sends = mixer
            .map(|m| {
                doc.find_all(m, "SendInfos/AudioBranchSendInfo")
                    .into_iter()
                    .filter(|&info| doc.bool(info, "Active").unwrap_or(true))
                    .filter_map(|info| {
                        let index = doc.f64(info, "Index")? as usize;
                        let send = doc.child(info, "Send")?;
                        Some((index, self.param(send)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let output_return = mixer
            .and_then(|m| doc.value(m, "RoutingHelper/Routable/Target"))
            .and_then(return_chain_target);
        Chain {
            name,
            devices,
            volume: self.param_at(mixer, "Volume", 1.0),
            pan: self.param_at(mixer, "Panorama", 0.0),
            on: self.param_at(mixer, "Speaker", 1.0),
            selector_zone,
            pad,
            sends,
            output_return,
        }
    }
}

/// `MidiCCOnOffThresholds`: on inside `lo..=hi`; `lo > hi` inverts (off only in `hi..lo`).
fn switch_on(lo: f64, hi: f64, value: f64) -> bool {
    if lo <= hi {
        (lo..=hi).contains(&value)
    } else {
        !(hi <= value && value < lo)
    }
}

/// `AudioOut/Track.15/DeviceIn.0.R0,ChainIn` routes a chain into return chain 0.
fn return_chain_target(target: &str) -> Option<usize> {
    let device_in = target
        .split('/')
        .find(|part| part.starts_with("DeviceIn"))?;
    let marker = device_in.rfind(".R")?;
    super::leading_number(&device_in[marker + 2..]).map(|(index, _)| index)
}

fn preset_name(doc: &Doc, device: NodeId) -> String {
    let file = doc
        .find(device, "LastPresetRef/Value")
        .and_then(|value| doc.children(value).first().copied())
        .and_then(|preset| doc.child(preset, "FileRef"));
    let Some(file) = file else {
        return String::new();
    };
    let path = doc
        .value(file, "RelativePath")
        .filter(|p| !p.is_empty())
        .or_else(|| doc.value(file, "Path"))
        .unwrap_or_default();
    let name = file_name(path);
    // A path without a preset file names a default device folder, not a preset.
    [".adv", ".adg", ".vstpreset", ".amxd"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or_default()
        .to_string()
}

fn sample_part(doc: &Doc, part: NodeId) -> SamplePart {
    let file = doc
        .find(part, "SampleRef/FileRef")
        .map(|f| file_ref(doc, f))
        .unwrap_or_default();
    let range = |path: &str| {
        (
            doc.f64(part, &format!("{path}/Min"))
                .unwrap_or(0.0)
                .clamp(0.0, 127.0) as u8,
            doc.f64(part, &format!("{path}/Max"))
                .unwrap_or(127.0)
                .clamp(0.0, 127.0) as u8,
        )
    };
    let sustain_loop = doc.child(part, "SustainLoop").and_then(|lp| {
        let mode = doc.f64(lp, "Mode").unwrap_or(0.0);
        (mode != 0.0).then(|| {
            (
                doc.f64(lp, "Start").unwrap_or(0.0),
                doc.f64(lp, "End").unwrap_or(0.0),
            )
        })
    });
    SamplePart {
        name: doc.string(part, "Name"),
        file,
        root_key: doc.f64(part, "RootKey").unwrap_or(60.0).clamp(0.0, 127.0) as u8,
        key_range: range("KeyRange"),
        velocity_range: range("VelocityRange"),
        detune_cents: doc.f64(part, "Detune").unwrap_or(0.0),
        volume: doc.f64(part, "Volume").unwrap_or(1.0),
        pan: doc.f64(part, "Panorama").unwrap_or(0.0),
        start_frame: doc.f64(part, "SampleStart").unwrap_or(0.0),
        end_frame: doc.f64(part, "SampleEnd").unwrap_or(0.0),
        sustain_loop,
        sample_rate: doc
            .f64(part, "SampleRef/DefaultSampleRate")
            .unwrap_or(44_100.0),
        frames: doc.f64(part, "SampleRef/DefaultDuration").unwrap_or(0.0),
    }
}
