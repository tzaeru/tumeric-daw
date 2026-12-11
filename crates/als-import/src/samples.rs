//! Finding the audio files a set refers to, substituting missing Live library sounds with
//! stand-ins of the same kind and character (from the stand-in library, the user's sample
//! folders or, when asked, the Factory Packs), and copying what a song uses next to it.

use crate::als::{FileRef, file_name, file_stem};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// What Tumeric Sampler plays.
const AUDIO: [&str; 7] = ["wav", "wave", "aif", "aiff", "flac", "mp3", "ogg"];
/// A walk stops after this many entries, so a search folder like `/` cannot hang the import.
const MAX_WALK: usize = 300_000;
/// Names the stand-in library to use when none is given.
pub const STAND_INS_VAR: &str = "TUMERIC_STAND_INS";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SampleKind {
    Kick,
    Snare,
    Clap,
    HatClosed,
    HatOpen,
    Tom,
    Ride,
    Crash,
    Bell,
    Tambourine,
    Shaker,
    Rim,
    Wood,
    Perc,
    FxHit,
    Riser,
    Boom,
    Bass,
    Synth,
}

impl SampleKind {
    pub fn name(self) -> &'static str {
        match self {
            SampleKind::Kick => "kick",
            SampleKind::Snare => "snare",
            SampleKind::Clap => "clap",
            SampleKind::HatClosed => "closed hi-hat",
            SampleKind::HatOpen => "open hi-hat",
            SampleKind::Tom => "tom",
            SampleKind::Ride => "ride",
            SampleKind::Crash => "crash/cymbal",
            SampleKind::Bell => "bell",
            SampleKind::Tambourine => "tambourine",
            SampleKind::Shaker => "shaker",
            SampleKind::Rim => "rim/side stick",
            SampleKind::Wood => "wood",
            SampleKind::Perc => "percussion",
            SampleKind::FxHit => "FX hit/impact",
            SampleKind::Riser => "swell/noise",
            SampleKind::Boom => "boom",
            SampleKind::Bass => "bass",
            SampleKind::Synth => "synth",
        }
    }
}

/// Whether a kit is electronic or acoustic, so its stand-ins sound alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Character {
    Electronic,
    Acoustic,
}

impl Character {
    /// From a kit's (drum rack's or track's) names: Live's acoustic kits say so or are
    /// general-purpose studio kits; everything else is taken as electronic.
    pub fn of_kit(names: &str) -> Character {
        const ACOUSTIC: [&str; 9] = [
            "acoustic",
            "purpose",
            "studio",
            "jazz",
            "brush",
            "brushes",
            "vintage",
            "session",
            "orchestral",
        ];
        if tokens(names).iter().any(|t| ACOUSTIC.contains(&t.as_str())) {
            Character::Acoustic
        } else {
            Character::Electronic
        }
    }
}

/// Words in Live's sample names and the stand-in names that describe the same sound.
const SYNONYMS: [(&str, &[&str]); 7] = [
    ("spacey", &["long"]),
    ("scorched", &["distorted"]),
    ("buzz", &["fuzz", "electronic"]),
    ("mach", &["electronic"]),
    ("tambo", &["tambourine"]),
    ("nois", &["noisy"]),
    ("metallic", &["metal"]),
];

/// The words of a sample name that can match a stand-in's, with weights: the last word of a
/// name is its most specific ("Foley Door *Lock*"), and synonyms count like the word.
fn name_words(stem: &str) -> Vec<(String, usize)> {
    let words: Vec<String> = tokens(stem)
        .into_iter()
        // Numbers count when they name something ("808"), not when they count ("2", "01").
        .filter(|t| t.len() >= 2 && !(t.len() < 3 && t.chars().all(|c| c.is_ascii_digit())))
        .filter(|t| t != "the" && t != "in")
        .collect();
    let mut out = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let weight = if index + 1 == words.len() && words.len() > 1 {
            2
        } else {
            1
        };
        out.push((word.clone(), weight));
        for (from, to) in SYNONYMS {
            if word == from {
                out.extend(to.iter().map(|t| (t.to_string(), weight)));
            }
        }
    }
    out
}

/// Whether two words name the same thing: equal, or sharing a beginning of four letters
/// or more ("metallic" and "metal").
fn same_word(a: &str, b: &str) -> bool {
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    a == b || common >= 4 && common == a.len().min(b.len())
}

/// How well a stand-in file suits a missing sound: shared name words, and the kit's
/// character (an acoustic sound does not stand in for an electronic one, nor the reverse).
fn stand_in_score(
    stand_in: &Path,
    wanted: &[(String, usize)],
    character: Option<Character>,
) -> i64 {
    let stem = stand_in
        .file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let words = tokens(&stem);
    let shared: usize = wanted
        .iter()
        .filter(|(w, _)| words.iter().any(|t| same_word(w, t)))
        .map(|(_, weight)| weight)
        .sum();
    let has = |word: &str| words.iter().any(|t| t == word);
    // A stand-in's own descriptive words ("fuzz", "boomy") that the missing sound does not ask
    // for count against it: a plain sound is the safer guess.
    let unasked = words
        .iter()
        .skip(1)
        .filter(|t| !t.chars().all(|c| c.is_ascii_digit()) || t.len() >= 3)
        .filter(|t| !["electronic", "acoustic"].contains(&t.as_str()))
        .filter(|t| !wanted.iter().any(|(w, _)| same_word(w, t)))
        .count() as i64;
    let fit = match character {
        Some(Character::Electronic) if has("acoustic") => -3,
        Some(Character::Acoustic) if has("acoustic") => 2,
        Some(Character::Acoustic) if has("electronic") || has("808") => -3,
        _ => 0,
    };
    3 * shared as i64 + fit - unasked
}

/// A stand-in library sound's kind: its name starts with it ("swell-cymbal-01" is a swell,
/// "hihat-open-02" an open hi-hat).
fn stand_in_kind(stem: &str) -> Option<SampleKind> {
    let words = tokens(stem);
    let first = words.first()?;
    match kind_of_name(first)? {
        SampleKind::HatClosed => kind_of_name(&words[..words.len().min(2)].join(" ")),
        kind => Some(kind),
    }
}

/// Kinds that can stand in when the library has none of a kind.
fn kind_fallback(kind: SampleKind) -> Option<SampleKind> {
    Some(match kind {
        SampleKind::Ride => SampleKind::Crash,
        SampleKind::Shaker => SampleKind::Tambourine,
        SampleKind::Tambourine => SampleKind::Bell,
        SampleKind::Perc => SampleKind::Wood,
        SampleKind::Boom => SampleKind::Kick,
        SampleKind::Riser => SampleKind::Crash,
        _ => return None,
    })
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// The kind of sound a file name (or folder name) suggests.
fn kind_of_name(name: &str) -> Option<SampleKind> {
    let tokens = tokens(name);
    let has = |prefixes: &[&str]| {
        tokens
            .iter()
            .any(|t| prefixes.iter().any(|p| t.starts_with(p)))
    };
    let lower = name.to_lowercase();
    Some(if has(&["kick", "bd"]) {
        SampleKind::Kick
    } else if has(&["snare", "sd"]) {
        SampleKind::Snare
    } else if has(&["clap"]) {
        SampleKind::Clap
    } else if lower.contains("hihat") || lower.contains("hi-hat") || has(&["hat", "hh"]) {
        if !has(&["closed"]) && has(&["open", "long"]) {
            SampleKind::HatOpen
        } else {
            SampleKind::HatClosed
        }
    } else if tokens.iter().any(|t| t == "tom" || t == "toms") {
        SampleKind::Tom
    } else if has(&["ride"]) {
        SampleKind::Ride
    } else if has(&["crash", "cymbal", "splash", "china"]) {
        SampleKind::Crash
    } else if has(&["cowbell", "bell", "triangle", "chime"]) {
        SampleKind::Bell
    } else if has(&["tambo"]) {
        SampleKind::Tambourine
    } else if has(&["shake"]) {
        SampleKind::Shaker
    } else if has(&["rim", "sidestick", "stick"]) {
        SampleKind::Rim
    } else if has(&["wood", "block", "clave"]) {
        SampleKind::Wood
    } else if has(&["perc", "conga", "bongo"]) {
        SampleKind::Perc
    } else if has(&["impact", "foley", "hit", "fx"]) {
        SampleKind::FxHit
    } else if has(&["swell", "riser", "rise", "sweep", "noise", "build"]) {
        SampleKind::Riser
    } else if has(&["boom", "808"]) {
        SampleKind::Boom
    } else if has(&["bass"]) {
        SampleKind::Bass
    } else if has(&["synth", "stab", "pad", "lead"]) {
        SampleKind::Synth
    } else {
        return None;
    })
}

/// The kind of a sample from its path. Library folders name the kind ("Kick", "FX Hit"),
/// so the nearest folder that does decides; the file name refines hi-hats (open or closed)
/// and decides inside generic folders ("FX", "Synth") or when no folder names a kind.
pub fn classify(path: &str) -> Option<SampleKind> {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let (name, folders) = parts.split_last()?;
    let by_name = kind_of_name(file_stem(name));
    let generic = |f: &&str| ["fx", "synth", "synths"].contains(&f.to_lowercase().as_str());
    let by_folder = folders
        .iter()
        .rev()
        .filter(|f| !generic(f))
        .find_map(|f| kind_of_name(f));
    let is_hat = |k: SampleKind| matches!(k, SampleKind::HatClosed | SampleKind::HatOpen);
    match (by_folder, by_name) {
        (Some(folder), Some(name)) if is_hat(folder) && is_hat(name) => Some(name),
        (Some(folder), _) => Some(folder),
        (None, Some(name)) => Some(name),
        (None, None) => folders
            .iter()
            .rev()
            .filter(|f| generic(f))
            .find_map(|f| kind_of_name(f)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// The file itself.
    Exact(PathBuf),
    /// A sound of the same kind (from the stand-in library, the user's folders or the Factory
    /// Packs) standing in for a missing library sound.
    Substitute {
        path: PathBuf,
        kind: SampleKind,
    },
    Missing,
}

pub struct SampleFinder {
    set_dir: PathBuf,
    search_dirs: Vec<PathBuf>,
    by_name: Option<HashMap<String, Vec<PathBuf>>>,
    factory_dir: Option<PathBuf>,
    /// Folders the user named, searched for substitutes too.
    user_dirs: Vec<PathBuf>,
    /// The stand-in library: sounds named by kind and character.
    stand_in_dir: Option<PathBuf>,
    /// Possible stand-ins, and how many sounds were left out as undecodable.
    factory: Option<(Vec<(PathBuf, SampleKind)>, usize)>,
    substituted: HashSet<PathBuf>,
    picks: HashMap<String, (PathBuf, SampleKind)>,
}

impl SampleFinder {
    /// Searches `extra` folders first, then the set's folder and its parent, recursively.
    pub fn new(set: &Path, extra: &[PathBuf], factory_dir: Option<PathBuf>) -> SampleFinder {
        let set_dir = absolute(set.parent().unwrap_or(Path::new(".")));
        let user_dirs: Vec<PathBuf> = extra.iter().map(|d| absolute(d)).collect();
        let mut search_dirs = user_dirs.clone();
        search_dirs.push(set_dir.clone());
        if let Some(parent) = set_dir.parent() {
            search_dirs.push(parent.to_path_buf());
        }
        SampleFinder {
            set_dir,
            search_dirs,
            by_name: None,
            factory_dir,
            user_dirs,
            stand_in_dir: None,
            factory: None,
            substituted: HashSet::new(),
            picks: HashMap::new(),
        }
    }

    /// Takes stand-ins for missing library sounds from `dir` (as well as the user's folders).
    pub fn with_stand_ins(mut self, dir: Option<PathBuf>) -> SampleFinder {
        self.stand_in_dir = dir;
        self
    }

    /// The stand-in library for Live's missing drums: the folder `$TUMERIC_STAND_INS` names
    /// (drum one-shots named by kind), when it exists.
    pub fn default_stand_in_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(std::env::var_os(STAND_INS_VAR)?);
        dir.is_dir().then_some(dir)
    }

    /// A file a set refers to: by relative path from the set's folder, then by name in the
    /// search folders; a missing library sound gets a substitute.
    pub fn find(&mut self, file: &FileRef) -> Found {
        self.find_in_kit(file, None)
    }

    /// Like [`find`](Self::find) for a sound of a kit of the given character.
    pub fn find_in_kit(&mut self, file: &FileRef, character: Option<Character>) -> Found {
        if !file.relative_path.is_empty() && !file.is_library_content() {
            let candidate = normalize(&self.set_dir.join(file.relative_path.replace('\\', "/")));
            if candidate.is_file() {
                return Found::Exact(candidate);
            }
        }
        let absolute_path = Path::new(&file.path);
        if absolute_path.is_absolute() && absolute_path.is_file() {
            return Found::Exact(absolute_path.to_path_buf());
        }
        if let Some(path) = self.find_by_name(file.file_name()) {
            return Found::Exact(path);
        }
        match self.substitute_in_kit(file.display_path(), character) {
            Some((path, kind)) => Found::Substitute { path, kind },
            None => Found::Missing,
        }
    }

    /// How many Factory Pack or user sounds could not stand in because only Live can decode
    /// them (known once a substitute was looked for).
    pub fn undecodable_substitutes(&self) -> usize {
        self.factory.as_ref().map_or(0, |(_, skipped)| *skipped)
    }

    /// A file by name anywhere in the search folders (for plugin states holding Windows paths).
    pub fn find_by_name(&mut self, name: &str) -> Option<PathBuf> {
        let name = file_name(name).to_lowercase();
        if name.is_empty() {
            return None;
        }
        let index = self
            .by_name
            .get_or_insert_with(|| index_by_name(&self.search_dirs));
        index.get(&name).and_then(|paths| paths.first()).cloned()
    }

    /// Like [`find`](Self::find) for a Windows path saved by a plugin.
    pub fn find_path(&mut self, path: &str) -> Found {
        let file = FileRef {
            path: path.to_string(),
            ..FileRef::default()
        };
        self.find(&file)
    }

    /// A sound of the kind `missing` suggests, from the stand-in library, the user's sample
    /// folders or the Factory Packs, chosen deterministically: the candidates of that kind
    /// (or of a near kind when there are none) whose names share most words with the missing
    /// sound's and that suit the kit's character; among the best (or nearly), one not standing
    /// in for another sound yet, equals picked by a hash of the name.
    pub fn substitute_in_kit(
        &mut self,
        missing: &str,
        character: Option<Character>,
    ) -> Option<(PathBuf, SampleKind)> {
        if let Some(earlier) = self.picks.get(missing) {
            return Some(earlier.clone());
        }
        let kind = classify(missing)?;
        let (library, _) = self.factory.get_or_insert_with(|| {
            index_substitutes(
                self.factory_dir.as_deref(),
                self.stand_in_dir.as_deref(),
                &self.user_dirs,
            )
        });
        let name = file_name(missing);
        let wanted = name_words(file_stem(name));
        let mut of_kind = kind;
        let mut candidates: Vec<&PathBuf> = Vec::new();
        loop {
            candidates.extend(
                library
                    .iter()
                    .filter(|(_, k)| *k == of_kind)
                    .map(|(p, _)| p),
            );
            if !candidates.is_empty() {
                break;
            }
            of_kind = kind_fallback(of_kind)?;
        }
        candidates.sort();
        let start = fnv1a(name.as_bytes()) as usize;
        let mut ranked: Vec<(i64, usize, &PathBuf)> = candidates
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let score = stand_in_score(path, &wanted, character);
                // Rotate equals by the name's hash, so different sounds start apart.
                let order =
                    (index + candidates.len() - start % candidates.len()) % candidates.len();
                (score, order, *path)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let best = ranked[0].0;
        // Different missing sounds get different stand-ins while nearly as good ones remain
        // (one descriptive word off).
        let pick = ranked
            .iter()
            .filter(|(score, _, _)| *score >= best - 1)
            .find(|(_, _, path)| !self.substituted.contains(*path))
            .unwrap_or(&ranked[0])
            .2
            .clone();
        self.substituted.insert(pick.clone());
        self.picks.insert(missing.to_string(), (pick.clone(), kind));
        Some((pick, kind))
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &b| {
        (hash ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO.contains(&e.to_lowercase().as_str()))
}

/// Every audio file under `dirs`, each folder's in name order, visiting each folder once.
fn walk_audio(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut entries = 0usize;
    for dir in dirs {
        let mut stack = vec![dir.clone()];
        while let Some(current) = stack.pop() {
            if !seen.insert(current.clone()) {
                continue;
            }
            let Ok(read) = std::fs::read_dir(&current) else {
                continue;
            };
            let mut children: Vec<PathBuf> =
                read.filter_map(|e| e.ok().map(|e| e.path())).collect();
            children.sort();
            for path in children {
                entries += 1;
                if entries > MAX_WALK {
                    return files;
                }
                let hidden = path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'));
                if hidden {
                    continue;
                }
                match std::fs::symlink_metadata(&path) {
                    Ok(meta) if meta.is_dir() => stack.push(path),
                    Ok(meta) if meta.is_file() && is_audio(&path) => files.push(path),
                    _ => {}
                }
            }
        }
    }
    files
}

fn index_by_name(dirs: &[PathBuf]) -> HashMap<String, Vec<PathBuf>> {
    let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for path in walk_audio(dirs) {
        if let Some(name) = path.file_name() {
            index
                .entry(name.to_string_lossy().to_lowercase())
                .or_default()
                .push(path);
        }
    }
    index
}

/// Sounds that can stand in for missing ones, with their kind: the stand-in library's
/// (classified by file name), every sound in the user's sample folders (by path) and the
/// Factory Packs' one-shots, if the sampler can decode them. Also counts the sounds left out
/// because the sampler cannot decode them.
fn index_substitutes(
    factory: Option<&Path>,
    stand_ins: Option<&Path>,
    user_dirs: &[PathBuf],
) -> (Vec<(PathBuf, SampleKind)>, usize) {
    let library: Vec<PathBuf> = stand_ins.map(Path::to_path_buf).into_iter().collect();
    let mut out: Vec<(PathBuf, SampleKind)> = walk_audio(&library)
        .into_iter()
        .filter_map(|path| {
            let kind = stand_in_kind(&path.file_stem()?.to_string_lossy())?;
            Some((path, kind))
        })
        .collect();
    out.extend(walk_audio(user_dirs).into_iter().filter_map(|path| {
        let text = path.to_string_lossy().into_owned();
        Some((path, classify(&text)?))
    }));
    out.extend(factory.map(index_factory).unwrap_or_default());
    let before = out.len();
    out.retain(|(path, _)| decodable(path));
    let skipped = before - out.len();
    (out, skipped)
}

/// Live's packs store their sounds as AIFF-C with Ableton's own "able" encoding, which only
/// Live can read. Plain PCM and float AIFF-C, and every other format, decode.
pub fn decodable(path: &Path) -> bool {
    let is_aiff = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_lowercase().as_str(), "aif" | "aiff" | "aifc"));
    if !is_aiff {
        return true;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = vec![0u8; 4096];
    let read = std::io::Read::read(&mut file, &mut header).unwrap_or(0);
    aiff_compression(&header[..read]).is_none_or(|kind| {
        [
            b"NONE", b"sowt", b"twos", b"fl32", b"FL32", b"fl64", b"FL64", b"in24", b"in32",
            b"raw ",
        ]
        .iter()
        .any(|known| known[..] == kind[..])
    })
}

/// The compression type of an AIFF-C header, `None` for plain AIFF.
fn aiff_compression(header: &[u8]) -> Option<[u8; 4]> {
    if header.get(8..12) != Some(b"AIFC") {
        return None;
    }
    let mut pos = 12;
    while pos + 8 <= header.len() {
        let size = u32::from_be_bytes(header[pos + 4..pos + 8].try_into().ok()?) as usize;
        if &header[pos..pos + 4] == b"COMM" {
            return header.get(pos + 26..pos + 30)?.try_into().ok();
        }
        pos += 8 + size + (size & 1);
    }
    None
}

fn index_factory(dir: &Path) -> Vec<(PathBuf, SampleKind)> {
    walk_audio(&[dir.to_path_buf()])
        .into_iter()
        .filter(|path| {
            let text = path.to_string_lossy().to_lowercase();
            (text.contains("one shot") || text.contains("one-shot"))
                && !["multisampled", "previews", "/vocal", "/vox", "/voice"]
                    .iter()
                    .any(|skip| text.contains(skip))
        })
        .filter_map(|path| {
            // Classify from the one-shot folder down: pack names ("Build and Drop") say nothing.
            let text = path.to_string_lossy().into_owned();
            let lower = text.to_ascii_lowercase();
            let from = ["one shots/", "one-shots/"]
                .iter()
                .filter_map(|marker| lower.find(marker).map(|i| i + marker.len()))
                .min()?;
            Some((path.clone(), classify(&text[from..])?))
        })
        .collect()
}

pub fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize(path)
    } else {
        normalize(&std::env::current_dir().unwrap_or_default().join(path))
    }
}

/// Resolves `.` and `..` without touching the file system.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Copies used samples into one folder, each source once, keeping readable names.
pub struct Copier {
    dir: PathBuf,
    copied: HashMap<PathBuf, PathBuf>,
    names: HashSet<String>,
    in_place: bool,
}

impl Copier {
    pub fn new(dir: &Path) -> Copier {
        Copier {
            dir: absolute(dir),
            copied: HashMap::new(),
            names: HashSet::new(),
            in_place: false,
        }
    }

    /// A copier that copies nothing: songs refer to the samples where they are.
    pub fn in_place(dir: &Path) -> Copier {
        Copier {
            in_place: true,
            ..Copier::new(dir)
        }
    }

    /// The copy of `source` in the folder (made now if needed), by absolute path.
    pub fn copy(&mut self, source: &Path) -> Result<PathBuf> {
        if let Some(copy) = self.copied.get(source) {
            return Ok(copy.clone());
        }
        if self.in_place {
            let path = absolute(source);
            self.copied.insert(source.to_path_buf(), path.clone());
            return Ok(path);
        }
        std::fs::create_dir_all(&self.dir)
            .with_context(|| format!("creating {}", self.dir.display()))?;
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "sample.wav".into());
        let (stem, extension) = match name.rsplit_once('.') {
            Some((stem, ext)) => (stem.to_string(), format!(".{ext}")),
            None => (name.clone(), String::new()),
        };
        let mut n = 1;
        let target = loop {
            let candidate_name = if n == 1 {
                name.clone()
            } else {
                format!("{stem} ({n}){extension}")
            };
            let candidate = self.dir.join(&candidate_name);
            let free = !self.names.contains(&candidate_name.to_lowercase());
            if free && (!candidate.exists() || same_contents(source, &candidate)) {
                self.names.insert(candidate_name.to_lowercase());
                break candidate;
            }
            n += 1;
        };
        if !target.exists() {
            std::fs::copy(source, &target)
                .with_context(|| format!("copying {} to {}", source.display(), target.display()))?;
        }
        self.copied.insert(source.to_path_buf(), target.clone());
        Ok(target)
    }

    pub fn copies(&self) -> usize {
        self.copied.len()
    }
}

fn same_contents(a: &Path, b: &Path) -> bool {
    let (Ok(meta_a), Ok(meta_b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    meta_a.len() == meta_b.len()
        && matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}
