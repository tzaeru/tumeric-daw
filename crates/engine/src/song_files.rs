//! Songs on disk and the paths in them, which refer to the song file's folder when relative.
//!
//! Tumeric Sampler kits name their samples by path, and a song names the file it was last
//! exported to: paths inside the song's folder are written relative to it, so a song folder
//! can be moved or renamed, and made absolute again when the song is opened, before the states
//! reach the plugins. Test-signal audio files and bundle hints stay as written;
//! [`resolve_paths`] makes them absolute for playing.

use sampler_core::state::{
    PLUGIN_ID, relative_file, relative_paths, resolve_paths as resolve_samples,
};
use song::{SignalKind, Song, SongError, Source};
use std::path::{Path, PathBuf};

/// The folder of the song file at `path`, absolute: what its relative paths refer to.
pub fn song_dir(path: &Path) -> PathBuf {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// Loads the song at `path` with its sample paths and last export resolved against its
/// folder, falling back to the folder's `samples/` for missing samples (see
/// [`sampler_core::state::resolve_file`]).
pub fn load(path: &Path) -> Result<Song, SongError> {
    let mut song = Song::load(path)?;
    let dir = song_dir(path);
    change_sampler_states(&mut song, |state| resolve_samples(state, &dir));
    if let Some(export) = &mut song.last_export {
        export.path = dir.join(&export.path);
    }
    Ok(song)
}

/// `song` as it is written to `path`: sample paths and the last export inside the song's
/// folder made relative.
pub fn for_saving(song: &Song, path: &Path) -> Song {
    let mut song = song.clone();
    let dir = song_dir(path);
    change_sampler_states(&mut song, |state| relative_paths(state, &dir));
    if let Some(export) = &mut song.last_export
        && let Some(relative) = relative_file(&export.path.to_string_lossy(), &dir)
    {
        export.path = relative.into();
    }
    song
}

/// Makes relative test-signal audio files and bundle hints absolute against `dir` (the song
/// file's folder), so one engine can play songs from any folder.
pub fn resolve_paths(song: &mut Song, dir: &Path) {
    for track in &mut song.tracks {
        let earlier = track.earlier.iter_mut().map(|e| &mut e.source);
        for source in earlier.chain([&mut track.source]) {
            if let Source::TestSignal(signal) = source
                && let SignalKind::Wav { path } = &mut signal.kind
                && path.is_relative()
            {
                *path = dir.join(&*path);
            }
        }
    }
    for slot in song.stored_slots_mut() {
        if let Some(bundle) = &mut slot.bundle
            && bundle.is_relative()
        {
            *bundle = dir.join(&*bundle);
        }
    }
}

/// Applies `change` to every sampler state that loaded intact; a damaged state stays as read.
fn change_sampler_states(song: &mut Song, change: impl Fn(&[u8]) -> Option<Vec<u8>>) {
    for slot in song
        .stored_slots_mut()
        .filter(|s| s.plugin_id == PLUGIN_ID && s.state_problem().is_none())
    {
        if let Some(state) = slot.state.as_deref().and_then(&change) {
            slot.state = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sampler_core::state::{kit_from_state, state_with_kit};
    use sampler_core::{Kit, Zone};
    use song::{ExportedFormat, ExportedLoop, LastExport, PluginSlot, SlotId, Track, TrackId};

    fn sampler_state(file: &str) -> Vec<u8> {
        let kit = Kit {
            zones: vec![Zone {
                name: "Kick".into(),
                file: file.into(),
                ..Zone::default()
            }],
        };
        state_with_kit(&kit)
    }

    fn sample_file(song: &Song) -> String {
        let state = song.tracks[0]
            .instrument()
            .unwrap()
            .state
            .as_deref()
            .unwrap();
        kit_from_state(state).unwrap().zones[0].file.clone()
    }

    #[test]
    fn a_song_folder_can_be_moved_with_its_samples_and_export() {
        let root = std::env::temp_dir().join(format!("player-song-files-{}", std::process::id()));
        let folder = root.join("witch4");
        std::fs::create_dir_all(folder.join("samples")).unwrap();
        std::fs::write(folder.join("samples/kick.wav"), b"").unwrap();
        let kick = folder
            .join("samples/kick.wav")
            .to_string_lossy()
            .into_owned();
        let mut song = Song::new("t");
        let slot = PluginSlot {
            state: Some(sampler_state(&kick)),
            ..PluginSlot::new(SlotId(1), PLUGIN_ID)
        };
        song.tracks
            .push(Track::new(TrackId(1), "drums", Source::Instrument(slot)));
        song.last_export = Some(LastExport {
            path: folder.join("game/loop.ogg"),
            format: ExportedFormat::Vorbis { quality: 6 },
            sample_rate: 48_000,
            looping: ExportedLoop::IntroAndLoop,
            layers: false,
        });

        // Saved with the paths relative to the song; the song in memory keeps them absolute.
        let path = folder.join("witch4.ron");
        let written = for_saving(&song, &path);
        assert_eq!(sample_file(&written), "samples/kick.wav");
        assert_eq!(sample_file(&song), kick);
        let export_path = |song: &Song| song.last_export.as_ref().unwrap().path.clone();
        assert_eq!(export_path(&written), Path::new("game/loop.ogg"));
        written.save(&path).unwrap();

        // Moved: opening finds the sample and the export in the new place.
        let moved = root.join("renamed");
        std::fs::rename(&folder, &moved).unwrap();
        let opened = load(&moved.join("witch4.ron")).unwrap();
        let expected = moved.join("samples/kick.wav");
        assert_eq!(sample_file(&opened), expected.to_string_lossy());
        assert_eq!(export_path(&opened), moved.join("game/loop.ogg"));
        // An export outside the song's folder keeps its absolute path.
        let outside = root.join("elsewhere.ogg");
        song.last_export.as_mut().unwrap().path = outside.clone();
        assert_eq!(export_path(&for_saving(&song, &path)), outside);
        song.last_export = None;

        // An older song with the absolute path falls back to samples/ beside it.
        song.save(moved.join("old.ron")).unwrap();
        let opened = load(&moved.join("old.ron")).unwrap();
        assert_eq!(sample_file(&opened), expected.to_string_lossy());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
