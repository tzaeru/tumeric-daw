//! Compiles the Tumeric FM recipes in `recipes/*.ron` into the importer as ready plugin
//! states: each value encoded with its parameter's kind (f32, i32, bool or enum id) from
//! Tumeric FM's own parameters. Doing it here keeps the plugin itself (and its exported CLAP
//! entry point) out of the importer.

use fm_params::FmParams;
use fm_params::presets::{Preset, Value};
use nih_plug::prelude::{ParamPtr, Params};
use serde_json::{Map, Value as Json, json};
use std::path::Path;

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    let dir = Path::new(&manifest).join("recipes");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "ron"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut recipes = Vec::new();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let entry = match Preset::from_ron(&text) {
            Ok(preset) => {
                let (params, problems) = encode(&preset);
                let imported = imported_preset(&text, &preset);
                json!({"stem": stem, "name": preset.name, "params": params, "problems": problems,
                       "preset_name": imported.name, "preset_ron": imported.text})
            }
            Err(error) => json!({"stem": stem, "error": error}),
        };
        recipes.push(entry);
    }
    let out = Path::new(&std::env::var("OUT_DIR").expect("set by cargo")).join("recipes.json");
    std::fs::write(out, Json::Array(recipes).to_string()).expect("writing the recipes");
}

struct ImportedPreset {
    name: String,
    text: String,
}

/// The recipe as a Tumeric FM user preset named "<name> (imported)": the recipe file with its
/// comments, only the name changed.
fn imported_preset(text: &str, preset: &Preset) -> ImportedPreset {
    let name = format!("{} (imported)", preset.name);
    let quoted = |name: &str| serde_json::to_string(name).expect("a string");
    let renamed = text.replacen(
        &format!("name: {},", quoted(&preset.name)),
        &format!("name: {},", quoted(&name)),
        1,
    );
    let text = match Preset::from_ron(&renamed) {
        Ok(read) if read.name == name && read.params == preset.params => renamed,
        _ => Preset {
            name: name.clone(),
            ..preset.clone()
        }
        .to_ron(),
    };
    ImportedPreset { name, text }
}

/// nih-plug's state values for a preset, and the values Tumeric FM cannot take.
fn encode(preset: &Preset) -> (Map<String, Json>, Vec<String>) {
    let params = FmParams::default();
    let map = params.param_map();
    let mut out = Map::new();
    let mut problems = Vec::new();
    for (id, value) in &preset.params {
        let Some((_, ptr, _)) = map.iter().find(|(pid, _, _)| pid == id) else {
            problems.push(format!("unknown parameter `{id}`"));
            continue;
        };
        // SAFETY: the pointers point into `params`, alive for this whole function.
        let encoded = unsafe {
            match (*ptr, value) {
                (ParamPtr::FloatParam(_), Value::Number(n)) => Some(json!({"f32": *n as f32})),
                (ParamPtr::IntParam(_), Value::Number(n)) => Some(json!({"i32": n.round() as i32})),
                (ParamPtr::BoolParam(_), Value::Bool(b)) => Some(json!({"bool": b})),
                (ParamPtr::EnumParam(inner), Value::Text(variant)) => (*inner)
                    .set_from_id(variant)
                    .then(|| json!({"string": variant})),
                _ => None,
            }
        };
        match encoded {
            Some(v) => {
                out.insert(id.clone(), v);
            }
            None => problems.push(format!("`{id}` cannot take {value:?}")),
        }
    }
    (out, problems)
}
