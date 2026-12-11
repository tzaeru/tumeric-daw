//! Finding CLAP bundles on disk.

use crate::bundle::{Bundle, PluginDescriptor};
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};

/// Where plugins are looked for without being told, in priority order: every entry of
/// `$CLAP_PATH`, a `plugins` folder beside the executable (how a downloaded build is laid
/// out), then the platform's standard CLAP folders.
fn standard_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::env::var_os("CLAP_PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let beside_executable = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("plugins")));
    paths.extend(beside_executable);
    paths.extend(platform_paths());
    paths
}

/// The folder an environment variable names, if it is set.
fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The CLAP folders the CLAP specification names for Windows.
#[cfg(windows)]
fn platform_paths() -> Vec<PathBuf> {
    let common = env_dir("COMMONPROGRAMFILES").map(|dir| dir.join("CLAP"));
    let user = env_dir("LOCALAPPDATA").map(|dir| dir.join("Programs/Common/CLAP"));
    common.into_iter().chain(user).collect()
}

/// The CLAP folders the CLAP specification names for macOS.
#[cfg(target_os = "macos")]
fn platform_paths() -> Vec<PathBuf> {
    let user = env_dir("HOME").map(|home| home.join("Library/Audio/Plug-Ins/CLAP"));
    user.into_iter()
        .chain(["/Library/Audio/Plug-Ins/CLAP".into()])
        .collect()
}

/// The CLAP folders the CLAP specification names for Linux, and `/usr/local/lib/clap`.
#[cfg(not(any(windows, target_os = "macos")))]
fn platform_paths() -> Vec<PathBuf> {
    let user = env_dir("HOME").map(|home| home.join(".clap"));
    user.into_iter()
        .chain(["/usr/local/lib/clap".into(), "/usr/lib/clap".into()])
        .collect()
}

/// `extra` directories (searched first, e.g. the workspace `target/bundled`) followed by the
/// standard paths, without duplicates.
pub fn search_paths(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for path in extra.iter().cloned().chain(standard_paths()) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Every `.clap` file under `dirs`, recursively. Missing directories are skipped.
fn find_bundle_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in dirs {
        collect(dir, 0, &mut found);
    }
    found
}

fn collect(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    const MAX_DEPTH: usize = 8;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    entries.sort();
    for path in entries {
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let is_clap = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("clap"));
        if is_clap && is_bundle(&metadata) {
            found.push(path);
        } else if metadata.is_dir() && depth < MAX_DEPTH {
            collect(&path, depth + 1, found);
        }
    }
}

/// Whether something named `.clap` is a bundle: a library file, or on macOS also a bundle
/// folder with the library inside.
fn is_bundle(metadata: &std::fs::Metadata) -> bool {
    metadata.is_file() || (cfg!(target_os = "macos") && metadata.is_dir())
}

/// One bundle found by [`scan`], or why it could not be loaded.
pub struct ScannedBundle {
    pub path: PathBuf,
    pub plugins: Result<Vec<PluginDescriptor>>,
}

/// Loads every bundle under `dirs` and lists its plugins. Loading runs each library's
/// initialisation code, so only scan directories you trust.
pub fn scan(dirs: &[PathBuf]) -> Vec<ScannedBundle> {
    find_bundle_files(dirs)
        .into_iter()
        .map(|path| ScannedBundle {
            plugins: Bundle::load(&path).map(|b| b.descriptors().to_vec()),
            path,
        })
        .collect()
}

/// Finds the bundle containing `plugin_id`: `hint` first, then every bundle under `dirs`.
pub fn locate(plugin_id: &str, hint: Option<&Path>, dirs: &[PathBuf]) -> Result<Bundle> {
    if let Some(hint) = hint.filter(|h| std::fs::metadata(h).is_ok_and(|m| is_bundle(&m)))
        && let Ok(bundle) = Bundle::load(hint)
        && bundle.descriptor(plugin_id).is_some()
    {
        return Ok(bundle);
    }
    for path in find_bundle_files(dirs) {
        if let Ok(bundle) = Bundle::load(&path)
            && bundle.descriptor(plugin_id).is_some()
        {
            return Ok(bundle);
        }
    }
    let searched: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let hint_note = hint
        .map(|h| format!("; bundle hint {} did not contain it", h.display()))
        .unwrap_or_default();
    Err(anyhow!(
        "plugin {plugin_id:?} not found in [{}]{hint_note}",
        searched.join(", ")
    ))
}
