//! Loaded CLAP bundles and the plugins they describe.

use crate::instance::PluginInstance;
use anyhow::{Context, Result, anyhow};
use clack_host::prelude::PluginEntry;
use std::collections::HashMap;
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Every library loaded so far, kept loaded for the life of the process.
static LOADED: LazyLock<Mutex<HashMap<PathBuf, PluginEntry>>> = LazyLock::new(Default::default);

/// A loaded `.clap` library. Cheap to clone; the library stays loaded while any clone or any
/// plugin instance created from it is alive.
#[derive(Clone)]
pub struct Bundle {
    path: PathBuf,
    entry: PluginEntry,
    descriptors: Vec<PluginDescriptor>,
}

/// Owned copy of a plugin's CLAP descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDescriptor {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub description: String,
    /// CLAP feature strings such as `"instrument"`, `"audio-effect"`, `"stereo"`.
    pub features: Vec<String>,
}

impl PluginDescriptor {
    /// Whether the descriptor advertises the `instrument` feature. The ports of an instance
    /// are the authoritative answer, see [`PluginInstance::kind`].
    pub fn claims_instrument(&self) -> bool {
        self.features.iter().any(|f| f == "instrument")
    }

    pub fn claims_effect(&self) -> bool {
        self.features.iter().any(|f| f == "audio-effect")
    }
}

impl Bundle {
    /// Loads the library at `path` and reads its plugin descriptors.
    ///
    /// This runs the library's initialisation code; only load bundles you trust.
    ///
    /// A loaded library stays loaded until the process exits, also after every `Bundle` and
    /// instance from it is gone: plugins (Rust ones in particular) leave thread-exit
    /// destructors behind, and unloading their code first crashes the thread that used them
    /// when it ends. Loading the same path again reuses the library, so a plugin rebuilt
    /// while the process runs is picked up only after a restart.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let entry = {
            let mut loaded = LOADED
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match loaded.get(&absolute) {
                Some(entry) => entry.clone(),
                None => {
                    // SAFETY: loading a CLAP bundle executes its code. That is inherent to
                    // hosting plugins; the caller chooses which files to trust.
                    let entry = unsafe { PluginEntry::load(&absolute) }
                        .map_err(|e| anyhow!("{e}"))
                        .with_context(|| {
                            format!("could not load CLAP bundle {}", path.display())
                        })?;
                    loaded.insert(absolute.clone(), entry.clone());
                    entry
                }
            }
        };
        let factory = entry
            .get_plugin_factory()
            .ok_or_else(|| anyhow!("{} has no plugin factory", path.display()))?;
        let descriptors = factory
            .plugin_descriptors()
            .filter_map(|d| {
                let text = |s: Option<&CStr>| {
                    s.map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                };
                Some(PluginDescriptor {
                    id: d.id()?.to_str().ok()?.to_owned(),
                    name: text(d.name()),
                    vendor: text(d.vendor()),
                    version: text(d.version()),
                    description: text(d.description()),
                    features: d
                        .features()
                        .map(|f| f.to_string_lossy().into_owned())
                        .collect(),
                })
            })
            .collect();
        Ok(Self {
            path: absolute,
            entry,
            descriptors,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn descriptors(&self) -> &[PluginDescriptor] {
        &self.descriptors
    }

    pub fn descriptor(&self, plugin_id: &str) -> Option<&PluginDescriptor> {
        self.descriptors.iter().find(|d| d.id == plugin_id)
    }

    /// Creates an instance of `plugin_id` on the calling thread, which becomes that
    /// instance's main thread.
    pub fn instantiate(&self, plugin_id: &str) -> Result<PluginInstance> {
        let descriptor = self
            .descriptor(plugin_id)
            .ok_or_else(|| {
                anyhow!(
                    "{} does not contain plugin {plugin_id:?}",
                    self.path.display()
                )
            })?
            .clone();
        PluginInstance::new(&self.entry, descriptor, self.path.clone())
    }

    /// Instantiates the only plugin in the bundle, or the one whose id is given.
    pub fn instantiate_single(&self, plugin_id: Option<&str>) -> Result<PluginInstance> {
        match (plugin_id, self.descriptors.as_slice()) {
            (Some(id), _) => self.instantiate(id),
            (None, [only]) => self.instantiate(&only.id),
            (None, []) => Err(anyhow!("{} contains no plugins", self.path.display())),
            (None, many) => Err(anyhow!(
                "{} contains several plugins ({}); choose one by id",
                self.path.display(),
                many.iter()
                    .map(|d| d.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
}
