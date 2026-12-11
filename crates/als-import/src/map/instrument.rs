//! Instruments: drum racks, Simpler, Sampler and Poise become Tumeric Sampler kits; synths
//! (Live's and third-party) become Tumeric FM recipes picked by preset name.

use super::flatten::{chain_gain, is_instrument};
use super::units::db;
use crate::als::{Chain, Device, FileRef, SamplePart, file_name, file_stem};
use crate::contract::SAMPLER;
use crate::kit::{Kit, LoopRange, Mode, Zone};
use crate::plugin_state::PluginState;
use crate::recipes::{self, Recipes};
use crate::samples::{Character, Copier, Found, SampleFinder, SampleKind};
use anyhow::Result;
use song::note_name;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where the samples of a song come from, and what had to stand in for missing ones.
pub struct Samples {
    pub finder: SampleFinder,
    pub copier: Copier,
    /// The folder copies go to (`samples/` beside the song); missing files are expected there
    /// too.
    pub dir: PathBuf,
    /// By original file: the substitute, its kind and who uses it.
    pub substitutions: BTreeMap<String, (PathBuf, SampleKind, Vec<String>)>,
    /// By original file: who uses it.
    pub missing: BTreeMap<String, Vec<String>>,
}

pub struct SampleUse {
    /// The path the kit stores: relative to the song's folder (`samples/kick.wav`) when the
    /// file is in it, so the folder can move, else absolute.
    pub path: String,
    /// The kind of the stand-in that plays instead of the original sound, if one does: frame
    /// positions from the set do not apply then.
    pub stand_in: Option<SampleKind>,
}

/// Who uses a sample, for the report, told whether a stand-in plays it: the user's name
/// for the zone changes then (see [`zone_name`]).
pub type User<'u> = &'u dyn Fn(bool) -> String;

impl Samples {
    pub fn file(&mut self, file: &FileRef, user: User) -> Result<SampleUse> {
        self.file_in_kit(file, user, None)
    }

    /// A kit's sound: a missing one gets a stand-in of the kit's character.
    pub fn file_in_kit(
        &mut self,
        file: &FileRef,
        user: User,
        character: Option<Character>,
    ) -> Result<SampleUse> {
        let found = self.finder.find_in_kit(file, character);
        self.use_found(found, file.display_path(), file.file_name(), user)
    }

    /// A file a plugin saved by its (Windows) path.
    pub fn path(&mut self, path: &str, user: User) -> Result<SampleUse> {
        let found = self.finder.find_path(path);
        self.use_found(found, path, file_name(path), user)
    }

    /// The song's folder: the one the samples folder is in.
    fn song_dir(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }

    /// `path` as a kit stores it: relative to the song's folder when inside it.
    fn kit_path(&self, path: &Path) -> String {
        match path.strip_prefix(self.song_dir()) {
            Ok(relative) if !relative.as_os_str().is_empty() => relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            _ => path.display().to_string(),
        }
    }

    /// Whether a kit's file is there, a relative one looked up from the song's folder.
    pub fn exists(&self, kit_path: &str) -> bool {
        self.song_dir().join(kit_path).is_file()
    }

    fn use_found(
        &mut self,
        found: Found,
        original: &str,
        name: &str,
        user: User,
    ) -> Result<SampleUse> {
        Ok(match found {
            Found::Exact(path) => {
                let copy = self.copier.copy(&path)?;
                SampleUse {
                    path: self.kit_path(&copy),
                    stand_in: None,
                }
            }
            Found::Substitute { path, kind } => {
                let copy = self.copier.copy(&path)?;
                let user = user(true);
                let entry = self
                    .substitutions
                    .entry(original.to_string())
                    .or_insert_with(|| (copy.clone(), kind, Vec::new()));
                if !entry.2.contains(&user) {
                    entry.2.push(user);
                }
                SampleUse {
                    path: self.kit_path(&copy),
                    stand_in: Some(kind),
                }
            }
            Found::Missing => {
                let user = user(false);
                let users = self.missing.entry(original.to_string()).or_default();
                if !users.contains(&user) {
                    users.push(user);
                }
                SampleUse {
                    path: self.kit_path(&self.dir.join(name)),
                    stand_in: None,
                }
            }
        })
    }
}

/// A zone's name in the Sampler: a stand-in says so, so the user knows which to swap.
pub fn zone_name(name: &str, stand_in: bool) -> String {
    if stand_in {
        format!("{name} (stand-in)")
    } else {
        name.to_string()
    }
}

/// A Tumeric Sampler with a kit.
pub fn sampler_state(kit: &Kit) -> PluginState {
    let mut state = PluginState::new();
    state.set(SAMPLER, "volume", 0.0);
    state.set(SAMPLER, "tune", 0.0);
    state.fields.insert("kit".into(), kit.to_json());
    state
}

/// What an instrument became.
pub struct Built<'a> {
    pub plugin: &'static str,
    /// The slot's name in the song, after the Live device (see [`super::fx::slot_label`]).
    pub label: String,
    pub state: PluginState,
    /// One line for the report.
    pub summary: String,
    pub notes: Vec<String>,
    pub dropped: Vec<(String, String)>,
    /// Devices that process the instrument's whole output before the track's effects (a
    /// drum rack's return chain every pad is routed into).
    pub post: &'a [Device],
    /// Effects the instrument has built in, as our own effects right after it.
    pub own_effects: Vec<super::fx::FxSlot>,
    /// Set when a third-party plugin plays the device itself: its bundle and state then stand
    /// in for `state`.
    pub third_party: Option<ThirdParty>,
}

/// A third-party CLAP plugin playing a device with the set's own patch.
pub struct ThirdParty {
    /// Where the bundle was found (a hint for the host, which also searches the CLAP paths).
    pub bundle: PathBuf,
    /// The plugin's own state, as its CLAP state extension loads it.
    pub state: Vec<u8>,
}

impl<'a> Built<'a> {
    pub fn new(plugin: &'static str, label: String, state: PluginState, summary: String) -> Self {
        Built {
            plugin,
            label,
            state,
            summary,
            notes: Vec::new(),
            dropped: Vec::new(),
            post: &[],
            own_effects: Vec::new(),
            third_party: None,
        }
    }

    /// A Sampler playing `kit`, its zones in key order.
    fn sampler(device: &Device, mut kit: Kit, summary: String, samples: &Samples) -> Self {
        kit.sort_by_key();
        let silent = kit
            .zones
            .iter()
            .filter(|zone| !samples.exists(&zone.file))
            .count();
        let summary = if silent > 0 {
            format!("{summary}; {silent} silent until their samples are found")
        } else {
            summary
        };
        Built::new(
            SAMPLER,
            super::fx::slot_label(device, None),
            sampler_state(&kit),
            summary,
        )
    }
}

/// Level of a stand-in next to the sound it replaces, in dB: pad levels were set for Live's
/// own sounds, and the stand-ins are peak-normalised short one-shots. Set against the user's
/// renders of the Warehouse Stutter Kit (three songs): their kicks carry far more low end
/// than the stand-ins, the rest of the kit a little more.
pub fn stand_in_gain_db(kind: SampleKind) -> f64 {
    STAND_IN_GAIN_DB
        + if kind == SampleKind::Kick {
            STAND_IN_KICK_DB
        } else {
            0.0
        }
}

const STAND_IN_GAIN_DB: f64 = 3.0;
const STAND_IN_KICK_DB: f64 = 6.0;

/// A zone to build from a Simpler or Sampler sample part.
struct ZoneSpec {
    key_lo: u8,
    key_hi: u8,
    /// The key that plays the sample at its recorded pitch.
    root: u8,
    gain_db: f64,
    pan: f64,
    choke: u32,
    /// The kit's character, for stand-ins of missing sounds.
    character: Option<Character>,
}

/// A drum rack: each pad's Simpler(s) on the pad's key.
pub fn drum_kit<'a>(rack: &'a Device, owner: &str, samples: &mut Samples) -> Result<Built<'a>> {
    let mut zones = Vec::new();
    let mut notes = Vec::new();
    let mut dropped = Vec::new();
    let mut routed: Vec<Option<usize>> = Vec::new();
    let character = Some(Character::of_kit(&format!(
        "{} {} {owner}",
        rack.label(),
        rack.preset
    )));
    for chain in &rack.chains {
        let Some(pad) = chain.pad else { continue };
        if !chain.on.on() {
            notes.push(format!("pad \"{}\" is switched off", chain.name));
            continue;
        }
        let key = note_name(pad.note);
        let level = chain.volume.fader_gain();
        let mut found_instrument = false;
        for (device, gain) in pad_instruments(chain) {
            found_instrument = true;
            let spec = ZoneSpec {
                key_lo: pad.note,
                key_hi: pad.note,
                root: pad.note,
                gain_db: db(level * gain),
                pan: chain.pan.value,
                choke: pad.choke,
                character,
            };
            let place = format!(" on {key}");
            for part in &device.sample_parts {
                let sent_key = pad.sending_note as f64;
                zones.extend(part_zone(
                    device, part, &spec, sent_key, owner, &place, samples, &mut notes,
                )?);
            }
        }
        if !found_instrument && chain.devices.iter().any(is_instrument) {
            let pad = format!("{owner}, pad {key} \"{}\"", chain.name);
            dropped.push((pad, "its instrument has no sampler counterpart".into()));
        }
        for device in chain
            .devices
            .iter()
            .filter(|d| !is_instrument(d) && d.on.on())
        {
            dropped.push((
                format!("{} on pad {key}", super::fx::describe(device)),
                "per-pad effects are not imported".into(),
            ));
        }
        routed.push(chain.output_return);
        for (index, send) in &chain.sends {
            let target = rack.return_chains.get(*index);
            let audible = target.is_some_and(|c| chain_gain(rack, c) > 1e-3 && has_active(c));
            if send.value > crate::als::MIN_GAIN * 1.01 && audible {
                notes.push(format!(
                    "pad {key} sends to the rack's return chain \"{}\" (left out)",
                    target.map(|c| c.name.as_str()).unwrap_or_default()
                ));
            }
        }
    }
    let mut post: &[Device] = &[];
    routed.sort();
    routed.dedup();
    if let [Some(index)] = routed.as_slice() {
        if let Some(chain) = rack.return_chains.get(*index).filter(|c| has_active(c)) {
            notes.push(format!(
                "every pad plays through the rack's return chain \"{}\", imported as track effects",
                chain.name
            ));
            post = &chain.devices;
        }
    } else if routed.iter().any(Option::is_some) {
        notes.push("pads routed into different return chains: those chains are left out".into());
    }
    let summary = format!(
        "Tumeric Sampler kit from the drum rack \"{}\" ({} zones)",
        rack.label(),
        zones.len()
    );
    Ok(Built {
        notes,
        dropped,
        post,
        ..Built::sampler(rack, Kit { zones }, summary, samples)
    })
}

fn has_active(chain: &Chain) -> bool {
    chain.devices.iter().any(|d| d.on.on())
}

/// The Simplers a pad plays, with their layer gains (a pad can hold a rack of layers).
fn pad_instruments(chain: &Chain) -> Vec<(&Device, f64)> {
    let mut out = Vec::new();
    for device in chain.devices.iter().filter(|d| d.on.on()) {
        match device.class.as_str() {
            "OriginalSimpler" | "MultiSampler" => out.push((device, 1.0)),
            "InstrumentGroupDevice" => {
                for layer in &device.chains {
                    let gain = chain_gain(device, layer);
                    if gain > 1e-6 {
                        for (inner, inner_gain) in pad_instruments(layer) {
                            out.push((inner, gain * inner_gain));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A Simpler or Sampler on its own track: its zones keep their key ranges.
pub fn simpler_kit<'a>(
    device: &'a Device,
    owner: &str,
    samples: &mut Samples,
) -> Result<Built<'a>> {
    let mut notes = Vec::new();
    let mut zones = Vec::new();
    for part in &device.sample_parts {
        let spec = ZoneSpec {
            key_lo: part.key_range.0,
            key_hi: part.key_range.1,
            root: part.root_key,
            gain_db: 0.0,
            pan: 0.0,
            choke: 0,
            character: None,
        };
        zones.extend(part_zone(
            device,
            part,
            &spec,
            part.root_key as f64,
            owner,
            "",
            samples,
            &mut notes,
        )?);
    }
    let summary = format!("Tumeric Sampler from {}", super::fx::describe(device));
    Ok(Built {
        notes,
        ..Built::sampler(device, Kit { zones }, summary, samples)
    })
}

/// One sample part of a Simpler or Sampler as a zone, named as the part (or the device).
/// `sent_key` is the key the device receives when the zone's root key is played (a drum pad
/// sends a fixed note). `owner` and `place` ("on C2") say where it is, for the report.
#[allow(clippy::too_many_arguments)]
fn part_zone(
    device: &Device,
    part: &SamplePart,
    spec: &ZoneSpec,
    sent_key: f64,
    owner: &str,
    place: &str,
    samples: &mut Samples,
    notes: &mut Vec<String>,
) -> Result<Option<Zone>> {
    if part.file.file_name().is_empty() {
        return Ok(None);
    }
    let base = if part.name.is_empty() {
        device.label()
    } else {
        part.name.clone()
    };
    let user_of = |stand_in: bool| format!("{owner}: \"{}\"{place}", zone_name(&base, stand_in));
    let sample = samples.file_in_kit(&part.file, &user_of, spec.character)?;
    let stand_in = sample.stand_in.is_some();
    let user = user_of(stand_in);
    let mut zone = Zone::new(zone_name(&base, stand_in), sample.path, spec.key_lo);
    zone.key_hi = spec.key_hi;
    zone.root = spec.root;
    zone.vel_lo = part.velocity_range.0.max(1);
    zone.vel_hi = part.velocity_range.1;
    zone.choke = spec.choke;
    zone.tune = device.f("Pitch/TransposeKey", 0.0)
        + device.f("Pitch/TransposeFine", 0.0) / 100.0
        + part.detune_cents / 100.0
        + (sent_key - part.root_key as f64);
    zone.gain_db = device.f("VolumeAndPan/Volume", 0.0) + db(part.volume) + spec.gain_db;
    zone.pan = device.f("VolumeAndPan/Panorama", 0.0) + part.pan + spec.pan;
    zone.velocity = device.f("VolumeAndPan/VolumeVelScale", 1.0);
    match device.f("Globals/PlaybackMode", 0.0).round() as i32 {
        0 => {
            zone.mode = Mode::Gate;
            zone.attack = device.f("VolumeAndPan/Envelope/AttackTime", 0.1) / 1000.0;
            zone.decay = device.f("VolumeAndPan/Envelope/DecayTime", 0.0) / 1000.0;
            zone.sustain = device.f("VolumeAndPan/Envelope/SustainLevel", 1.0);
            zone.release = device.f("VolumeAndPan/Envelope/ReleaseTime", 50.0) / 1000.0;
        }
        mode => {
            if mode == 2 {
                notes.push(format!("{user}: slicing mode played as one-shot"));
            }
            let gate = device.f("VolumeAndPan/OneShotEnvelope/SustainMode", 0.0) >= 0.5;
            zone.mode = if gate { Mode::Gate } else { Mode::OneShot };
            zone.attack = device.f("VolumeAndPan/OneShotEnvelope/FadeInTime", 0.0) / 1000.0;
            zone.release =
                (device.f("VolumeAndPan/OneShotEnvelope/FadeOutTime", 0.1) / 1000.0).max(0.001);
        }
    }
    if device.flag("Player/Reverse") {
        notes.push(format!("{user}: reverse playback left out"));
    }
    if device.flag("Filter/IsOn") && device.f("Filter/SimplerFilter/Freq", 22_000.0) < 15_000.0 {
        notes.push(format!("{user}: Simpler's filter left out"));
    }
    if let Some(kind) = sample.stand_in {
        zone.start = 0.0;
        zone.end = None;
        zone.gain_db += stand_in_gain_db(kind);
    } else if part.sample_rate > 0.0 {
        let (first, last) = (part.start_frame, part.end_frame.max(part.start_frame));
        let span = last - first;
        let start = first + span * device.f("Player/LoopModulators/SampleStart", 0.0);
        let length = span * device.f("Player/LoopModulators/SampleLength", 1.0);
        let end = (start + length).min(last);
        zone.start = start / part.sample_rate;
        let whole = part.frames > 0.0 && end >= part.frames - 2.0;
        zone.end = (!whole).then_some(end / part.sample_rate);
        if device.flag("Player/LoopModulators/LoopOn") {
            let loop_length = (end - start) * device.f("Player/LoopModulators/LoopLength", 1.0);
            zone.looping = Some(LoopRange {
                start: (end - loop_length) / part.sample_rate,
                end: end / part.sample_rate,
            });
        } else if let Some((loop_start, loop_end)) = part.sustain_loop {
            zone.looping = Some(LoopRange {
                start: loop_start / part.sample_rate,
                end: loop_end / part.sample_rate,
            });
        }
    }
    Ok(Some(zone.sanitized()))
}

/// Poise's pads: each layer a zone on the pad's key.
pub fn poise_kit<'a>(device: &'a Device, owner: &str, samples: &mut Samples) -> Result<Built<'a>> {
    let plugin = device.plugin.as_ref().expect("a plug-in device");
    let mut zones = Vec::new();
    let mut notes = Vec::new();
    for pad in plugin.poise_pads() {
        for layer in &pad.layers {
            let stem = file_stem(file_name(&layer.file));
            let place = format!("Poise pad \"{}\" on {}", pad.name, note_name(pad.key_lo));
            let user_of =
                |stand_in: bool| format!("{owner}: \"{}\" ({place})", zone_name(stem, stand_in));
            let sample = samples.path(&layer.file, &user_of)?;
            let stand_in = sample.stand_in.is_some();
            let user = user_of(stand_in);
            let mut zone = Zone::new(zone_name(stem, stand_in), sample.path, pad.key_lo);
            zone.key_hi = pad.key_hi;
            zone.root = pad.root;
            zone.tune = pad.pitch + layer.pitch;
            zone.gain_db = db(pad.volume * layer.volume);
            zone.pan = (pad.balance - 0.5) * 2.0 + (layer.balance - 0.5) * 2.0;
            zone.velocity = pad.velocity_to_amp;
            zone.choke = pad.choke;
            zone.mode = if pad.one_shot {
                Mode::OneShot
            } else {
                Mode::Gate
            };
            if let Some([attack, decay, sustain, release]) = layer.envelope {
                zone.attack = attack;
                zone.decay = decay;
                zone.sustain = sustain;
                zone.release = release.max(0.001);
            }
            if layer.start_frame > 0.0 {
                notes.push(format!("{user}: start offset left out"));
            }
            if layer.sample_offset.abs() > 1e-6 {
                notes.push(format!(
                    "{user}: Poise's layer setting SampleOffset = {:.3} (meaning unknown) left out",
                    layer.sample_offset
                ));
            }
            zones.push(zone.sanitized());
        }
    }
    let summary = format!(
        "Tumeric Sampler kit from Poise ({})",
        crate::report::counted(zones.len(), "zone")
    );
    Ok(Built {
        notes,
        ..Built::sampler(device, Kit { zones }, summary, samples)
    })
}

/// A synth as a Tumeric FM recipe: by preset names, else the fallback recipe.
pub fn fm_recipe<'a>(names: &[String], what: &str, recipes: &Recipes) -> Built<'a> {
    let mut notes = Vec::new();
    let (state, summary, named) = match recipes.find(names) {
        Some((recipe, named)) => {
            for problem in &recipe.problems {
                notes.push(format!("recipe \"{}\": {problem}", recipe.stem));
            }
            let summary = if named {
                format!("Tumeric FM recipe \"{}\" for {what}", recipe.name)
            } else {
                format!(
                    "Tumeric FM \"{}\" recipe for {what} (no named recipe)",
                    recipe.name
                )
            };
            (recipe.state.clone(), summary, named)
        }
        None => (
            PluginState::new(),
            format!("Tumeric FM init patch for {what} (no recipes available)"),
            false,
        ),
    };
    if !named {
        notes.push(format!(
            "looked for a recipe named {}",
            names
                .iter()
                .map(|n| format!("\"{}\"", recipes::slug(n)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Built {
        notes,
        ..Built::new(crate::contract::FM, String::new(), state, summary)
    }
}

/// Dexed itself, through its CLAP plugin, with the patch the set saved: the cartridge, the
/// edited voice, the output filter and the engine settings all travel in its state. `None`
/// when the device's state is not Dexed's.
pub fn dexed<'a>(device: &'a Device, bundle: &Path) -> Option<Built<'a>> {
    let plugin = device.plugin.as_ref()?;
    let state = crate::third_party::juce_plugin_state(&plugin.state)?;
    let voice = plugin
        .dexed_voice_name()
        .map(|name| format!(" playing \"{name}\""))
        .unwrap_or_default();
    let summary = format!(
        "Dexed (its CLAP plugin, {}){voice}, with the set's own patch",
        bundle.display()
    );
    let label = super::fx::slot_label(device, None);
    Some(Built {
        third_party: Some(ThirdParty {
            bundle: bundle.to_path_buf(),
            state,
        }),
        ..Built::new(
            crate::third_party::DEXED_ID,
            label,
            PluginState::new(),
            summary,
        )
    })
}
