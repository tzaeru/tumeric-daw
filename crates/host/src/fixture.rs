//! The `test-plugins` fixture bundle, for tests in this and dependent crates.
//!
//! [`test_plugins`] builds the fixture with cargo on first use (a no-op when it is up to date),
//! so `cargo test` works from a clean checkout without bundling anything by hand;
//! [`link_debug_bundles`] does the same for other plugin crates.

use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Plugin id of the fixture's sine instrument (params "Level" 0..1, "Transpose" -12..12).
pub const SINE_ID: &str = "tumeric.test.sine";
/// Plugin id of the fixture's gain effect (params "Gain" 0..4x, "Ceiling" 0..8; both exposed
/// to CLAP as normalised 0..1 values).
pub const GAIN_ID: &str = "tumeric.test.gain";
/// Plugin id of the fixture's echo effect (param "Time" 0..4 s, normalised as above), which
/// reports its echo time as its tail.
pub const ECHO_ID: &str = "tumeric.test.echo";
/// Plugin id of the fixture's sidechain effect (param "Amount" 0..1), which adds its sidechain
/// input to its main input.
pub const KEY_ID: &str = "tumeric.test.key";
/// Plugin id of the fixture's late effect (param "Delay" 0..4800 samples, its CLAP value the
/// sample count; 240 by default), which delays its input and reports the delay as its latency.
pub const LATE_ID: &str = "tumeric.test.late";

/// Path of the fixture bundle, `target/test-plugins/tumeric-test-plugins.clap`, building the
/// `test-plugins` crate first if needed. Panics if the build fails.
pub fn test_plugins() -> PathBuf {
    static BUNDLE: OnceLock<PathBuf> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            link_debug_bundles("test-plugins", &[("test-plugins", "tumeric-test-plugins")])
                .unwrap_or_else(|e| panic!("could not build the test-plugins fixture: {e:#}"))
                .join("tumeric-test-plugins.clap")
        })
        .clone()
}

/// The workspace root, found from this crate's manifest directory.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/host sits two levels below the workspace root")
        .to_path_buf()
}

/// Builds plugin crates in debug with cargo (a no-op when they are up to date) and links each
/// `(package, bundle)` library as `target/<dir>/<bundle>.clap` (on Windows, copies it there),
/// a folder holding only those bundles so discovery can be tested against it. Returns the
/// folder.
pub fn link_debug_bundles(dir: &str, bundles: &[(&str, &str)]) -> Result<PathBuf> {
    let root = workspace_root();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.current_dir(&root).args(["build", "--quiet"]);
    for (package, _) in bundles {
        command.args(["-p", package]);
    }
    let status = command.status().context("could not run cargo")?;
    ensure!(status.success(), "{command:?} failed");

    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let dir = target.join(dir);
    std::fs::create_dir_all(&dir)?;
    for (package, bundle) in bundles {
        let library = target.join("debug").join(format!(
            "{}{}{}",
            std::env::consts::DLL_PREFIX,
            package.replace('-', "_"),
            std::env::consts::DLL_SUFFIX
        ));
        ensure!(library.is_file(), "{} was not built", library.display());
        // Replaced atomically in case another test process is loading it.
        let temporary = dir.join(format!(".{bundle}-{}", std::process::id()));
        let _ = std::fs::remove_file(&temporary);
        link(&library, &temporary)?;
        std::fs::rename(&temporary, dir.join(format!("{bundle}.clap")))?;
    }
    Ok(dir)
}

#[cfg(unix)]
fn link(library: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(library, link)
}

/// A copy: making a symlink on Windows takes a privilege most accounts lack.
#[cfg(not(unix))]
fn link(library: &Path, link: &Path) -> std::io::Result<()> {
    std::fs::copy(library, link).map(|_| ())
}
