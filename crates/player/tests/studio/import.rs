//! Importing an Ableton Live set through the real window with egui_kittest: File > Import, the
//! unsaved-changes question, the chooser, the import dialog, the background job, the opened
//! song and its report.

use crate::common::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::catalog::Catalog;
use player::files::Purpose;
use player::import::{ImportRequest, report_blocks};
use player::studio::Studio;
use player::templates;
use player::views::files::Discard;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One of the sets the importer was written against, in the folder `$TUMERIC_ALS_SETS` names;
/// the test that needs it skips without it. It is only read: the import goes to a temporary
/// folder.
fn witch4() -> Option<PathBuf> {
    let set = PathBuf::from(std::env::var_os("TUMERIC_ALS_SETS")?).join("witch4.als");
    set.is_file().then_some(set)
}

fn import_harness() -> Harness<'static, Rig> {
    // No plugin folders: the imported song's plugins are simply missing here.
    let (handle, engine) = engine::create(engine::EngineConfig::new(48_000.0));
    let studio = Studio::new(
        templates::empty(),
        None,
        handle,
        Catalog::scan(&[]),
        Vec::new(),
    );
    harness_of(Rig { studio, engine }, window)
}

fn click_label(harness: &mut Harness<'_, Rig>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_steps(3);
}

/// Runs frames until the background import has finished.
fn finish_import(harness: &mut Harness<'_, Rig>) {
    let started = Instant::now();
    while harness.state().studio.import.is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "the import finishes"
        );
        std::thread::sleep(Duration::from_millis(20));
        harness.run_steps(1);
    }
    harness.run_steps(3);
}

/// The newest message that starts with `start`; plugins may have logged after it.
fn logged(harness: &Harness<'_, Rig>, start: &str) -> String {
    let log = &harness.state().studio.log;
    let mut entries = log.entries().rev();
    let entry = entries.find(|e| e.text.starts_with(start));
    entry
        .unwrap_or_else(|| panic!("no message starts with {start:?}"))
        .text
        .clone()
}

/// What the status bar shows.
fn status(harness: &Harness<'_, Rig>) -> String {
    let entry = harness.state().studio.log.status().expect("a message");
    entry.text.clone()
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("player-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn importing_a_live_set_opens_the_song_and_its_report() {
    let Some(set) = witch4() else {
        eprintln!("skipping: witch4.als is not in $TUMERIC_ALS_SETS");
        return;
    };
    let out = temp_dir("import-window");
    let mut harness = import_harness();
    // An unsaved change: importing asks first, as opening does.
    harness.state_mut().studio.edit(|song| song.bpm = 99.0);
    click_label(&mut harness, "File");
    click_label(&mut harness, "Import Ableton Live set...");
    click_label(&mut harness, "Discard");
    let chooser = harness.state_mut().studio.views.dialogs.chooser.as_mut();
    let chooser = chooser.expect("the set chooser is open");
    assert_eq!(chooser.purpose, Purpose::ImportSet);
    chooser.name = set.display().to_string();
    harness.run_steps(2);
    click_label(&mut harness, "Open");

    // The dialog proposes a music-maker folder beside the set; the test writes elsewhere.
    let setup = harness.state_mut().studio.views.dialogs.import.as_mut();
    let setup = setup.expect("the import dialog is open");
    assert_eq!(setup.set, set);
    assert_eq!(
        setup.out,
        set.with_file_name("music-maker").display().to_string()
    );
    setup.out = out.display().to_string();
    harness.run_steps(2);
    click_label(&mut harness, "Import");
    assert!(
        harness.state().studio.import.is_some(),
        "runs in the background"
    );
    finish_import(&mut harness);

    let studio = &harness.state().studio;
    let song_path = out.join("witch4.ron");
    assert_eq!(studio.session.path.as_deref(), Some(song_path.as_path()));
    assert!(
        !studio.session.is_dirty(),
        "showing the song changes nothing"
    );
    // Live's track names; the importer keeps the number prefix only where names repeat.
    let names: Vec<&str> = studio
        .song()
        .tracks
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "skittasample",
            "Warehouse Stutter Kit",
            "Poise",
            "8-Dexed",
            "9-Dexed"
        ]
    );
    let saved = engine::song_files::load(&song_path).unwrap();
    assert_eq!(&saved, studio.song(), "the song as the importer saved it");
    assert!(out.join("witch4.import.md").is_file());

    let summary = studio.last_import.clone().expect("the import is kept");
    assert_eq!(summary.tracks, 5);
    assert_eq!(summary.blocks, report_blocks(&summary.report), "split once");
    // The plugins found may log after the summary; the status bar keeps it.
    logged(&harness, "imported witch4: 5 tracks;");
    let shown = status(&harness);
    assert!(shown.starts_with("imported witch4: 5 tracks;"), "{shown}");
    assert!(harness.state().studio.views.show_import_report);
    harness.get_by_label("Import report");
    harness.get_by_label("Import report: witch4");

    // Closed, the report opens again from the File menu.
    harness.state_mut().studio.views.show_import_report = false;
    harness.run_steps(2);
    assert!(harness.query_by_label("Import report").is_none());
    click_label(&mut harness, "File");
    click_label(&mut harness, "Import report");
    assert!(harness.state().studio.views.show_import_report);

    // A change made while an import runs is asked about before the import replaces it.
    let request = ImportRequest {
        set: set.clone(),
        out: out.clone(),
        sample_dirs: Vec::new(),
    };
    harness.state_mut().studio.start_import(request).unwrap();
    harness.state_mut().studio.edit(|song| song.bpm = 98.0);
    finish_import(&mut harness);
    let question = harness.state().studio.views.dialogs.question().cloned();
    assert_eq!(question, Some(Discard::OpenImported));
    click_label(&mut harness, "Cancel");
    assert_eq!(harness.state().studio.song().bpm, 98.0, "the change stays");
    logged(&harness, "the imported song was not opened");
    let _ = std::fs::remove_dir_all(&out);
}
