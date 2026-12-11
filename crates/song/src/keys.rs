//! Black keys, and how Music Maker's piano roll and Tumeric Sampler's key strip draw keys: one
//! shared preference.

use std::ffi::OsString;
use std::path::PathBuf;

pub fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// How keys are drawn: only their look changes, never which key is which.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyLayout {
    /// Seven white and five black keys an octave, as on a piano.
    #[default]
    Piano,
    /// Twelve even keys an octave, every semitone alike.
    Semitones,
}

impl KeyLayout {
    pub const ALL: [KeyLayout; 2] = [KeyLayout::Piano, KeyLayout::Semitones];

    pub fn label(self) -> &'static str {
        match self {
            KeyLayout::Piano => "Piano keys",
            KeyLayout::Semitones => "Even semitones",
        }
    }

    fn word(self) -> &'static str {
        match self {
            KeyLayout::Piano => "piano",
            KeyLayout::Semitones => "semitones",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|layout| layout.word() == word.trim())
    }

    /// The layout chosen last, in Music Maker or Tumeric Sampler; the piano if none was.
    pub fn load() -> Self {
        layout_file(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
            std::env::var_os("APPDATA"),
        )
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| Self::from_word(&text))
        .unwrap_or_default()
    }

    /// Remembers the layout for the next start of either.
    pub fn save(self) -> std::io::Result<()> {
        let path = layout_file(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
            std::env::var_os("APPDATA"),
        )
        .ok_or_else(|| std::io::Error::other("no home folder"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, format!("{}\n", self.word()))
    }
}

/// `tumeric-daw/key-layout` in `config_home` (`$XDG_CONFIG_HOME`), else in `home/.config`,
/// else in `app_data` (`%APPDATA%`, all that Windows sets).
fn layout_file(
    config_home: Option<OsString>,
    home: Option<OsString>,
    app_data: Option<OsString>,
) -> Option<PathBuf> {
    let config = config_home
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".config")))
        .or_else(|| app_data.map(PathBuf::from))?;
    Some(config.join("tumeric-daw/key-layout"))
}
