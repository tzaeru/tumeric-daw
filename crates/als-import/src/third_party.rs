//! Third-party CLAP plugins the importer hands a device to as it is, with the set's own patch,
//! instead of approximating it: Dexed (its CLAP plays the same patches as the VST3 the sets
//! were made with). Found by file name in the standard CLAP paths.

use std::path::PathBuf;

/// Dexed's CLAP plugin id and bundle file name.
pub const DEXED_ID: &str = "com.digital-suburban.dexed";
pub const DEXED_BUNDLE: &str = "Dexed.clap";

/// The third-party plugins available to an import.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plugins {
    /// Dexed's CLAP bundle; without it Dexed devices become Tumeric FM recipes.
    pub dexed: Option<PathBuf>,
}

impl Plugins {
    /// The plugins installed in the standard CLAP paths.
    pub fn find() -> Plugins {
        Plugins {
            dexed: find_clap_bundle(DEXED_BUNDLE),
        }
    }
}

/// The CLAP search paths, in priority order: every entry of `$CLAP_PATH`, then the
/// platform's standard CLAP folders, as `host::discovery` has them.
pub fn clap_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::env::var_os("CLAP_PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let dir = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        paths.extend(dir("COMMONPROGRAMFILES").map(|common| common.join("CLAP")));
        paths.extend(dir("LOCALAPPDATA").map(|local| local.join("Programs/Common/CLAP")));
    } else if cfg!(target_os = "macos") {
        paths.extend(dir("HOME").map(|home| home.join("Library/Audio/Plug-Ins/CLAP")));
        paths.push("/Library/Audio/Plug-Ins/CLAP".into());
    } else {
        paths.extend(dir("HOME").map(|home| home.join(".clap")));
        paths.push("/usr/local/lib/clap".into());
        paths.push("/usr/lib/clap".into());
    }
    paths
}

/// The first bundle called `file_name` directly in one of the standard CLAP paths.
pub fn find_clap_bundle(file_name: &str) -> Option<PathBuf> {
    find_in(&clap_paths(), file_name)
}

fn find_in(dirs: &[PathBuf], file_name: &str) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(file_name))
        .find(|path| path.exists())
}

/// What JUCE's CLAP wrapper loads as state (`getStateInformation`'s bytes) from a JUCE
/// plugin's VST3 processor state or VST2 chunk: JUCE's XML blob, `"VC2!"`, the XML's length
/// (u32, little-endian), the XML and a terminating zero. JUCE's VST3 wrapper appends its own
/// private data (bypass and the like) after it, which the CLAP wrapper does not expect.
pub fn juce_plugin_state(stored: &[u8]) -> Option<Vec<u8>> {
    if !stored.starts_with(b"VC2!") {
        return None;
    }
    let length = u32::from_le_bytes(stored.get(4..8)?.try_into().ok()?) as usize;
    let xml = stored.get(8..8 + length)?;
    let mut state = Vec::with_capacity(length + 9);
    state.extend_from_slice(&stored[..8]);
    state.extend_from_slice(xml);
    state.push(0);
    Some(state)
}
