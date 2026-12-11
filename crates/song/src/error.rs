use std::fmt;

/// Errors from loading, saving or validating a song.
#[derive(Debug)]
pub enum SongError {
    Io(std::io::Error),
    Parse(ron::error::SpannedError),
    Serialize(ron::Error),
    /// The file was written by a newer version of the format.
    UnsupportedVersion(u32),
    /// The song parsed but is inconsistent, e.g. a clip names a missing pattern.
    Invalid(String),
}

impl fmt::Display for SongError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SongError::Io(e) => write!(f, "song file I/O failed: {e}"),
            SongError::Parse(e) => write!(f, "song file is not valid RON: {e}"),
            SongError::Serialize(e) => write!(f, "could not serialise song: {e}"),
            SongError::UnsupportedVersion(v) => write!(
                f,
                "song format version {v} is newer than supported version {}",
                crate::FORMAT_VERSION
            ),
            SongError::Invalid(why) => write!(f, "invalid song: {why}"),
        }
    }
}

impl std::error::Error for SongError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SongError::Io(e) => Some(e),
            SongError::Parse(e) => Some(e),
            SongError::Serialize(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SongError {
    fn from(e: std::io::Error) -> Self {
        SongError::Io(e)
    }
}

impl From<ron::error::SpannedError> for SongError {
    fn from(e: ron::error::SpannedError) -> Self {
        SongError::Parse(e)
    }
}

impl From<ron::Error> for SongError {
    fn from(e: ron::Error) -> Self {
        SongError::Serialize(e)
    }
}
