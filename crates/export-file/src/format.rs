//! The kinds of file an export writes, with their quality.

use anyhow::Result;
use engine::wav::WavFormat;

pub const DEFAULT_VORBIS_QUALITY: u8 = 6;
pub const DEFAULT_MP3_VBR: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Wav(WavFormat),
    /// Ogg Vorbis at a quality level, 0 to 10: 6 averages about 190 kbit/s.
    Vorbis {
        quality: u8,
    },
    /// MP3 at one of LAME's VBR levels, V0 (best, about 245 kbit/s) to V9: V2 averages about
    /// 190 kbit/s.
    Mp3 {
        vbr: u8,
    },
}

impl Default for ExportFormat {
    fn default() -> Self {
        ExportFormat::Wav(WavFormat::Pcm16)
    }
}

impl ExportFormat {
    /// Each kind of file, Ogg Vorbis and MP3 at their default quality.
    pub const ALL: [ExportFormat; 4] = [
        ExportFormat::Wav(WavFormat::Pcm16),
        ExportFormat::Wav(WavFormat::Float32),
        ExportFormat::Vorbis {
            quality: DEFAULT_VORBIS_QUALITY,
        },
        ExportFormat::Mp3 {
            vbr: DEFAULT_MP3_VBR,
        },
    ];

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Wav(_) => "wav",
            ExportFormat::Vorbis { .. } => "ogg",
            ExportFormat::Mp3 { .. } => "mp3",
        }
    }

    /// "WAV, 16-bit PCM", "Ogg Vorbis" or "MP3": the kind, without the quality.
    pub fn kind_label(self) -> &'static str {
        match self {
            ExportFormat::Wav(WavFormat::Pcm16) => "WAV, 16-bit PCM",
            ExportFormat::Wav(WavFormat::Float32) => "WAV, 32-bit float",
            ExportFormat::Vorbis { .. } => "Ogg Vorbis",
            ExportFormat::Mp3 { .. } => "MP3",
        }
    }

    /// The kind with its quality: "Ogg Vorbis, quality 6", "MP3, VBR V2".
    pub fn label(self) -> String {
        match self {
            ExportFormat::Wav(_) => self.kind_label().into(),
            ExportFormat::Vorbis { quality } => format!("Ogg Vorbis, quality {quality}"),
            ExportFormat::Mp3 { vbr } => format!("MP3, VBR V{vbr}"),
        }
    }

    /// What the kind is good for.
    pub fn hint(self) -> &'static str {
        match self {
            ExportFormat::Wav(WavFormat::Pcm16) => "Lossless; the 16-bit default suits games",
            ExportFormat::Wav(WavFormat::Float32) => "Lossless, with headroom above full scale",
            ExportFormat::Vorbis { .. } => "Lossy and small; loops seamlessly in Godot",
            ExportFormat::Mp3 { .. } => {
                "Lossy and small; loops seamlessly in Godot, which reads the LAME tag's delay \
                 and padding. Players that ignore the tag add a little at either end: for \
                 other engines Ogg is the safer choice"
            }
        }
    }

    /// Whether both are the same kind of file, whatever their quality.
    pub fn same_kind(self, other: ExportFormat) -> bool {
        match (self, other) {
            (ExportFormat::Wav(a), ExportFormat::Wav(b)) => a == b,
            _ => std::mem::discriminant(&self) == std::mem::discriminant(&other),
        }
    }

    /// Whether the file clips samples beyond full scale: 16-bit WAV, and MP3, which is encoded
    /// from 16-bit samples. The others keep them, for players to clip or not.
    pub fn clips(self) -> bool {
        matches!(
            self,
            ExportFormat::Wav(WavFormat::Pcm16) | ExportFormat::Mp3 { .. }
        )
    }

    /// Fails, saying why, if the format cannot hold `sample_rate`: MP3 has nine rates.
    pub fn check_sample_rate(self, sample_rate: u32) -> Result<()> {
        match self {
            ExportFormat::Mp3 { .. } => audio_encode::check_mp3_rate(sample_rate),
            _ => Ok(()),
        }
    }
}
