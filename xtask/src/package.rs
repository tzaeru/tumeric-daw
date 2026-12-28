//! `cargo xtask package`: lays out a build to hand to others in `target/package/tumeric-daw`, and
//! the plugins alone, for other CLAP hosts, in `target/package/tumeric-plugins`.
//!
//! It collects what the release builds made (`just release`): the four binaries, the plugin
//! bundles in a `plugins` folder beside them (where the binaries look), the manual, the
//! example songs, and the licences of everything the binaries are built from.

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const BINARIES: [&str; 4] = ["music-maker", "mm-render", "mm-try", "mm-import"];
const README: &str = include_str!("package-readme.txt");
const PLUGINS_README: &str = include_str!("plugins-readme.txt");

pub fn run(args: &[String]) -> Result<()> {
    let profile = match args {
        [] => "release",
        [flag, profile] if flag == "--profile" => profile,
        _ => bail!("usage: cargo xtask package [--profile <name>]"),
    };
    let metadata = cargo_metadata()?;
    let root = PathBuf::from(text(&metadata, "workspace_root")?);
    let target = PathBuf::from(text(&metadata, "target_directory")?);
    let package = target.join("package").join("tumeric-daw");
    let alone = target.join("package").join("tumeric-plugins");
    for folder in [&package, &alone] {
        if folder.exists() {
            std::fs::remove_dir_all(folder)?;
        }
    }
    std::fs::create_dir_all(package.join("plugins"))?;
    std::fs::create_dir_all(&alone)?;

    for binary in BINARIES {
        let file = format!("{binary}{}", std::env::consts::EXE_SUFFIX);
        let built = target.join(profile).join(&file);
        ensure!(
            built.is_file(),
            "{} is missing: build the binaries with this profile first",
            built.display()
        );
        std::fs::copy(&built, package.join(&file))?;
    }
    let mut plugins = 0;
    for entry in std::fs::read_dir(target.join("bundled")).context("no target/bundled")? {
        let path = entry?.path();
        if let Some(name) = path.file_name()
            && path
                .extension()
                .is_some_and(|extension| extension == "clap")
        {
            copy(&path, &package.join("plugins").join(name))?;
            copy(&path, &alone.join(name))?;
            plugins += 1;
        }
    }
    ensure!(
        plugins > 0,
        "no plugins in target/bundled: bundle them first"
    );

    for folder in ["docs", "examples"] {
        copy(&root.join(folder), &package.join(folder))?;
    }
    let licences = third_party_licences(&metadata)?;
    for (folder, readme) in [(&package, README), (&alone, PLUGINS_README)] {
        std::fs::copy(root.join("LICENSE"), folder.join("LICENSE.txt"))?;
        std::fs::write(folder.join("README.txt"), readme)?;
        std::fs::write(folder.join("THIRD-PARTY-LICENSES.txt"), &licences)?;
    }
    println!(
        "Packaged {plugins} plugins in {} and in {}",
        package.display(),
        alone.display()
    );
    Ok(())
}

/// The workspace as cargo sees it, with the dependencies of this platform only.
fn cargo_metadata() -> Result<Value> {
    let rustc = Command::new("rustc").arg("-vV").output()?;
    let version = String::from_utf8_lossy(&rustc.stdout).into_owned();
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rustc -vV names no host")?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", host])
        .output()
        .context("could not run cargo metadata")?;
    ensure!(output.status.success(), "cargo metadata failed");
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("cargo metadata has no {key}"))
}

/// Copies a file, or a folder with everything in it.
fn copy(from: &Path, to: &Path) -> Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(from, to).with_context(|| format!("could not copy {}", from.display()))?;
    }
    Ok(())
}

/// The licence texts of the crates the build uses, and of the C sources some of them carry
/// (LAME, libvorbis, libogg). Crates that share a text are listed above one copy of it.
fn third_party_licences(metadata: &Value) -> Result<String> {
    let used: Vec<&str> = metadata["resolve"]["nodes"]
        .as_array()
        .context("cargo metadata has no dependency graph")?
        .iter()
        .filter_map(|node| node["id"].as_str())
        .collect();
    let mut crates: Vec<String> = Vec::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        // The patched copies in `vendor/` are path dependencies, but other people's.
        let vendored = Path::new(text(package, "manifest_path")?)
            .iter()
            .any(|part| part == "vendor");
        let from_elsewhere = !package["source"].is_null() || vendored;
        if !from_elsewhere || !used.contains(&package["id"].as_str().unwrap_or_default()) {
            continue;
        }
        let name = format!(
            "{} {}",
            package["name"].as_str().unwrap_or_default(),
            package["version"].as_str().unwrap_or_default()
        );
        crates.push(format!(
            "{name}: {} ({})",
            package["license"]
                .as_str()
                .unwrap_or("see its licence file"),
            package["repository"]
                .as_str()
                .unwrap_or("no repository given")
        ));
        let folder = Path::new(text(package, "manifest_path")?)
            .parent()
            .context("a manifest has a folder")?;
        for file in licence_files(folder, 2) {
            if let Ok(bytes) = std::fs::read(&file) {
                let licence = String::from_utf8_lossy(&bytes);
                let shown = file.strip_prefix(folder).unwrap_or(&file).display();
                texts
                    .entry(licence.replace("\r\n", "\n").trim().to_owned())
                    .or_default()
                    .push(format!("{name} ({shown})"));
            }
        }
    }
    crates.sort();

    let mut out = String::from(
        "Tumeric DAW is built from the following. Their licences are listed first, and the\n\
         licence texts they come with follow.\n\n",
    );
    for line in &crates {
        out.push_str(line);
        out.push('\n');
    }
    let mut by_users: Vec<(&Vec<String>, &String)> =
        texts.iter().map(|(text, users)| (users, text)).collect();
    by_users.sort();
    for (users, licence) in by_users {
        out.push_str(&format!("\n{}\n", "=".repeat(78)));
        for user in users {
            out.push_str(&format!("{user}\n"));
        }
        out.push_str(&format!("{}\n\n{licence}\n", "-".repeat(78)));
    }
    Ok(out)
}

/// Licence and notice files in `folder` and up to `depth` folders below it, where crates keep
/// the licences of sources they vendor.
fn licence_files(folder: &Path, depth: usize) -> Vec<PathBuf> {
    const NAMES: [&str; 6] = [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "NOTICE",
        "UNLICENSE",
        "COPYRIGHT",
    ];
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        if path.is_dir() {
            if depth > 0 && name != "TARGET" {
                found.extend(licence_files(&path, depth - 1));
            }
        } else if NAMES.iter().any(|known| name.starts_with(known)) {
            found.push(path);
        }
    }
    found
}
