//! Third-party plugin devices: their descriptor and their saved state, decoded for the plugins
//! these sets use (Poise pads, Blue Cat parameters, Helm's patch name, Dexed's voice name).

use crate::xml::{Doc, NodeId, parse_number};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Plugin {
    pub name: String,
    pub is_instrument: bool,
    /// The plugin's own saved state (VST2 chunk or VST3 processor state).
    pub state: Vec<u8>,
    /// The preset name Live shows, often empty.
    pub preset_name: String,
}

pub fn read(doc: &Doc, desc: NodeId) -> Option<Plugin> {
    let info = *doc.children(desc).first()?;
    let (name, preset, state_tag, is_instrument) = match doc.tag(info) {
        "VstPluginInfo" => (
            doc.string(info, "PlugName"),
            doc.find(info, "Preset/VstPreset"),
            "Buffer",
            // effFlagsIsSynth
            (doc.f64(info, "Flags").unwrap_or(0.0) as u64) & 256 != 0,
        ),
        "Vst3PluginInfo" => (
            doc.string(info, "Name"),
            doc.find(info, "Preset/Vst3Preset"),
            "ProcessorState",
            doc.f64(info, "DeviceType") == Some(1.0),
        ),
        _ => (doc.string(info, "Name"), None, "", false),
    };
    let state = preset
        .and_then(|p| doc.child(p, state_tag))
        .map(|blob| decode_blob(doc.text(blob)))
        .unwrap_or_default();
    let preset_name = preset.map(|p| doc.string(p, "Name")).unwrap_or_default();
    Some(Plugin {
        name,
        is_instrument,
        state,
        preset_name,
    })
}

/// Live stores blobs as hex text broken over lines.
fn decode_blob(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let hex = |b: u8| (b as char).to_digit(16);
    digits
        .chunks(2)
        .map_while(|pair| match pair {
            [hi, lo] => Some((hex(*hi)? * 16 + hex(*lo)?) as u8),
            _ => None,
        })
        .collect()
}

impl Plugin {
    /// Helm's state: the patch as JSON, zero-padded.
    fn helm_json(&self) -> Option<serde_json::Value> {
        let end = self.state.iter().rposition(|&b| b != 0)? + 1;
        serde_json::from_slice(&self.state[..end]).ok()
    }

    /// Helm's patch name.
    pub fn helm_patch_name(&self) -> Option<String> {
        self.helm_json()?
            .get("patch_name")?
            .as_str()
            .map(str::to_string)
    }

    /// Helm's distortion when it is on: `(type, drive dB, mix, master volume as gain)`.
    /// Types: soft clip, hard clip, linear fold, sine fold.
    pub fn helm_distortion(&self) -> Option<(u32, f64, f64, f64)> {
        let json = self.helm_json()?;
        let settings = json.get("settings")?;
        let get = |name: &str| settings.get(name).and_then(serde_json::Value::as_f64);
        if get("distortion_on")? < 0.5 {
            return None;
        }
        // Helm's master volume knob is quadratic.
        let volume = get("volume").unwrap_or(1.0).powi(2);
        Some((
            get("distortion_type").unwrap_or(0.0) as u32,
            get("distortion_drive").unwrap_or(0.0).clamp(-30.0, 30.0),
            get("distortion_mix").unwrap_or(1.0),
            volume,
        ))
    }

    /// The name of Dexed's active voice.
    pub fn dexed_voice_name(&self) -> Option<String> {
        let xml = juce_xml(&self.state)?;
        let program = xml_attribute(&xml, "base64:program")?;
        let voice = juce_base64(&program)?;
        let name = voice.get(145..155)?;
        let name: String = name
            .iter()
            .map(|&b| {
                if (32..127).contains(&b) {
                    b as char
                } else {
                    ' '
                }
            })
            .collect();
        Some(name.trim().to_string()).filter(|n| !n.is_empty())
    }

    /// Dexed's output filter `(cutoff, resonance)`, both 0..1 (fully open is `(1, 0)`).
    pub fn dexed_filter(&self) -> Option<(f64, f64)> {
        let xml = juce_xml(&self.state)?;
        let root = &xml[..xml.find('>')?];
        let cutoff = parse_number(&xml_attribute(root, "cutoff")?)?;
        let reso = parse_number(&xml_attribute(root, "reso")?)?;
        Some((cutoff, reso))
    }

    /// Poise's pads that hold samples, by pad index.
    pub fn poise_pads(&self) -> Vec<PoisePad> {
        let values = poise_values(&self.state);
        let mut pads: BTreeMap<u32, PoisePad> = BTreeMap::new();
        for (key, value) in &values {
            let Some((index, field)) = key
                .strip_prefix("Pad")
                .and_then(super::leading_number::<u32>)
            else {
                continue;
            };
            pads.entry(index)
                .or_insert_with(|| PoisePad::new(index))
                .read(field, value);
        }
        for pad in pads.values_mut() {
            let get = |name: &str| values.get(&format!("Trigger{name}{}", pad.index));
            if let Some(note) = get("Low").and_then(|v| v.parse::<u8>().ok()) {
                pad.key_lo = note;
                pad.key_hi = get("High")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(note);
                pad.root = get("Root")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(note);
            }
            pad.layers.retain(|layer| !layer.file.is_empty());
        }
        pads.into_values()
            .filter(|p| !p.layers.is_empty())
            .collect()
    }

    /// Blue Cat's parameters, in plugin order.
    pub fn blue_cat(&self) -> Option<BlueCat> {
        let length = u32::from_le_bytes(self.state.get(..4)?.try_into().ok()?) as usize;
        let xml = String::from_utf8_lossy(self.state.get(4..4 + length.min(self.state.len() - 4))?);
        let preset = xml_attribute(&xml, "progName").unwrap_or_default();
        let start = xml.find("<inputParams")?;
        let element = &xml[start..xml[start..].find('>')? + start];
        let count = xml_attribute(element, "count")?.parse::<usize>().ok()?;
        let params = (0..count)
            .map(|i| {
                xml_attribute(element, &format!("p{i}"))
                    .and_then(|v| parse_number(&v))
                    .unwrap_or(0.0)
            })
            .collect();
        Some(BlueCat { preset, params })
    }
}

#[derive(Clone, Debug)]
pub struct BlueCat {
    pub preset: String,
    pub params: Vec<f64>,
}

impl BlueCat {
    pub fn get(&self, index: usize) -> f64 {
        self.params.get(index).copied().unwrap_or(0.0)
    }
}

#[derive(Clone, Debug)]
pub struct PoisePad {
    pub index: u32,
    pub name: String,
    pub key_lo: u8,
    pub key_hi: u8,
    pub root: u8,
    pub volume: f64,
    pub pitch: f64,
    pub balance: f64,
    pub velocity_to_amp: f64,
    pub choke: u32,
    pub one_shot: bool,
    pub layers: Vec<PoiseLayer>,
}

#[derive(Clone, Debug, Default)]
pub struct PoiseLayer {
    /// The path as Poise saved it (a Windows path here).
    pub file: String,
    pub pitch: f64,
    pub volume: f64,
    pub balance: f64,
    pub start_frame: f64,
    pub envelope: Option<[f64; 4]>,
    /// A setting whose meaning is unknown; reported when non-zero.
    pub sample_offset: f64,
}

impl PoiseLayer {
    /// The amp envelope `[attack, decay, sustain, release]`, switched on.
    fn envelope_mut(&mut self) -> &mut [f64; 4] {
        self.envelope.get_or_insert([0.0, 0.0, 1.0, 0.01])
    }
}

impl PoisePad {
    fn new(index: u32) -> Self {
        let note = (36 + index).min(127) as u8;
        PoisePad {
            index,
            name: String::new(),
            key_lo: note,
            key_hi: note,
            root: note,
            volume: 1.0,
            pitch: 0.0,
            balance: 0.5,
            velocity_to_amp: 1.0,
            choke: 0,
            one_shot: true,
            layers: Vec::new(),
        }
    }

    fn layer(&mut self, index: usize) -> &mut PoiseLayer {
        while self.layers.len() <= index {
            self.layers.push(PoiseLayer {
                volume: 1.0,
                balance: 0.5,
                ..PoiseLayer::default()
            });
        }
        &mut self.layers[index]
    }

    fn read(&mut self, field: &str, value: &str) {
        let number = parse_number(value);
        if let Some(rest) = field.strip_prefix("LayersSampleFile") {
            if let Ok(index) = rest.parse::<usize>() {
                self.layer(index).file = value.to_string();
            }
            return;
        }
        let layer_param = field
            .strip_prefix("LayersLayerPar")
            .and_then(super::leading_number::<usize>);
        if let Some((index, name)) = layer_param {
            let layer = self.layer(index);
            match (name, number) {
                ("Pitch", Some(v)) => layer.pitch = v,
                ("Volume", Some(v)) => layer.volume = v,
                ("Balance", Some(v)) => layer.balance = v,
                ("SampleStartPos", Some(v)) => layer.start_frame = v,
                ("SampleOffset", Some(v)) => layer.sample_offset = v,
                ("AmpEnvIsOn", _) if value == "True" => {
                    layer.envelope_mut();
                }
                ("AmpAttack", Some(v)) => layer.envelope_mut()[0] = v,
                ("AmpDecay", Some(v)) => layer.envelope_mut()[1] = v,
                ("AmpSustain", Some(v)) => layer.envelope_mut()[2] = v,
                ("AmpRelease", Some(v)) => layer.envelope_mut()[3] = v,
                _ => {}
            }
            return;
        }
        match (field, number) {
            ("PadName", _) => self.name = value.to_string(),
            ("Volume", Some(v)) => self.volume = v,
            ("Pitch", Some(v)) => self.pitch = v,
            ("Balance", Some(v)) => self.balance = v,
            ("VelToAmp", Some(v)) => self.velocity_to_amp = v,
            ("ChokeGroup", Some(v)) => self.choke = v.max(0.0) as u32,
            ("PlayMode", _) => self.one_shot = value == "OneShot",
            _ => {}
        }
    }
}

/// Poise's state: `"AutoFileData"`, then length-prefixed strings: a section name and
/// key/value pairs. The amp envelope is only used when its `AmpEnvIsOn` is `True`, which
/// [`PoisePad::read`] cannot see in order, so envelopes are filtered afterwards.
fn poise_values(state: &[u8]) -> BTreeMap<String, String> {
    let mut strings = Vec::new();
    let mut pos = 12;
    if !state.starts_with(b"AutoFileData") {
        return BTreeMap::new();
    }
    while pos + 4 <= state.len() {
        let length = u32::from_le_bytes(state[pos..pos + 4].try_into().unwrap()) as usize;
        if length > state.len() - pos - 4 {
            break;
        }
        // Latin-1.
        strings.push(
            state[pos + 4..pos + 4 + length]
                .iter()
                .map(|&b| b as char)
                .collect::<String>(),
        );
        pos += 4 + length;
    }
    let mut values: BTreeMap<String, String> = strings
        .get(1..)
        .unwrap_or_default()
        .chunks(2)
        .filter_map(|pair| match pair {
            [key, value] => Some((key.clone(), value.clone())),
            _ => None,
        })
        .collect();
    // Drop envelope values of layers whose envelope is off so `read` never sees them.
    let off: Vec<String> = values
        .iter()
        .filter(|(k, v)| k.ends_with("AmpEnvIsOn") && v.as_str() != "True")
        .map(|(k, _)| k.trim_end_matches("AmpEnvIsOn").to_string())
        .collect();
    values.retain(|key, _| {
        !off.iter().any(|prefix| {
            key.starts_with(prefix.as_str())
                && [
                    "AmpAttack",
                    "AmpDecay",
                    "AmpSustain",
                    "AmpRelease",
                    "AmpHold",
                ]
                .iter()
                .any(|f| key.ends_with(f))
        })
    });
    values
}

/// `copyXmlToBinary`: `"VC2!"`, a little-endian length, then UTF-8 XML.
fn juce_xml(state: &[u8]) -> Option<String> {
    if !state.starts_with(b"VC2!") {
        return None;
    }
    let length = u32::from_le_bytes(state.get(4..8)?.try_into().ok()?) as usize;
    let end = (8 + length).min(state.len());
    Some(
        String::from_utf8_lossy(&state[8..end])
            .trim_end_matches('\0')
            .to_string(),
    )
}

/// JUCE's `MemoryBlock::toBase64Encoding`: `"<size>.<chars>"`, six bits per character,
/// least significant bit first.
fn juce_base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b".ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+";
    let (size, data) = text.split_once('.')?;
    let size: usize = size.parse().ok()?;
    let mut out = vec![0u8; size];
    let mut bit = 0;
    for ch in data.bytes() {
        let value = ALPHABET.iter().position(|&a| a == ch)?;
        for b in 0..6 {
            if bit >= size * 8 {
                break;
            }
            if value & (1 << b) != 0 {
                out[bit >> 3] |= 1 << (bit & 7);
            }
            bit += 1;
        }
    }
    Some(out)
}

/// The unescaped value of `name="..."` in an XML snippet.
fn xml_attribute(xml: &str, name: &str) -> Option<String> {
    let needle = format!(" {name}=\"");
    let start = xml.find(&needle)? + needle.len();
    let end = xml[start..].find('"')? + start;
    Some(
        xml[start..end]
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}
