//! What must survive a bad moment on stage: work not saved when the program goes down, and a
//! keyboard whose cable comes loose.

use crate::common::*;
use player::midi::{HeldKeys, MidiNote, parse};
use player::recovery::{LeftBehind, Recovery};
use song::TrackId;
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("mm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn sessions(root: &Path) -> Vec<PathBuf> {
    let folders = std::fs::read_dir(root).unwrap();
    folders.map(|folder| folder.unwrap().path()).collect()
}

#[test]
fn unsaved_work_comes_back_after_a_crash() {
    let (running, crashed) = (folder("running"), folder("crashed"));
    let path = std::env::temp_dir().join("mm-never-written.ron");
    let mut rig = rig_at(sine_song(), Some(path.clone()));
    let studio = &mut rig.studio;
    studio.recovery = Some(Recovery::start(&running).unwrap());

    // Nothing is kept of a song without changes; one with them is written by itself.
    studio.poll(0.01);
    let [session] = &sessions(&running)[..] else {
        panic!("one session")
    };
    assert!(!session.join("song.ron").exists());
    studio.edit(|song| song.tracks[0].volume_db = -7.5);
    studio.poll(0.01);
    assert!(studio.keep_copy());

    // While the session runs its song is not offered. A copy of the folder is what a crash
    // leaves: the same files, with nobody holding the lock.
    assert!(LeftBehind::find(&running).is_empty());
    let left = crashed.join("1-1");
    std::fs::create_dir_all(&left).unwrap();
    for file in std::fs::read_dir(session).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), left.join(file.file_name())).unwrap();
    }

    let mut next = rig_at(sine_song(), None);
    next.studio.recovery = Some(Recovery::start(&crashed).unwrap());
    let mut found = LeftBehind::find(&crashed);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name(), "mm-never-written.ron");
    next.studio.open_left_behind(found.remove(0));
    let studio = &mut next.studio;
    assert_eq!(studio.song().track(TrackId(1)).unwrap().volume_db, -7.5);
    assert_eq!(studio.session.path, Some(path));
    assert!(studio.unsaved_changes(), "it still has to be saved");
    assert!(!left.exists(), "the new session keeps it now");
    assert_eq!(sessions(&crashed).len(), 1);

    // A panic in Music Maker itself runs the session's end, and must not take the copy along.
    let panicked = folder("panicked");
    let mut session = Recovery::start(&panicked).unwrap();
    session.keep(sine_song(), None, (0, 1)).unwrap();
    let end = std::thread::spawn(move || {
        let _session = session;
        panic!("this one is meant to happen");
    });
    assert!(end.join().is_err());
    let left = LeftBehind::find(&panicked).pop().expect("the copy is gone");
    assert_eq!(left.name(), "A song never saved");
    assert_eq!(left.load().unwrap(), sine_song());
    left.discard();

    // Nothing stays behind of sessions that end as they should.
    drop(next);
    drop(rig);
    assert!(sessions(&crashed).is_empty() && sessions(&running).is_empty());
    assert!(sessions(&panicked).is_empty());
    let _ = std::fs::remove_dir_all(&running);
    let _ = std::fs::remove_dir_all(&crashed);
    let _ = std::fs::remove_dir_all(&panicked);
}

#[test]
fn a_keyboard_that_goes_lets_its_keys_go() {
    let mut held = HeldKeys::default();
    for message in [[0x90, 60, 100], [0x91, 64, 90], [0x90, 60, 0]] {
        let note = parse(&message).unwrap();
        assert_eq!(held.follow(note), [note]);
    }
    assert_eq!(held.release(), [MidiNote::Off { key: 64 }]);
    assert!(held.release().is_empty());
    // So does its panic button.
    held.follow(parse(&[0x90, 72, 1]).unwrap());
    let panic = parse(&[0xb0, 123, 0]).unwrap();
    assert_eq!(held.follow(panic), [MidiNote::Off { key: 72 }]);
}
