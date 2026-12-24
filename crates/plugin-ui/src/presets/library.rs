//! A plugin's presets: the factory ones it compiles in, and its user folder.

use std::collections::HashSet;
use std::path::PathBuf;

use super::{Preset, PresetParams, files, normalized_of, pointers};

/// Where a plugin's presets come from. Declare one as a `const` beside the parameters:
///
/// ```ignore
/// pub const PRESETS: Library = Library {
///     plugin: "fm-synth",
///     env_var: Some("TUMERIC_FM_PRESETS"),
///     factory: &[
///         include_str!("../presets/tine-e-piano.ron"),
///         include_str!("../presets/glass-bell.ron"),
///     ],
/// };
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Library {
    /// The plugin's folder name: user presets live in `tumeric-daw/<plugin>/presets` under
    /// `$XDG_DATA_HOME`, or else under `~/.local/share`, or in a Windows build under `%APPDATA%`.
    pub plugin: &'static str,
    /// An environment variable naming a folder to use instead, such as `TUMERIC_FM_PRESETS`.
    pub env_var: Option<&'static str>,
    /// The factory presets' RON text in display order, usually `include_str!`s.
    pub factory: &'static [&'static str],
}

impl Library {
    /// The factory presets that parse, in display order.
    pub fn factory_presets(&self) -> Vec<Preset> {
        self.factory
            .iter()
            .filter_map(|text| Preset::from_ron(text).ok())
            .collect()
    }

    /// Where user presets are kept, or `None` without a home folder.
    pub fn user_dir(&self) -> Option<PathBuf> {
        // An empty variable counts as unset, or presets would land in the working folder.
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        files::user_dir(
            self.plugin,
            self.env_var.and_then(var),
            var("XDG_DATA_HOME"),
            var("HOME"),
            var("APPDATA"),
        )
    }

    /// What is wrong with the factory presets: text that does not parse, two presets of one
    /// name, ids `P` does not have or keeps out of presets, and values its parameters cannot
    /// take. A plugin test asserts that this is empty.
    pub fn problems<P: PresetParams>(&self) -> Vec<String> {
        let scratch = P::default();
        let known = pointers(&scratch);
        let mut names = HashSet::new();
        let mut problems = Vec::new();
        for (index, text) in self.factory.iter().enumerate() {
            let preset = match Preset::from_ron(text) {
                Ok(preset) => preset,
                Err(error) => {
                    problems.push(format!("factory preset {}: {error}", index + 1));
                    continue;
                }
            };
            let name = &preset.name;
            if !names.insert(name.clone()) {
                problems.push(format!("two factory presets named {name}"));
            }
            for (id, value) in &preset.params {
                if P::NOT_IN_PRESETS.contains(&id.as_str()) {
                    problems.push(format!("{name}: `{id}` is never part of a preset"));
                    continue;
                }
                let Some(&ptr) = known.get(id) else {
                    problems.push(format!("{name}: unknown parameter `{id}`"));
                    continue;
                };
                // SAFETY: `ptr` points into `scratch`, alive for this whole call.
                if unsafe { normalized_of(ptr, Some(ptr), value) }.is_none() {
                    problems.push(format!("{name}: `{id}` cannot take {value:?}"));
                }
            }
        }
        problems
    }
}
