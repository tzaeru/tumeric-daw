//! A parsed Live set as a Music Maker song.

pub mod automation;
pub mod clips;
pub mod flatten;
pub mod fx;
pub mod instrument;
pub mod units;

use crate::als::{self, Device, LiveSet, MIN_GAIN, Param, TrackKind};
use crate::contract;
use crate::recipes::Recipes;
use crate::report::{Report, TrackReport, counted};
use crate::third_party::Plugins;
use anyhow::Result;
use clips::{ClipStats, PatternBank, Placed};
use flatten::{Item, Source, flatten};
use fx::{Binding, ValueMap};
use instrument::{Built, Samples};
use song::{
    AutomationLane, Clip, LoopRegion, ParamTarget, Pattern, PluginSlot, SlotId, Song, TempoChange,
    TrackId,
};
use units::{TICKS_PER_BEAT, db, ticks, trim};

/// The converted song and what the conversion found.
pub struct Converted {
    pub song: Song,
    pub report: Report,
    /// Which Live track each song track came from: `(Live's track name, song track id)`.
    pub sources: Vec<(String, TrackId)>,
}

struct TrackOut {
    /// Live's name for the track.
    live_name: String,
    track: song::Track,
    placed: Vec<Placed>,
    lanes: Vec<AutomationLane>,
    report: TrackReport,
}

/// Converts a set, handing devices to the given third-party plugins where it can.
pub fn convert_with(
    set: &LiveSet,
    recipes: &Recipes,
    samples: &mut Samples,
    plugins: &Plugins,
) -> Result<Converted> {
    let name = set
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported".into());
    let mut report = Report {
        set_name: name.clone(),
        source: set.path.clone(),
        creator: set.creator.clone(),
        ..Report::default()
    };
    let (bpm, tempo_changes, ramped) = automation::tempo_map(&set.tempo_events);
    let mut song = Song::new(name);
    song.bpm = bpm.clamp(1.0, 999.0);
    song.tempo_changes = tempo_changes
        .iter()
        .take(song::limits::MAX_TEMPO_CHANGES)
        .map(|&c| TempoChange {
            bpm: c.bpm.clamp(1.0, 999.0),
            ..c
        })
        .collect();
    song.ticks_per_beat = TICKS_PER_BEAT;
    song.beats_per_bar = set.time_signature.0.clamp(1, 64);
    if ramped {
        report
            .notes
            .push("tempo ramps are approximated by a tempo step every beat".into());
    }
    if set.time_signature.1 != 4 {
        report.notes.push(format!(
            "the set is in {}/{}; the song counts {} beats per bar",
            set.time_signature.0, set.time_signature.1, set.time_signature.0
        ));
    }

    let main = &set.main;
    let main_db = db(mixer_value(main, &main.mixer.volume));
    for device in &main.devices {
        if device.on.on() {
            report.notes.push(format!(
                "the main track's {} is not imported (main effects are not carried to the master bus)",
                fx::describe(device)
            ));
        }
    }

    let mut next_slot = 1u32;
    let mut outs: Vec<TrackOut> = Vec::new();
    for track in &set.tracks {
        // Live's generated "3-" prefix goes, unless two tracks would share a name.
        let display = track.display_name();
        let shared = set
            .tracks
            .iter()
            .filter(|t| matches!(t.kind, TrackKind::Midi | TrackKind::Audio))
            .filter(|t| t.display_name() == display)
            .count()
            > 1;
        let display = if shared { track.name.clone() } else { display };
        match track.kind {
            TrackKind::Return => {
                report_return(set, track, &mut report);
                continue;
            }
            TrackKind::Group | TrackKind::Main => {
                report
                    .skipped_tracks
                    .push((track.name.clone(), "group tracks are not imported".into()));
                continue;
            }
            TrackKind::Midi | TrackKind::Audio => {}
        }
        if !track.has_clips() && track.devices.is_empty() {
            report
                .skipped_tracks
                .push((track.name.clone(), "empty: no clips and no devices".into()));
            continue;
        }
        let id = TrackId(outs.len() as u32 + 1);
        let out = build_track(
            track,
            &display,
            id,
            main_db,
            song.bpm,
            recipes,
            plugins,
            samples,
            &mut next_slot,
        )?;
        outs.push(out);
    }

    // The song ends with its last clip, the loop or the last automation point.
    let transport = set.transport;
    let loop_region = (transport.loop_length > 0.0).then(|| LoopRegion {
        start: ticks(transport.loop_start),
        end: ticks(transport.loop_start + transport.loop_length),
    });
    let mut end: song::Tick = loop_region.map_or(0, |r| r.end);
    for out in &outs {
        for placed in &out.placed {
            let length = out.track.pattern(placed.pattern).map_or(0, |p| p.length);
            end = end.max(placed.start + length * placed.repeats as u64);
        }
        for lane in &out.lanes {
            end = end.max(lane.points.last().map_or(0, |p| p.tick + 1));
        }
    }
    let mut sources = Vec::new();
    for out in outs {
        let TrackOut {
            live_name,
            mut track,
            placed,
            lanes,
            report: track_report,
        } = out;
        for placed in placed {
            song.arrangement.push(Clip {
                track: track.id,
                pattern: placed.pattern,
                start: placed.start,
                repeats: placed.repeats,
            });
        }
        if !lanes.is_empty() {
            let id = track.new_pattern_id();
            let mut pattern = Pattern::new(id, "Automation", end.max(1));
            pattern.automation = lanes;
            track.patterns.push(pattern);
            song.arrangement.push(Clip {
                track: track.id,
                pattern: id,
                start: 0,
                repeats: 1,
            });
        }
        sources.push((live_name, track.id));
        report.tracks.push(track_report);
        song.tracks.push(track);
    }
    song.loop_region = loop_region.filter(|r| r.end > r.start);

    report.summary.push(tempo_summary(bpm, &tempo_changes));
    report.summary.push(format!(
        "Time signature {}/{}",
        set.time_signature.0, set.time_signature.1
    ));
    if let Some(region) = song.loop_region {
        report.summary.push(format!(
            "Loop region: beats {} to {} (Live's transport loop{})",
            trim(region.start as f64 / TICKS_PER_BEAT as f64, 3),
            trim(region.end as f64 / TICKS_PER_BEAT as f64, 3),
            if transport.loop_on {
                ""
            } else {
                ", switched off in Live"
            }
        ));
    }
    report.summary.push(format!(
        "{} tracks imported, {} not imported",
        song.tracks.len(),
        report.skipped_tracks.len()
    ));
    report.substitutions = samples
        .substitutions
        .iter()
        .map(|(original, (path, kind, users))| {
            (
                original.clone(),
                path.clone(),
                kind.name().to_string(),
                users.clone(),
            )
        })
        .collect();
    report.missing = samples
        .missing
        .iter()
        .map(|(original, users)| (original.clone(), users.clone()))
        .collect();
    Ok(Converted {
        song,
        report,
        sources,
    })
}

fn tempo_summary(bpm: f64, changes: &[TempoChange]) -> String {
    let mut text = format!("Tempo {} BPM", trim(bpm, 3));
    for change in changes.iter().take(4) {
        let beat = change.tick as f64 / TICKS_PER_BEAT as f64;
        text.push_str(&format!(
            ", {} BPM from beat {}",
            trim(change.bpm, 3),
            trim(beat, 3)
        ));
    }
    if changes.len() > 4 {
        text.push_str(&format!(" and {} more changes", changes.len() - 4));
    }
    text
}

/// A mixer parameter's value at the song start: its envelope's, else the knob's.
fn mixer_value(track: &als::Track, param: &Param) -> f64 {
    track
        .envelope(param.automation_id)
        .and_then(|e| e.initial())
        .unwrap_or(param.value)
}

fn report_return(set: &LiveSet, ret: &als::Track, report: &mut Report) {
    let index = set
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Return)
        .position(|t| std::ptr::eq(t, ret))
        .unwrap_or(0);
    let feeding: Vec<String> = set
        .tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Midi | TrackKind::Audio))
        .filter(|t| {
            t.mixer.sends.get(index).is_some_and(|send| {
                send.value > MIN_GAIN * 1.01
                    || t.envelope(send.automation_id)
                        .is_some_and(|e| e.constant().is_none())
            })
        })
        .map(|t| t.name.clone())
        .collect();
    let why = if feeding.is_empty() {
        "a return track with no signal: every send to it is at -inf".to_string()
    } else {
        report.notes.push(format!(
            "sends to the return track {} are left out (a bus with sends in Music Maker does the same): {}",
            ret.name,
            feeding.join(", ")
        ));
        "return tracks are not imported".to_string()
    };
    report.skipped_tracks.push((ret.name.clone(), why));
}

/// Whether the track automates `param` to more than one value. An envelope that never moves
/// only says where the parameter stands: a device its switch holds off stays left out.
fn moves(track: &als::Track, param: &Param) -> bool {
    track
        .envelope(param.automation_id)
        .is_some_and(|envelope| !envelope.events.is_empty() && envelope.constant().is_none())
}

/// Copies of `devices` with every automated parameter set to its envelope's start value:
/// the envelope is what plays, the knob's stored value is only its last position.
fn with_envelope_starts(devices: &[Device], track: &als::Track) -> Vec<Device> {
    fn apply(device: &mut Device, track: &als::Track) {
        let start = |param: &mut Param| {
            if let Some(value) = track
                .envelope(param.automation_id)
                .and_then(|e| e.initial())
            {
                param.value = value;
            }
        };
        start(&mut device.on);
        for param in device.params.values_mut() {
            start(param);
        }
        for chain in device
            .chains
            .iter_mut()
            .chain(device.return_chains.iter_mut())
        {
            for inner in &mut chain.devices {
                apply(inner, track);
            }
        }
    }
    let mut devices = devices.to_vec();
    for device in &mut devices {
        apply(device, track);
    }
    devices
}

#[allow(clippy::too_many_arguments)]
fn build_track(
    track: &als::Track,
    display: &str,
    id: TrackId,
    main_db: f64,
    bpm: f64,
    recipes: &Recipes,
    plugins: &Plugins,
    samples: &mut Samples,
    next_slot: &mut u32,
) -> Result<TrackOut> {
    let mut report = TrackReport::new(display);
    let devices = with_envelope_starts(&track.devices, track);
    let automated = |param: &Param| moves(track, param);
    let flat = flatten(&devices, &automated);
    let mut bank = PatternBank::new(&[display, &track.name]);
    let mut placed = Vec::new();
    let mut stats = ClipStats::default();

    // Instrument.
    let built: Option<Built> = if track.kind == TrackKind::Audio {
        let kit = clips::place_audio(track, &mut bank, samples, display)?;
        placed.extend(kit.placed);
        stats = kit.stats;
        report.approximations.extend(kit.notes);
        if let Some(Source::Device { device, .. } | Source::Layers { rack: device, .. }) =
            &flat.instrument
        {
            report.left_out.push((
                fx::describe(device),
                "an instrument on an audio track".into(),
            ));
        }
        (!kit.zones.is_empty()).then(|| {
            let zones = counted(kit.zones.len(), "zone");
            let summary = format!("Tumeric Sampler playing the audio clips ({zones})");
            let mut zones = crate::kit::Kit { zones: kit.zones };
            zones.sort_by_key();
            Built::new(
                contract::SAMPLER,
                "Audio clips".into(),
                instrument::sampler_state(&zones),
                summary,
            )
        })
    } else {
        for clip in &track.midi_clips {
            placed.extend(clips::place_midi(clip, &mut bank, &mut stats));
        }
        match &flat.instrument {
            None => None,
            Some(Source::Device { device, racks }) => Some(instrument_from(
                device, racks, track, display, recipes, plugins, samples,
            )?),
            Some(Source::Layers { rack, racks }) => {
                let mut names = racks.clone();
                names.push(rack.label());
                names.push(display.to_string());
                let what = format!("the layered {}", fx::describe(rack));
                let mut built = instrument::fm_recipe(&names, &what, recipes);
                built.label = fx::slot_label(rack, None);
                built.notes.push(format!(
                    "{what} plays several layers; one FM sound stands in"
                ));
                Some(built)
            }
        }
    };
    let mut song_track = song::Track::new(id, display, song::Source::None);
    let mut post: &[Device] = &[];
    let mut own_effects = Vec::new();
    match built {
        Some(built) => {
            report.became.push(format!("Instrument: {}", built.summary));
            report.approximations.extend(built.notes);
            report.left_out.extend(built.dropped);
            post = built.post;
            let mut slot = PluginSlot::new(take_slot_id(next_slot), built.plugin);
            slot.label = (!built.label.is_empty()).then(|| fx::clean_label(&built.label));
            match built.third_party {
                Some(third_party) => {
                    slot.bundle = Some(third_party.bundle);
                    slot.state = Some(third_party.state);
                }
                None => slot.state = Some(built.state.to_bytes()),
            }
            song_track.source = song::Source::Instrument(slot);
            own_effects = built.own_effects;
        }
        None if track.has_clips() => {
            report
                .notes
                .push("no instrument was recognised: the track is silent".into());
        }
        None => {}
    }

    // Effects: the instrument's own, a drum rack's shared return chain, then the track's chain.
    let post_flat = flatten(post, &automated);
    for part in [&post_flat, &flat] {
        report.left_out.extend(part.dropped.iter().cloned());
        report.approximations.extend(part.notes.iter().cloned());
    }
    let mut slots = own_effects;
    let mut folded_db = 0.0;
    for item in post_flat.effects.iter().chain(&flat.effects) {
        let (kept, gain_db) = effect_slots(item, track, bpm, &mut report);
        slots.extend(kept);
        folded_db += gain_db;
    }
    let mut bindings = Vec::new();
    let mut chain_labels = Vec::new();
    for slot in slots {
        let id = take_slot_id(next_slot);
        chain_labels.push(format!("{} ({})", plugin_name(slot.plugin), slot.source));
        bindings.extend(
            slot.bindings
                .iter()
                .map(|binding| (id, slot.plugin, *binding)),
        );
        let mut song_slot = PluginSlot::new(id, slot.plugin);
        song_slot.label = Some(slot.label);
        song_slot.state = Some(slot.state.to_bytes());
        song_track.effects.push(song_slot);
    }
    if !chain_labels.is_empty() {
        report
            .became
            .push(format!("Effects: {}", chain_labels.join(" → ")));
    }

    set_mixer(
        track,
        &mut song_track,
        [main_db, db(flat.gain), folded_db],
        &mut report,
    );
    let lanes = automation_lanes(track, &bindings, &mut report);
    clips::merge_back_to_back(&mut placed, &bank.patterns);
    song_track.patterns = bank.patterns;
    report_clips(
        track,
        &stats,
        song_track.patterns.len(),
        placed.len(),
        &mut report,
    );
    Ok(TrackOut {
        live_name: track.name.clone(),
        track: song_track,
        placed,
        lanes,
        report,
    })
}

fn take_slot_id(next: &mut u32) -> SlotId {
    *next += 1;
    SlotId(*next - 1)
}

/// The slots one Live effect becomes, its on/off automation bound to their mix, and the gain
/// (dB) to fold into the track volume; what was approximated or left out goes to the report.
fn effect_slots(
    item: &Item,
    track: &als::Track,
    bpm: f64,
    report: &mut TrackReport,
) -> (Vec<fx::FxSlot>, f64) {
    let device = item.device;
    let (slots, notes, gain_db) = match fx::convert(device, bpm) {
        fx::Outcome::Mapped {
            slots,
            notes,
            gain_db,
        } => (slots, notes, gain_db),
        fx::Outcome::Dropped(why) => {
            report.left_out.push((fx::describe(device), why));
            return (Vec::new(), 0.0);
        }
    };
    let description = fx::describe(device);
    let mut kept = Vec::new();
    let on_automated = moves(track, &device.on);
    let mut switched = false;
    for mut slot in slots {
        slot.scale_wet(item.wet);
        let mix_automated = slot
            .bindings
            .iter()
            .any(|b| b.param == "mix" && track.envelope(Some(b.source)).is_some());
        let silent =
            slot.number("mix").is_some_and(|mix| mix < 0.005) && !on_automated && !mix_automated;
        if silent {
            report
                .left_out
                .push((description.clone(), "its dry/wet is at 0 %".into()));
            continue;
        }
        if on_automated && slot.has_param("mix") {
            let mix = slot.number("mix").unwrap_or(1.0);
            if let Some(source) = device.on.automation_id {
                slot.bindings.push(Binding {
                    source,
                    param: "mix",
                    map: ValueMap::Switch { on: mix },
                });
                switched = true;
            }
        }
        kept.push(slot);
    }
    // A device left out whole is not also approximated.
    if !kept.is_empty() {
        report
            .approximations
            .extend(notes.iter().map(|note| format!("{description}: {note}")));
    }
    if on_automated && !switched {
        let what = format!("on/off automation of {description}");
        report
            .left_out
            .push((what, "its counterpart has no mix".into()));
    }
    (kept, gain_db * item.wet)
}

/// The track's volume, pan and mute: the fader and pan at the song start, with the main
/// track's volume, the rack chains' levels and the effects' output levels (`[main, chains,
/// effects]` in dB) folded into the volume.
fn set_mixer(
    track: &als::Track,
    song_track: &mut song::Track,
    folded: [f64; 3],
    report: &mut TrackReport,
) {
    let mixer = &track.mixer;
    let volume = mixer_value(track, &mixer.volume);
    song_track.volume_db = folded
        .iter()
        .fold(db(volume), |sum, gain| sum + gain)
        .clamp(-144.0, 24.0) as f32;
    song_track.pan = mixer_value(track, &mixer.pan).clamp(-1.0, 1.0) as f32;
    song_track.mute = !mixer.speaker.on();
    let gains: Vec<String> = ["main", "rack levels", "device output levels"]
        .iter()
        .zip(folded)
        .filter(|(_, gain)| gain.abs() > 0.05)
        .map(|(name, gain)| format!("{name} {gain:+.1} dB"))
        .collect();
    let fader = if gains.is_empty() {
        String::new()
    } else {
        format!(" (fader {:+.1} dB; {})", db(volume), gains.join(", "))
    };
    report.became.push(format!(
        "Mixer: {:.1} dB{fader}, pan {:+.2}{}",
        song_track.volume_db,
        song_track.pan,
        if song_track.mute { ", muted" } else { "" }
    ));
}

/// Lanes for the track's automation envelopes that drive imported parameters; the rest is
/// reported.
fn automation_lanes(
    track: &als::Track,
    bindings: &[(SlotId, &'static str, Binding)],
    report: &mut TrackReport,
) -> Vec<AutomationLane> {
    let mixer = &track.mixer;
    let mut lanes = Vec::new();
    for envelope in &track.envelopes {
        let target = envelope.target;
        if Some(target) == mixer.speaker.automation_id {
            let manual_on = mixer.speaker.on();
            match envelope.constant() {
                Some(value) if (value >= 0.5) == manual_on => {}
                Some(value) => report.notes.push(format!(
                    "the track activator is {} but its automation keeps it {} throughout; \
                     imported as {}",
                    if manual_on { "on" } else { "off" },
                    if value >= 0.5 { "on" } else { "off" },
                    if manual_on { "playing" } else { "muted" }
                )),
                None => report.left_out.push((
                    "track on/off automation".into(),
                    format!(
                        "it changes over time; imported as {}",
                        if manual_on { "on" } else { "muted" }
                    ),
                )),
            }
            continue;
        }
        if Some(target) == mixer.volume.automation_id || Some(target) == mixer.pan.automation_id {
            if envelope.constant().is_none() {
                report.left_out.push((
                    track.describe_target(target),
                    "mixer automation that changes is not imported; its start value is used".into(),
                ));
            }
            continue;
        }
        let mut matched = false;
        for (slot, plugin, binding) in bindings.iter().filter(|(_, _, b)| b.source == target) {
            matched = true;
            let Some(convert) = automation::clap_converter(plugin, binding.param, binding.map)
            else {
                continue;
            };
            let points = automation::lane_points(envelope, convert);
            if points.is_empty() || automation::is_flat(&points) {
                continue;
            }
            let param_id = song::clap_param_id(binding.param);
            lanes.push(AutomationLane {
                target: ParamTarget {
                    slot: *slot,
                    param_id,
                },
                points,
            });
        }
        if !matched && envelope.constant().is_none() {
            report.left_out.push((
                format!("automation of {}", track.describe_target(target)),
                "its parameter was not imported".into(),
            ));
        }
    }
    if !lanes.is_empty() {
        let lanes = counted(lanes.len(), "lane");
        report
            .became
            .push(format!("Automation: {lanes} in the \"Automation\" pattern"));
    }
    lanes
}

/// What the track's clips became, and the clips left out.
fn report_clips(
    track: &als::Track,
    stats: &ClipStats,
    patterns: usize,
    placed: usize,
    report: &mut TrackReport,
) {
    if stats.clips > 0 {
        let kind = if track.kind == TrackKind::Audio {
            "audio"
        } else {
            "MIDI"
        };
        let repeated = match stats.repeated {
            0 => String::new(),
            n => format!(" ({} as repeats)", counted(n, "looping clip")),
        };
        report.became.push(format!(
            "Clips: {} → {} in {}{repeated}; {}",
            counted(stats.clips, &format!("{kind} clip")),
            counted(patterns, "pattern"),
            counted(placed, "arrangement clip"),
            counted(stats.song_notes, "note"),
        ));
    }
    if !track.has_clips() {
        report.notes.push(
            "no clips in the arrangement: the track keeps its sound and effects but plays nothing"
                .into(),
        );
    }
    if stats.disabled > 0 {
        report
            .notes
            .push(format!("{} deactivated clips left out", stats.disabled));
    }
    if stats.chance_notes > 0 {
        report.approximations.push(format!(
            "{} notes with a play chance below 100 % always play",
            stats.chance_notes
        ));
    }
    if track.session_clips > 0 {
        report.notes.push(format!(
            "{} not imported (only the arrangement plays)",
            counted(track.session_clips, "Session View clip")
        ));
    }
    if track.take_lane_clips > 0 {
        report.notes.push(format!(
            "{} clips on take lanes (alternate takes that do not play) not imported",
            track.take_lane_clips
        ));
    }
}

fn instrument_from<'a>(
    device: &'a Device,
    racks: &[String],
    track: &als::Track,
    display: &str,
    recipes: &Recipes,
    plugins: &Plugins,
    samples: &mut Samples,
) -> Result<Built<'a>> {
    match device.class.as_str() {
        "DrumGroupDevice" => instrument::drum_kit(device, display, samples),
        "OriginalSimpler" | "MultiSampler" => {
            // A preset whose sample is not on this machine plays its Tumeric FM recipe, when
            // one is named after it, rather than a stand-in of the wrong kind.
            let original_missing = !device.sample_parts.is_empty()
                && device.sample_parts.iter().all(|part| {
                    !matches!(
                        samples.finder.find(&part.file),
                        crate::samples::Found::Exact(_)
                    )
                });
            let named_recipe = recipes
                .find(&recipe_names(device, racks, track))
                .is_some_and(|(_, named)| named);
            if original_missing && named_recipe {
                let mut built = synth_recipe(device, racks, track, recipes);
                built
                    .notes
                    .push("its sample is not on this machine; the Tumeric FM recipe of the same name plays instead".into());
                return Ok(built);
            }
            instrument::simpler_kit(device, display, samples)
        }
        "PluginDevice" if device.plugin.as_ref().is_some_and(|p| p.name == "Poise") => {
            instrument::poise_kit(device, display, samples)
        }
        "PluginDevice" if device.plugin.as_ref().is_some_and(|p| p.name == "Dexed") => {
            let real = plugins
                .dexed
                .as_deref()
                .and_then(|bundle| instrument::dexed(device, bundle));
            match real {
                Some(built) => Ok(built),
                None => {
                    let mut built = synth_recipe(device, racks, track, recipes);
                    built.notes.push(match &plugins.dexed {
                        Some(_) => "Dexed's saved state is not readable; a Tumeric FM recipe stands in".into(),
                        None => format!(
                            "Dexed's CLAP plugin ({}) is not in the CLAP paths ({}); a Tumeric FM \
                             recipe stands in. Install it and import again to play the set's own patch",
                            crate::third_party::DEXED_BUNDLE,
                            CLAP_PATHS
                        ),
                    });
                    Ok(built)
                }
            }
        }
        _ => Ok(synth_recipe(device, racks, track, recipes)),
    }
}

/// The CLAP paths searched for third-party plugins, for the report.
const CLAP_PATHS: &str = if cfg!(windows) {
    r"%CLAP_PATH%, %COMMONPROGRAMFILES%\CLAP, %LOCALAPPDATA%\Programs\Common\CLAP"
} else if cfg!(target_os = "macos") {
    "$CLAP_PATH, ~/Library/Audio/Plug-Ins/CLAP, /Library/Audio/Plug-Ins/CLAP"
} else {
    "$CLAP_PATH, ~/.clap, /usr/local/lib/clap, /usr/lib/clap"
};

/// A synth (Live's or a plug-in) as a Tumeric FM recipe found by its preset names.
fn synth_recipe<'a>(
    device: &'a Device,
    racks: &[String],
    track: &als::Track,
    recipes: &Recipes,
) -> Built<'a> {
    let names = recipe_names(device, racks, track);
    let what = fx::describe(device);
    let mut built = instrument::fm_recipe(&names, &what, recipes);
    built.label = fx::slot_label(device, None);
    if let Some((kind, drive, mix, volume)) =
        device.plugin.as_ref().and_then(|p| p.helm_distortion())
    {
        let source = format!("{what}: its distortion");
        let label = fx::slot_label(device, Some("distortion"));
        built.own_effects.push(fx::helm_distortion(
            kind, drive, mix, volume, &source, label,
        ));
        built.notes.push(format!(
            "{what}: its distortion became a Drive after the synth"
        ));
    }
    built
}

/// The names a recipe for `device` may have, most specific first.
fn recipe_names(device: &Device, racks: &[String], track: &als::Track) -> Vec<String> {
    let mut names = racks.to_vec();
    names.push(device.user_name.clone());
    names.push(device.preset.clone());
    if let Some(plugin) = &device.plugin {
        names.extend(plugin.helm_patch_name());
        if let Some(voice) = plugin.dexed_voice_name() {
            // A recipe for the voice through Dexed's own filter, when it is closed.
            let filtered = plugin
                .dexed_filter()
                .is_some_and(|(cutoff, reso)| cutoff < 0.999 || reso > 0.001);
            if filtered {
                names.push(format!("{voice} Filtered"));
            }
            names.push(voice);
        }
        names.push(plugin.preset_name.clone());
        names.push(plugin.name.clone());
    }
    names.push(track.display_name());
    names.push(als::display_class(&device.class).to_string());
    names.retain(|n| !n.is_empty());
    names
}

fn plugin_name(plugin: &str) -> &'static str {
    match plugin {
        contract::FILTER => "Filter",
        contract::DELAY => "Delay",
        contract::REVERB => "Reverb",
        contract::CHORUS => "Chorus",
        contract::DRIVE => "Drive",
        contract::COMPRESSOR => "Compressor",
        contract::EQ => "EQ",
        contract::UTILITY => "Utility",
        contract::PITCH => "Pitch",
        contract::BIT_SFX => "Bit SFX",
        contract::SAMPLER => "Sampler",
        contract::FM => "Tumeric FM",
        _ => "plug-in",
    }
}
