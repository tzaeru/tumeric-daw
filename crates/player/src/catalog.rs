//! Finding CLAP plugins: where to look and what is there.

use crate::edit::PluginRef;
use host::{PluginDescriptor, discovery};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Replaces the player's default plugin folder (the build's `target/bundled`), as a
/// `PATH`-style list. `$CLAP_PATH`, a `plugins` folder beside the executable and the standard
/// CLAP folders are searched either way.
pub const PLUGIN_PATH_VAR: &str = "MUSIC_MAKER_PLUGIN_PATH";

/// The CLAP id of the project's FM synth, the default instrument for new tracks.
pub const FM_SYNTH_ID: &str = "tumeric-quest.fm-synth";

/// Folders searched before the standard CLAP paths: `extra` (command line) first, then
/// `env` ([`PLUGIN_PATH_VAR`]) if set, otherwise `bundled` next to the executable's folder
/// (`target/release/music-maker` finds `target/bundled`).
pub fn plugin_dirs(extra: &[PathBuf], env: Option<OsString>, exe: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = extra.to_vec();
    match env.filter(|v| !v.is_empty()) {
        Some(value) => dirs.extend(std::env::split_paths(&value)),
        None => {
            if let Some(target) = exe.and_then(Path::parent).and_then(Path::parent) {
                dirs.push(target.join("bundled"));
            }
        }
    }
    let mut unique: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        let dir = dir.canonicalize().unwrap_or(dir);
        if !unique.contains(&dir) {
            unique.push(dir);
        }
    }
    unique
}

#[derive(Clone, Debug, PartialEq)]
pub struct CatalogEntry {
    pub descriptor: PluginDescriptor,
    pub bundle: PathBuf,
}

impl CatalogEntry {
    /// Plugins that claim neither role are offered as both.
    pub fn is_instrument(&self) -> bool {
        self.descriptor.claims_instrument() || !self.descriptor.claims_effect()
    }

    pub fn is_effect(&self) -> bool {
        self.descriptor.claims_effect() || !self.descriptor.claims_instrument()
    }

    pub fn plugin_ref(&self) -> PluginRef {
        PluginRef {
            plugin_id: self.descriptor.id.clone(),
            name: self.descriptor.name.clone(),
            bundle: Some(self.bundle.clone()),
        }
    }
}

/// The plugins found in the search folders. The first bundle providing an id wins.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub dirs: Vec<PathBuf>,
    pub entries: Vec<CatalogEntry>,
    /// Bundles that failed to load.
    pub errors: Vec<String>,
}

impl Catalog {
    /// Loads every bundle under `dirs` and the standard CLAP paths.
    pub fn scan(dirs: &[PathBuf]) -> Self {
        let mut catalog = Catalog {
            dirs: discovery::search_paths(dirs),
            ..Catalog::default()
        };
        for scanned in discovery::scan(&catalog.dirs) {
            match scanned.plugins {
                Ok(plugins) => {
                    for descriptor in plugins {
                        if catalog.find(&descriptor.id).is_none() {
                            catalog.entries.push(CatalogEntry {
                                descriptor,
                                bundle: scanned.path.clone(),
                            });
                        }
                    }
                }
                Err(e) => catalog
                    .errors
                    .push(format!("{}: {e:#}", scanned.path.display())),
            }
        }
        catalog
    }

    pub fn find(&self, plugin_id: &str) -> Option<&CatalogEntry> {
        self.entries.iter().find(|e| e.descriptor.id == plugin_id)
    }

    pub fn instruments(&self) -> impl Iterator<Item = &CatalogEntry> {
        self.entries.iter().filter(|e| e.is_instrument())
    }

    pub fn effects(&self) -> impl Iterator<Item = &CatalogEntry> {
        self.entries.iter().filter(|e| e.is_effect())
    }

    /// Tumeric FM if present, else the first instrument.
    pub fn default_instrument(&self) -> Option<&CatalogEntry> {
        self.find(FM_SYNTH_ID).or_else(|| {
            self.entries
                .iter()
                .find(|e| e.descriptor.claims_instrument())
        })
    }

    /// A display name for a plugin id: its name if known, else the id.
    pub fn name_of<'a>(&'a self, plugin_id: &'a str) -> &'a str {
        self.find(plugin_id)
            .map_or(plugin_id, |e| e.descriptor.name.as_str())
    }
}
