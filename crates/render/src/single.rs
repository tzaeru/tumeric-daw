//! Rendering one plugin in isolation: a held note on an instrument, or a test signal through
//! an effect. Both build a one-track song and drive it with live notes, so timing is exact.

use crate::SingleArgs;
use anyhow::{Context, Result, anyhow, bail};
use engine::EngineConfig;
use engine::offline::{OfflineSession, Rendered};
use host::{Bundle, PluginDescriptor, PluginInstance};
use song::{PluginSlot, SignalGate, SignalKind, SlotId, Song, Source, TestSignal, Track, TrackId};
use std::path::{Path, PathBuf};

const TRACK: TrackId = TrackId(1);
const SLOT: SlotId = SlotId(1);

/// Plays `note` (key and velocity) for `seconds` on an instrument.
pub fn note(
    bundle: &Path,
    plugin_id: Option<&str>,
    note: (u8, f32),
    seconds: f64,
    args: &SingleArgs,
) -> Result<Rendered> {
    let id = choose(
        bundle,
        plugin_id,
        "instrument",
        PluginDescriptor::claims_instrument,
    )?;
    let track = Track::new(TRACK, "note", Source::Instrument(slot(bundle, &id)));
    play(track, note, seconds, args)
}

/// Feeds `input` through an effect for `seconds`.
pub fn effect(
    bundle: &Path,
    plugin_id: Option<&str>,
    input: TestSignal,
    seconds: f64,
    args: &SingleArgs,
) -> Result<Rendered> {
    let id = choose(bundle, plugin_id, "effect", PluginDescriptor::claims_effect)?;
    let mut track = Track::new(TRACK, "effect", Source::TestSignal(input));
    track.effects.push(slot(bundle, &id));
    // The input is gated by a held note so it starts and stops on exact samples.
    play(track, (60, 1.0), seconds, args)
}

/// Parses `--input`: `sine[:HZ]`, `sweep[:FROM:TO]`, `noise`, `impulse[:PER_SECOND]`, or an
/// audio file (WAV, FLAC, MP3, Ogg Vorbis or AIFF).
pub fn parse_input(spec: &str, amplitude: f32, seconds: f64) -> Result<TestSignal> {
    let mut parts = spec.split(':');
    let name = parts.next().unwrap_or_default();
    let numbers: Vec<f32> = parts
        .map(|p| {
            p.parse::<f32>()
                .with_context(|| format!("{p:?} in --input {spec:?} is not a number"))
        })
        .collect::<Result<_>>()?;
    let number = |i: usize, default: f32| numbers.get(i).copied().unwrap_or(default);
    let kind = match name {
        "sine" => SignalKind::Sine {
            hz: number(0, 440.0),
        },
        "sweep" => SignalKind::Sweep {
            start_hz: number(0, 20.0),
            end_hz: number(1, 20_000.0),
            seconds: seconds as f32,
        },
        "noise" => SignalKind::Noise,
        "impulse" | "impulses" => SignalKind::Impulses { hz: number(0, 2.0) },
        _ if Path::new(spec).is_file() => SignalKind::Wav {
            path: PathBuf::from(spec),
        },
        _ => bail!("--input {spec:?} is not sine, sweep, noise, impulse or an existing audio file"),
    };
    Ok(TestSignal {
        kind,
        amplitude,
        gate: SignalGate::Notes,
    })
}

/// The plugin to use: the one asked for, the bundle's only plugin, or its only plugin of `role`.
fn choose(
    bundle: &Path,
    plugin_id: Option<&str>,
    role: &str,
    fits: fn(&PluginDescriptor) -> bool,
) -> Result<String> {
    let loaded = Bundle::load(bundle)?;
    if let Some(id) = plugin_id {
        loaded
            .descriptor(id)
            .ok_or_else(|| anyhow!("{} has no plugin {id:?}", bundle.display()))?;
        return Ok(id.to_string());
    }
    let all = loaded.descriptors();
    if let [only] = all {
        return Ok(only.id.clone());
    }
    let fitting: Vec<&PluginDescriptor> = all.iter().filter(|d| fits(d)).collect();
    match fitting.as_slice() {
        [only] => Ok(only.id.clone()),
        _ => Err(anyhow!(
            "{} has {} plugins ({}); pick the {role} with --plugin-id",
            bundle.display(),
            all.len(),
            all.iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn slot(bundle: &Path, plugin_id: &str) -> PluginSlot {
    PluginSlot {
        bundle: Some(bundle.to_path_buf()),
        ..PluginSlot::new(SLOT, plugin_id)
    }
}

/// Renders `track` alone with the `--set` settings applied: `key` held at `velocity` for
/// `seconds`, then the tail.
fn play(
    track: Track,
    (key, velocity): (u8, f32),
    seconds: f64,
    args: &SingleArgs,
) -> Result<Rendered> {
    let mut session = start(track, &args.settings, args.sample_rate)?;
    session.handle().note_on(TRACK, key, velocity)?;
    session.render(frames(seconds, args.sample_rate));
    session.handle().note_off(TRACK, key)?;
    session.render_tail(&args.tail.options());
    Ok(session.finish())
}

fn start(track: Track, settings: &[String], sample_rate: u32) -> Result<OfflineSession> {
    let mut song = Song::new("mm-render");
    song.tracks.push(track);
    let mut session = OfflineSession::new(EngineConfig::new(sample_rate as f64));
    let report = session.handle().sync(&song)?;
    if let Some(error) = report.errors.first() {
        bail!("{}", error.message);
    }
    let plugin = session
        .handle()
        .plugin_mut(SLOT)
        .ok_or_else(|| anyhow!("the plugin did not load"))?;
    apply_settings(plugin, settings)?;
    Ok(session)
}

/// Applies `--set name=value` arguments; see `PluginInstance::parse_param_value`.
fn apply_settings(plugin: &mut PluginInstance, settings: &[String]) -> Result<()> {
    for setting in settings {
        let (name, value) = setting
            .split_once('=')
            .ok_or_else(|| anyhow!("--set {setting:?} should look like PARAM=VALUE"))?;
        let param = plugin
            .find_param(name)
            .ok_or_else(|| {
                let names: Vec<&str> = plugin.params().iter().map(|p| p.name.as_str()).collect();
                anyhow!(
                    "no parameter {name:?}; parameters are: {}",
                    names.join(", ")
                )
            })?
            .clone();
        let plain = plugin.parse_param_value(param.id, value)?;
        plugin.set_param(param.id, plain)?;
        let shown = plugin
            .value_to_text(param.id, plain)
            .unwrap_or_else(|| plain.to_string());
        eprintln!("set {} ({}) = {plain} ({shown})", param.name, param.id);
    }
    Ok(())
}

fn frames(seconds: f64, sample_rate: u32) -> usize {
    (seconds.max(0.0) * sample_rate as f64).round() as usize
}
