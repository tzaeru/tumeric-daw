//! Reading a Live set into a model of our own: tempo, transport, tracks with their mixer,
//! devices (parameters with rack macros applied), clips and automation envelopes.
//!
//! Times are in beats (quarter notes), as Live stores them. Live 11 and 12 differ only in
//! names this module hides (`MasterTrack`/`MainTrack`, note attributes Live 12 omits).

mod clips;
mod devices;
mod plugins;

pub use clips::{AudioClip, ClipLoop, FileRef, MidiClip, MidiNote, file_name, file_stem};
pub use devices::{Chain, Device, DrumPad, MacroMapping, Param, SamplePart, display_class};
pub use plugins::{BlueCat, Plugin, PoiseLayer, PoisePad};

use crate::xml::{Doc, NodeId};
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Live stores the value before the first automation point at this "beat" (-2 years in
/// seconds); it means "from the start".
pub const PRE_SONG_TIME: f64 = -63_072_000.0;
/// Live's -inf for volumes and sends (-70 dB).
pub const MIN_GAIN: f64 = 0.000_316_227_757_1;

#[derive(Debug)]
pub struct LiveSet {
    pub path: PathBuf,
    /// "Ableton Live 12.2.1".
    pub creator: String,
    /// 11 or 12.
    pub major: u32,
    /// `(beat, bpm)` in file order: two events on one beat are a step. Only the tempo knob's
    /// value when the tempo is not automated.
    pub tempo_events: Vec<(f64, f64)>,
    pub time_signature: (u32, u32),
    pub transport: Transport,
    /// Every track in display order, return tracks last.
    pub tracks: Vec<Track>,
    pub main: Track,
}

#[derive(Clone, Copy, Debug)]
pub struct Transport {
    pub loop_on: bool,
    pub loop_start: f64,
    pub loop_length: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Midi,
    Audio,
    Group,
    Return,
    Main,
}

#[derive(Debug)]
pub struct Track {
    pub kind: TrackKind,
    /// What Live shows, e.g. "5-Warehouse Stutter Kit".
    pub name: String,
    pub mixer: Mixer,
    /// Signal order: MIDI effects, instrument, audio effects.
    pub devices: Vec<Device>,
    pub midi_clips: Vec<MidiClip>,
    pub audio_clips: Vec<AudioClip>,
    /// Clips that never play in the arrangement.
    pub session_clips: usize,
    pub take_lane_clips: usize,
    pub envelopes: Vec<Envelope>,
}

#[derive(Debug)]
pub struct Mixer {
    /// Linear gain, 1.0 = 0 dB.
    pub volume: Param,
    /// -1..1.
    pub pan: Param,
    /// The track activator: off = muted.
    pub speaker: Param,
    /// Linear gain per return track, in return order.
    pub sends: Vec<Param>,
}

#[derive(Clone, Debug)]
pub struct Envelope {
    /// The `AutomationTarget` id of the parameter.
    pub target: u32,
    pub events: Vec<EnvelopeEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvelopeEvent {
    /// Beats; the "before the song" sentinel reads as 0.
    pub time: f64,
    pub value: f64,
    /// Bool and enum events hold their value; float events ramp to the next one.
    pub ramps: bool,
}

impl Envelope {
    /// The value at the start of the song.
    pub fn initial(&self) -> Option<f64> {
        self.value_at(0.0)
    }

    /// The value at `beat`: steps hold, floats ramp linearly.
    pub fn value_at(&self, beat: f64) -> Option<f64> {
        let first = self.events.first()?;
        if beat < first.time {
            return Some(first.value);
        }
        let index = self.events.iter().rposition(|e| e.time <= beat)?;
        let event = self.events[index];
        match self.events.get(index + 1) {
            Some(next) if event.ramps && next.time > event.time => {
                let t = (beat - event.time) / (next.time - event.time);
                Some(event.value + (next.value - event.value) * t)
            }
            _ => Some(event.value),
        }
    }

    /// The one value the envelope holds throughout, if it never changes.
    pub fn constant(&self) -> Option<f64> {
        let first = self.events.first()?.value;
        self.events
            .iter()
            .all(|e| (e.value - first).abs() <= 1e-9 * first.abs().max(1.0))
            .then_some(first)
    }
}

impl Track {
    pub fn envelope(&self, target: Option<u32>) -> Option<&Envelope> {
        let target = target?;
        self.envelopes.iter().find(|e| e.target == target)
    }

    /// The name without Live's generated `"3-"` prefix.
    pub fn display_name(&self) -> String {
        strip_index_prefix(&self.name)
    }

    pub fn has_clips(&self) -> bool {
        !self.midi_clips.is_empty() || !self.audio_clips.is_empty()
    }

    /// Every device in the track, depth first, with chains and return chains.
    pub fn all_devices(&self) -> Vec<&Device> {
        let mut out = Vec::new();
        for device in &self.devices {
            device.collect(&mut out);
        }
        out
    }

    /// A readable name for an automation target on this track.
    pub fn describe_target(&self, target: u32) -> String {
        let mixer = [
            ("track volume", &self.mixer.volume),
            ("track pan", &self.mixer.pan),
            ("track on/off", &self.mixer.speaker),
        ];
        for (name, param) in mixer {
            if param.automation_id == Some(target) {
                return name.into();
            }
        }
        for (index, send) in self.mixer.sends.iter().enumerate() {
            if send.automation_id == Some(target) {
                return format!("send {}", (b'A' + index as u8) as char);
            }
        }
        for device in self.all_devices() {
            for (path, param) in &device.params {
                if param.automation_id == Some(target) {
                    return format!("{} › {path}", device.label());
                }
            }
        }
        format!("parameter #{target}")
    }
}

/// `"5-Warehouse Stutter Kit"` → `"Warehouse Stutter Kit"`, `"A-Reverb"` → `"Reverb"`.
pub fn strip_index_prefix(name: &str) -> String {
    let Some((prefix, rest)) = name.split_once('-') else {
        return name.to_string();
    };
    let generated = !prefix.is_empty()
        && (prefix.chars().all(|c| c.is_ascii_digit())
            || (prefix.len() == 1 && prefix.chars().all(|c| c.is_ascii_uppercase())));
    if generated && !rest.is_empty() {
        rest.to_string()
    } else {
        name.to_string()
    }
}

/// Reads a gzipped `.als` or its plain XML.
pub fn read_set_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut text)
            .with_context(|| format!("decompressing {}", path.display()))?;
        text
    } else {
        bytes
    };
    String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8 XML", path.display()))
}

pub fn parse_file(path: &Path) -> Result<LiveSet> {
    let text = read_set_text(path)?;
    let doc = Doc::parse(&text).with_context(|| format!("parsing {}", path.display()))?;
    parse(&doc, path)
}

fn parse(doc: &Doc, path: &Path) -> Result<LiveSet> {
    let root = doc.root();
    if doc.tag(root) != "Ableton" {
        bail!("not a Live set: the root element is <{}>", doc.tag(root));
    }
    let creator = doc.attr(root, "Creator").unwrap_or_default().to_string();
    let minor = doc.attr(root, "MinorVersion").unwrap_or_default();
    let major = minor
        .split(['.', '_'])
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let set = doc
        .child(root, "LiveSet")
        .context("the file has no LiveSet")?;
    let devices = devices::Parser::new(doc);

    let main_node = doc
        .child(set, "MainTrack")
        .or_else(|| doc.child(set, "MasterTrack"))
        .context("the set has no main track")?;
    let main = read_track(doc, &devices, main_node, TrackKind::Main);
    let mixer = doc
        .find(main_node, "DeviceChain/Mixer")
        .context("main mixer")?;
    let tempo = doc.f64(mixer, "Tempo/Manual").unwrap_or(120.0);
    let tempo_id = doc
        .find(mixer, "Tempo/AutomationTarget")
        .and_then(|n| doc.attr(n, "Id"))
        .and_then(|id| id.parse().ok());
    let tempo_events = main
        .envelope(tempo_id)
        .map(|env| env.events.iter().map(|e| (e.time, e.value)).collect())
        .filter(|events: &Vec<(f64, f64)>| !events.is_empty())
        .unwrap_or_else(|| vec![(0.0, tempo)]);
    let time_signature =
        decode_time_signature(doc.f64(mixer, "TimeSignature/Manual").unwrap_or(201.0));
    let transport = Transport {
        loop_on: doc.bool(set, "Transport/LoopOn").unwrap_or(false),
        loop_start: doc.f64(set, "Transport/LoopStart").unwrap_or(0.0),
        loop_length: doc.f64(set, "Transport/LoopLength").unwrap_or(0.0),
    };

    let mut tracks = Vec::new();
    if let Some(list) = doc.child(set, "Tracks") {
        for &node in doc.children(list) {
            let kind = match doc.tag(node) {
                "MidiTrack" => TrackKind::Midi,
                "AudioTrack" => TrackKind::Audio,
                "GroupTrack" => TrackKind::Group,
                "ReturnTrack" => TrackKind::Return,
                _ => continue,
            };
            tracks.push(read_track(doc, &devices, node, kind));
        }
    }

    Ok(LiveSet {
        path: path.to_path_buf(),
        creator,
        major,
        tempo_events,
        time_signature,
        transport,
        tracks,
        main,
    })
}

/// The number a text starts with, and the rest: `"12Volume"` → `(12, "Volume")`.
fn leading_number<T: std::str::FromStr>(text: &str) -> Option<(T, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// Live's time signature code: `(numerator - 1) + 99 * log2(denominator)`.
pub fn decode_time_signature(code: f64) -> (u32, u32) {
    let code = code.max(0.0) as u32;
    (code % 99 + 1, 1 << (code / 99).min(4))
}

fn read_track(doc: &Doc, devices: &devices::Parser, node: NodeId, kind: TrackKind) -> Track {
    let name = doc
        .value(node, "Name/EffectiveName")
        .unwrap_or(match kind {
            TrackKind::Main => "Main",
            _ => "Track",
        })
        .to_string();
    let mixer = doc.find(node, "DeviceChain/Mixer");
    let mixer = Mixer {
        volume: devices.param_at(mixer, "Volume", 1.0),
        pan: devices.param_at(mixer, "Pan", 0.0),
        speaker: devices.param_at(mixer, "Speaker", 1.0),
        sends: mixer
            .map_or(Vec::new(), |m| doc.find_all(m, "Sends/TrackSendHolder"))
            .into_iter()
            .filter_map(|holder| doc.child(holder, "Send"))
            .map(|send| devices.param(send))
            .collect(),
    };
    let device_list = doc
        .find(node, "DeviceChain/DeviceChain/Devices")
        .map(|list| devices.device_list(list))
        .unwrap_or_default();
    let sequencer = doc.find(node, "DeviceChain/MainSequencer");
    let sequenced = |path: &str| sequencer.map_or(Vec::new(), |s| doc.find_all(s, path));
    let count_children =
        |nodes: Vec<NodeId>| -> usize { nodes.iter().map(|&n| doc.children(n).len()).sum() };
    let midi_clips = sequenced("ClipTimeable/ArrangerAutomation/Events/MidiClip")
        .into_iter()
        .map(|clip| clips::midi_clip(doc, clip))
        .collect();
    let audio_clips = sequenced("Sample/ArrangerAutomation/Events/AudioClip")
        .into_iter()
        .map(|clip| clips::audio_clip(doc, clip))
        .collect();
    let session_clips = count_children(sequenced("ClipSlotList/ClipSlot/ClipSlot/Value"));
    let take_lane_clips =
        count_children(doc.find_all(node, "TakeLanes/TakeLanes/TakeLane/ClipAutomation/Events"));
    let envelopes = doc
        .find_all(node, "AutomationEnvelopes/Envelopes/AutomationEnvelope")
        .into_iter()
        .filter_map(|env| read_envelope(doc, env))
        .collect();
    Track {
        kind,
        name,
        mixer,
        devices: device_list,
        midi_clips,
        audio_clips,
        session_clips,
        take_lane_clips,
        envelopes,
    }
}

fn read_envelope(doc: &Doc, node: NodeId) -> Option<Envelope> {
    let target = doc.value(node, "EnvelopeTarget/PointeeId")?.parse().ok()?;
    let events = doc.find(node, "Automation/Events")?;
    let events = doc
        .children(events)
        .iter()
        .filter_map(|&event| {
            let time = crate::xml::parse_number(doc.attr(event, "Time")?)?;
            let value = crate::xml::parse_number(doc.attr(event, "Value")?)?;
            Some(EnvelopeEvent {
                time: if time <= PRE_SONG_TIME / 2.0 {
                    0.0
                } else {
                    time.max(0.0)
                },
                value,
                ramps: doc.tag(event) == "FloatEvent",
            })
        })
        .collect();
    Some(Envelope { target, events })
}
