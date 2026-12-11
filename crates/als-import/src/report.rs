//! The import report: per track what it became, and every approximation, substitution and
//! left-out device, as Markdown.

use std::fmt::{self, Write};
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub set_name: String,
    pub source: PathBuf,
    pub creator: String,
    pub song_file: PathBuf,
    /// Short facts: tempo, loop, counts.
    pub summary: Vec<String>,
    pub tracks: Vec<TrackReport>,
    /// Tracks that were not imported: `(name, why)`.
    pub skipped_tracks: Vec<(String, String)>,
    /// `(original file, substitute, kind, used by)`.
    pub substitutions: Vec<(String, PathBuf, String, Vec<String>)>,
    /// `(original file, used by)`.
    pub missing: Vec<(String, Vec<String>)>,
    /// Things worth a look that belong to no track.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TrackReport {
    /// The track's name in the song.
    pub name: String,
    /// What the track became: instrument, effects, mixer.
    pub became: Vec<String>,
    pub approximations: Vec<String>,
    /// `(device, why)`.
    pub left_out: Vec<(String, String)>,
    /// Oddities to check.
    pub notes: Vec<String>,
}

impl TrackReport {
    pub fn new(name: &str) -> Self {
        TrackReport {
            name: name.to_string(),
            ..TrackReport::default()
        }
    }
}

impl Report {
    pub fn left_out_count(&self) -> usize {
        self.tracks.iter().map(|t| t.left_out.len()).sum()
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        self.write_markdown(&mut out)
            .expect("writing to a String cannot fail");
        out
    }

    fn write_markdown(&self, w: &mut String) -> fmt::Result {
        writeln!(w, "# Import report: {}\n", self.set_name)?;
        writeln!(
            w,
            "- Source: `{}` ({})",
            self.source.display(),
            self.creator
        )?;
        writeln!(w, "- Song: `{}`", self.song_file.display())?;
        bullets(w, &self.summary)?;
        writeln!(
            w,
            "- Keys are named as in Music Maker, middle C (key 60) being C4: Live calls C2 \"C1\""
        )?;
        section(w, "\n## Worth a look\n", &self.notes)?;
        writeln!(w, "\n## Tracks\n")?;
        for track in &self.tracks {
            writeln!(w, "### {}\n", track.name)?;
            bullets(w, &track.became)?;
            section(w, "\nCheck:\n", &track.notes)?;
            section(w, "\nApproximated:\n", &track.approximations)?;
            let left_out: Vec<String> = track
                .left_out
                .iter()
                .map(|(device, why)| format!("{device}: {why}"))
                .collect();
            section(w, "\nLeft out:\n", &left_out)?;
            writeln!(w)?;
        }
        if !self.skipped_tracks.is_empty() {
            writeln!(w, "## Tracks not imported\n")?;
            for (name, why) in &self.skipped_tracks {
                writeln!(w, "- {name}: {why}")?;
            }
            writeln!(w)?;
        }
        if !self.substitutions.is_empty() {
            writeln!(w, "## Substituted samples\n")?;
            writeln!(
                w,
                "These sounds come from Live's library, which is not on this machine. A sound \
                 of the same kind and character from the stand-in library (or the Samples \
                 folder) stands in for each; in the Sampler their zone names end in \
                 \"(stand-in)\". To swap one: select the track's Tumeric Sampler, press Open \
                 editor in the plugin panel, pick the zone in the list, press Browse… and \
                 choose the file. Or put the originals in a folder and import again with it as \
                 the Samples folder (`--samples` on the command line).\n"
            )?;
            writeln!(w, "| Original | Kind | Substitute | Used by |")?;
            writeln!(w, "|---|---|---|---|")?;
            for (original, substitute, kind, users) in &self.substitutions {
                writeln!(
                    w,
                    "| `{original}` | {kind} | `{}` | {} |",
                    substitute.file_name().unwrap_or_default().to_string_lossy(),
                    users.join("; ")
                )?;
            }
            writeln!(w)?;
        }
        if !self.missing.is_empty() {
            writeln!(w, "## Missing samples\n")?;
            writeln!(
                w,
                "No file and no substitute was found; the zones point into the song's samples/ \
                 folder and stay silent until the file is put there (or another one is chosen \
                 with Browse… in the Sampler).\n"
            )?;
            for (original, users) in &self.missing {
                writeln!(w, "- `{original}` (used by {})", users.join("; "))?;
            }
        }
        Ok(())
    }
}

/// A Markdown list item per line.
fn bullets(w: &mut String, lines: &[String]) -> fmt::Result {
    lines.iter().try_for_each(|line| writeln!(w, "- {line}"))
}

/// `heading` and a list, or nothing when the list is empty.
fn section(w: &mut String, heading: &str, lines: &[String]) -> fmt::Result {
    if !lines.is_empty() {
        writeln!(w, "{heading}")?;
    }
    bullets(w, lines)
}

/// `"1 zone"`, `"3 zones"`.
pub fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}
