//! Tumeric Sampler's saved plugin state as a host sees it, so a host can show and adjust the
//! kit without the plugin. nih-plug writes the state as the JSON's byte length (u64,
//! little-endian) followed by the JSON; the kit is the JSON string in `fields["kit"]`
//! (`ableton-import.md`, "State format").
//!
//! Kits keep sample paths as written. A host keeps song folders movable by storing the paths
//! inside the song's folder relative to it ([`relative_paths`]) and making them absolute again
//! before the state reaches the plugin ([`resolve_paths`]). Kit files do the same against
//! their own folder (`kit_file.rs`).

use crate::{Kit, Zone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The sampler's CLAP id.
pub const PLUGIN_ID: &str = "tumeric-quest.sampler";

/// The folder beside a song where its samples live, searched by file name for samples that are
/// missing where the kit says.
pub const SAMPLES_DIR: &str = "samples";

/// Zones covering more keys than this play a pitched sample across a range; their keys keep
/// their note names in [`key_names`].
pub const NAMED_KEYS_MAX: u8 = 12;

/// The JSON nih-plug writes. Parameter values are kept as they are.
#[derive(Serialize, Deserialize)]
struct NihState {
    version: String,
    #[serde(default)]
    params: BTreeMap<String, Value>,
    #[serde(default)]
    fields: BTreeMap<String, String>,
}

fn read(state: &[u8]) -> Option<NihState> {
    let (length, json) = state.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*length) != json.len() as u64 {
        return None;
    }
    serde_json::from_slice(json).ok()
}

fn write(state: &NihState) -> Vec<u8> {
    let json = serde_json::to_vec(state).expect("a state always serialises");
    let mut bytes = (json.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&json);
    bytes
}

/// A sampler state holding `kit`, with every parameter at its default, as nih-plug writes it.
pub fn state_with_kit(kit: &Kit) -> Vec<u8> {
    write(&NihState {
        version: env!("CARGO_PKG_VERSION").into(),
        params: BTreeMap::new(),
        fields: BTreeMap::from([("kit".into(), kit.to_json())]),
    })
}

/// The kit in a sampler state, or `None` if `state` is not one.
pub fn kit_from_state(state: &[u8]) -> Option<Kit> {
    Kit::from_json(read(state)?.fields.get("kit")?).ok()
}

/// A name for each key that a drum pad or another zone of at most [`NAMED_KEYS_MAX`] keys
/// answers: the zone's name, or the names of every zone layered on that key joined with " / ".
/// The zones of a multisampled instrument keep their note names (see [`multisampled`]).
pub fn key_names(kit: &Kit) -> BTreeMap<u8, String> {
    let zones: Vec<&Zone> = kit
        .zones
        .iter()
        .filter(|z| z.key_hi >= z.key_lo && z.key_hi - z.key_lo < NAMED_KEYS_MAX)
        .collect();
    let pitched = multisampled(&zones);
    let mut layers: BTreeMap<u8, Vec<&str>> = BTreeMap::new();
    for (zone, _) in zones.iter().zip(pitched).filter(|(_, pitched)| !pitched) {
        for key in zone.key_lo..=zone.key_hi.min(127) {
            let names = layers.entry(key).or_default();
            let name = zone.display_name();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    layers
        .into_iter()
        .map(|(key, names)| (key, names.join(" / ")))
        .collect()
}

/// Which of `zones` belong to a multisampled instrument: a run of zones whose key ranges touch
/// or overlap, with at least two different ranges of several keys among them. Drum pads are
/// single keys, so a kit of pads is no such run, while an instrument sampled every few keys
/// is one even where some of its zones cover a single key.
fn multisampled(zones: &[&Zone]) -> Vec<bool> {
    let touch = |a: &Zone, b: &Zone| {
        a.key_lo <= b.key_hi.saturating_add(1) && b.key_lo <= a.key_hi.saturating_add(1)
    };
    let mut run = vec![usize::MAX; zones.len()];
    for first in 0..zones.len() {
        if run[first] != usize::MAX {
            continue;
        }
        run[first] = first;
        let mut stack = vec![first];
        while let Some(i) = stack.pop() {
            for j in 0..zones.len() {
                if run[j] == usize::MAX && touch(zones[i], zones[j]) {
                    run[j] = first;
                    stack.push(j);
                }
            }
        }
    }
    let mut ranges: BTreeMap<usize, Vec<(u8, u8)>> = BTreeMap::new();
    for (zone, &id) in zones.iter().zip(&run) {
        let range = (zone.key_lo, zone.key_hi);
        let seen = ranges.entry(id).or_default();
        if zone.key_hi > zone.key_lo && !seen.contains(&range) {
            seen.push(range);
        }
    }
    run.iter().map(|id| ranges[id].len() >= 2).collect()
}

/// `state` with its relative sample paths made absolute against `song_dir`, and missing files
/// replaced by `<song_dir>/samples/<file name>` where that exists (see [`resolve_file`]).
/// `None` when nothing changes or `state` is not a sampler state.
pub fn resolve_paths(state: &[u8], song_dir: &Path) -> Option<Vec<u8>> {
    map_files(state, |file| resolve_file(file, song_dir))
}

/// `state` with the sample paths inside `song_dir` made relative to it (see
/// [`relative_file`]). `None` when nothing changes or `state` is not a sampler state.
pub fn relative_paths(state: &[u8], song_dir: &Path) -> Option<Vec<u8>> {
    map_files(state, |file| relative_file(file, song_dir))
}

/// Where a zone's `file` is for a song in `song_dir`, if not where it says:
/// - a relative path is joined to `song_dir`;
/// - a file that does not exist there is looked for as `<song_dir>/samples/<file name>`.
pub fn resolve_file(file: &str, song_dir: &Path) -> Option<String> {
    if file.is_empty() {
        return None;
    }
    let path = Path::new(file);
    let joined = (!path.is_absolute()).then(|| song_dir.join(path));
    let wanted = joined.as_deref().unwrap_or(path);
    let found = if wanted.exists() {
        joined
    } else {
        path.file_name()
            .map(|name| song_dir.join(SAMPLES_DIR).join(name))
            .filter(|beside| beside.exists())
            .or(joined)
    };
    found.map(|path| path.to_string_lossy().into_owned())
}

/// `file` relative to `song_dir`, with `/` separators, if it is an absolute path inside it.
pub fn relative_file(file: &str, song_dir: &Path) -> Option<String> {
    let path = Path::new(file);
    if !path.is_absolute() || !song_dir.is_absolute() {
        return None;
    }
    let inside = normal(path)
        .strip_prefix(normal(song_dir))
        .ok()?
        .to_path_buf();
    let parts: Vec<String> = inside
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `path` without `.` components and with `..` applied, without touching the file system.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Applies `change` to every zone's file; re-encodes the state only if one changed.
fn map_files(state: &[u8], change: impl FnMut(&str) -> Option<String>) -> Option<Vec<u8>> {
    let mut nih = read(state)?;
    let mut kit = Kit::from_json(nih.fields.get("kit")?).ok()?;
    if !map_kit_files(&mut kit, change) {
        return None;
    }
    nih.fields.insert("kit".into(), kit.to_json());
    Some(write(&nih))
}

/// Replaces each zone's file with what `change` returns for it, if anything; whether one
/// changed.
pub(crate) fn map_kit_files(kit: &mut Kit, mut change: impl FnMut(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for zone in &mut kit.zones {
        if let Some(file) = change(&zone.file).filter(|file| *file != zone.file) {
            zone.file = file;
            changed = true;
        }
    }
    changed
}
