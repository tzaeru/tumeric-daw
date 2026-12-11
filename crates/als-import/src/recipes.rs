//! Tumeric FM recipes: presets (in Tumeric FM's preset format, `recipes/*.ron`) that
//! approximate the synth patches these sets use, found by preset name, with a plain
//! `fallback` for the rest. The build script encodes them as plugin states.
//!
//! Each state carries the name "<recipe> (imported)" in Tumeric FM's preset bar, and on request
//! ([`offer_as_user_presets`]) the recipes a song uses become Tumeric FM user presets of that
//! name, so a click on the preset arrows can always come back to the imported sound.

use crate::contract;
use crate::plugin_state::{ParamValue, PluginState};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const COMPILED: &str = include_str!(concat!(env!("OUT_DIR"), "/recipes.json"));

pub const FALLBACK: &str = "fallback";

#[derive(Clone, Debug)]
pub struct Recipe {
    /// The file stem, e.g. "dark-bass".
    pub stem: String,
    /// The preset's own name, e.g. "Dark Bass".
    pub name: String,
    /// Tumeric FM's state for the recipe.
    pub state: PluginState,
    /// Values Tumeric FM could not take.
    pub problems: Vec<String>,
    /// The name Tumeric FM shows for it, "Ranger Bells (imported)".
    pub preset_name: String,
    /// The recipe as a Tumeric FM preset file of that name.
    pub preset_ron: String,
}

pub struct Recipes {
    pub recipes: Vec<Recipe>,
    /// Files that did not parse: `(stem, error)`.
    pub broken: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct Compiled {
    stem: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    params: BTreeMap<String, ParamValue>,
    #[serde(default)]
    problems: Vec<String>,
    #[serde(default)]
    preset_name: String,
    #[serde(default)]
    preset_ron: String,
    #[serde(default)]
    error: Option<String>,
}

/// Tumeric FM's persisted fields: the preset bar's name, and the user preset file it came
/// from. nih-plug stores each as JSON text.
const PRESET_NAME_FIELD: &str = "preset-name";
const PRESET_FILE_FIELD: &str = "preset-file";

fn json_text(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

/// `"CM Hard (Style)"` → `"cm-hard-style"`.
pub fn slug(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

impl Recipes {
    /// The recipes compiled into the importer.
    pub fn compiled() -> Recipes {
        let compiled: Vec<Compiled> =
            serde_json::from_str(COMPILED).expect("the build script writes valid JSON");
        let mut recipes = Vec::new();
        let mut broken = Vec::new();
        for entry in compiled {
            if let Some(error) = entry.error {
                broken.push((entry.stem, error));
                continue;
            }
            let mut state = PluginState::new();
            state.params = entry.params;
            state
                .fields
                .insert(PRESET_NAME_FIELD.into(), json_text(&entry.preset_name));
            recipes.push(Recipe {
                stem: entry.stem,
                name: entry.name,
                state,
                problems: entry.problems,
                preset_name: entry.preset_name,
                preset_ron: entry.preset_ron,
            });
        }
        Recipes { recipes, broken }
    }

    /// The recipe whose file stem or name matches one of `names` (most specific first),
    /// else the fallback; `true` when it was found by name.
    pub fn find(&self, names: &[String]) -> Option<(&Recipe, bool)> {
        for name in names.iter().map(|n| slug(n)).filter(|n| !n.is_empty()) {
            let found = self
                .recipes
                .iter()
                .find(|r| r.stem == name || slug(&r.name) == name);
            if let Some(recipe) = found {
                return Some((recipe, true));
            }
        }
        self.recipes
            .iter()
            .find(|r| r.stem == FALLBACK || slug(&r.name) == FALLBACK)
            .map(|r| (r, false))
    }
}

/// Tumeric FM's user preset folder: `$TUMERIC_FM_PRESETS`, else `tumeric-daw/fm-synth/presets`
/// in `$XDG_DATA_HOME`, else in `~/.local/share`, else in `%APPDATA%`, as the synth reads it.
pub fn fm_user_preset_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TUMERIC_FM_PRESETS") {
        return Some(dir.into());
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))?;
    Some(data.join("tumeric-daw/fm-synth/presets"))
}

/// What [`offer_as_user_presets`] did, by preset name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserPresets {
    /// Written now, or already there with the same contents.
    pub saved: Vec<String>,
    /// A user preset of that name exists with other settings (edited and saved in Tumeric
    /// FM): kept as it is.
    pub kept: Vec<(String, PathBuf)>,
}

#[derive(Deserialize)]
struct PresetHeader {
    name: String,
}

/// Saves the recipes the song's Tumeric FM tracks play as user presets in `dir`, and points
/// each track's synth at its file, so its preset arrows step away from and back to it. Never
/// overwrites a file with other contents.
pub fn offer_as_user_presets(
    song: &mut song::Song,
    recipes: &Recipes,
    dir: &Path,
) -> Result<UserPresets> {
    let mut done = UserPresets::default();
    let mut files: BTreeMap<String, Option<String>> = BTreeMap::new();
    for track in &mut song.tracks {
        let song::Source::Instrument(slot) = &mut track.source else {
            continue;
        };
        let Some(bytes) = slot
            .state
            .as_ref()
            .filter(|_| slot.plugin_id == contract::FM)
        else {
            continue;
        };
        let mut state = PluginState::from_bytes(bytes)?;
        let Some(name) = state
            .fields
            .get(PRESET_NAME_FIELD)
            .and_then(|text| serde_json::from_str::<String>(text).ok())
        else {
            continue;
        };
        let Some(recipe) = recipes.recipes.iter().find(|r| r.preset_name == name) else {
            continue;
        };
        if !files.contains_key(&name) {
            let file = save_user_preset(dir, recipe, &mut done)?;
            files.insert(name.clone(), file);
        }
        if let Some(Some(file)) = files.get(&name) {
            state
                .fields
                .insert(PRESET_FILE_FIELD.into(), json_text(file));
            slot.state = Some(state.to_bytes());
        }
    }
    Ok(done)
}

/// Writes one recipe's preset file unless a different one is in the way; its file name when
/// the file holds the recipe.
fn save_user_preset(dir: &Path, recipe: &Recipe, done: &mut UserPresets) -> Result<Option<String>> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for n in 1.. {
        let file = match n {
            1 => format!("{}-imported.ron", recipe.stem),
            n => format!("{}-imported-{n}.ron", recipe.stem),
        };
        let path = dir.join(&file);
        match std::fs::read_to_string(&path) {
            Err(_) if !path.exists() => {
                std::fs::write(&path, &recipe.preset_ron)
                    .with_context(|| format!("writing {}", path.display()))?;
            }
            Ok(text) if text == recipe.preset_ron => {}
            Ok(text) => match ron::from_str::<PresetHeader>(&text) {
                Ok(header) if header.name == recipe.preset_name => {
                    done.kept.push((recipe.preset_name.clone(), path));
                    return Ok(None);
                }
                // Someone else's preset under this file name: try the next.
                _ => continue,
            },
            Err(_) => continue,
        }
        done.saved.push(recipe.preset_name.clone());
        return Ok(Some(file));
    }
    unreachable!("an endless sequence of candidates")
}
